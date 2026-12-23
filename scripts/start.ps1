<#
.SYNOPSIS
  Starts everything with one command: the database, the API and the web app,
  then opens the app in your browser, already signed in.

.EXAMPLE
  .\scripts\start.ps1            # start and open the app
  .\scripts\start.ps1 -Update    # first bring the data up to date (scripts\update.ps1), then start
  .\scripts\start.ps1 -NoBrowser # do not open a browser; open the printed link yourself
  .\scripts\start.ps1 -Update -Quick  # first run: one day of filings, no fund data sets yet
  .\scripts\start.ps1 -Port 8731 -Database ownership_try   # a second copy beside the usual one

.NOTES
  - Needs Docker Desktop, Rust (cargo) and Node.js 22.12 or later (Vitest 5).
  - Builds `oe`, the web app and the browser extension only when their sources changed.
  - The app runs at http://127.0.0.1:8730 (or -Port) on this computer only. Keep this
    window open while you use it; Ctrl+C stops it.
  - -Update needs OE_USER_AGENT (see scripts\run-day.ps1), as every download does.
#>
[CmdletBinding()]   # an unknown or mistyped switch is refused, not ignored
param(
    [switch]$Update,
    [switch]$Quick,        # with -Update: daily filings only (see update.ps1 -Quick)
    [switch]$NoBrowser,
    [ValidateRange(1024, 65535)][int]$Port = 8730,
    [ValidatePattern('^[a-z_][a-z0-9_]{0,62}$')][string]$Database = "ownership"
)
$ErrorActionPreference = 'Continue'   # native programs write progress to stderr; each step checks its exit code
$repo = Split-Path -Parent $PSScriptRoot
Set-Location $repo
$env:DATABASE_URL = "postgres://oe:oe_dev_only@127.0.0.1:55432/$Database"
$oe = Join-Path $repo "target\release\oe.exe"

# Confirm-DbPort, Get-BackupNote
. (Join-Path $PSScriptRoot "db-ready.ps1")

function Say([string]$t) { Write-Host "$(Get-Date -Format T) $t" }
function Need([string]$cmd, [string]$what) {
    if (-not (Get-Command $cmd -ErrorAction SilentlyContinue)) { Say "$what is not installed ($cmd not found)"; exit 1 }
}
Need docker "Docker Desktop"; Need cargo "Rust"; Need npm "Node.js"
$nodeVersion = [version]((node --version) -replace '^v', '')
if ($nodeVersion -lt [version]'22.12') { Say "Node.js $nodeVersion is too old: install 22.12 or later (https://nodejs.org)"; exit 1 }

# Only one program at a time on the port.
$taken = Get-NetTCPConnection -LocalPort $Port -State Listen -ErrorAction SilentlyContinue | Select-Object -First 1
if ($taken) {
    Say "port $Port is already in use (process $($taken.OwningProcess)), probably by oe serve. Use that window, close it first, or pick another -Port."
    exit 1
}

# 1. The database.
docker info *> $null
if ($LASTEXITCODE -ne 0) {
    Say "starting Docker Desktop"
    Start-Process "C:\Program Files\Docker\Docker\Docker Desktop.exe"
    $t = Get-Date
    do { Start-Sleep 5; docker info *> $null } while ($LASTEXITCODE -ne 0 -and ((Get-Date) - $t).TotalMinutes -lt 5)
    if ($LASTEXITCODE -ne 0) { Say "Docker did not start within 5 minutes"; exit 1 }
}
Say "starting the database"
docker-compose -f docker/compose.yaml up -d *> $null
$t = Get-Date
do { Start-Sleep 2; docker exec oe-postgres pg_isready -U oe -d ownership *> $null } while ($LASTEXITCODE -ne 0 -and ((Get-Date) - $t).TotalSeconds -lt 120)
if ($LASTEXITCODE -ne 0) { Say "the database did not become ready"; exit 1 }
if (-not (Confirm-DbPort)) { exit 1 }
if ($Database -ne "ownership") {
    # Another database in the same server (the name is checked above: letters, digits, _).
    $exists = docker exec oe-postgres psql -U oe -d ownership -Atc "SELECT 1 FROM pg_database WHERE datname = '$Database'"
    if ($exists -ne "1") {
        Say "creating the database $Database"
        docker exec oe-postgres psql -U oe -d ownership -qc "CREATE DATABASE $Database" *> $null
        if ($LASTEXITCODE -ne 0) { Say "could not create the database $Database"; exit 1 }
    }
}

# 2. Fresh data, if asked (it builds oe itself).
if ($Update) {
    & (Join-Path $PSScriptRoot "update.ps1") -Database $Database -Quick:$Quick
    if ($LASTEXITCODE -ne 0) { Say "the update did not finish cleanly; starting with the data there is" }
}

# 3. oe, then the tables (cargo does nothing when nothing changed).
$running = Get-CimInstance Win32_Process -Filter "Name = 'oe.exe'" -ErrorAction SilentlyContinue |
    Where-Object { $_.ExecutablePath -eq $oe }
if ($running) {
    # A long job (bulk-13f, a download) holds oe.exe; Windows will not let the build replace it.
    $what = $running | ForEach-Object { "process $($_.ProcessId): oe $($_.CommandLine -replace '^.*oe.exe\"?\s*','')" }
    Say "oe is still running, so it cannot be rebuilt: $($what -join '; '). Wait for it to finish, or stop it (Stop-Process -Id <process>)."
    exit 1
}
Say "building oe"
cargo build --release -q -p oe-cli
if ($LASTEXITCODE -ne 0) { Say "the build failed"; exit 1 }
& $oe db-migrate | Out-Null
if ($LASTEXITCODE -ne 0) { Say "the database tables could not be brought up to date (see the error above)"; exit 1 }

# 4. The web app: install once, build when a source file is newer than the build.
Push-Location web
try {
    if (-not (Test-Path node_modules)) {
        Say "installing the web app's packages (once)"
        npm ci --no-audit --no-fund
        if ($LASTEXITCODE -ne 0) { Say "npm ci failed"; exit 1 }
    }
    $built = Get-Item dist\index.html -ErrorAction SilentlyContinue
    $newest = Get-ChildItem src, index.html, package.json, vite.config.ts -Recurse -File |
        Sort-Object LastWriteTime -Descending | Select-Object -First 1
    if (-not $built -or $newest.LastWriteTime -gt $built.LastWriteTime) {
        Say "building the web app"
        npm run build --silent
        if ($LASTEXITCODE -ne 0) { Say "the web app build failed"; exit 1 }
    }
}
finally { Pop-Location }

# 4b. The browser extension, the same way (load extension\dist once in the
#     browser: see extension\README.md; reload it there after a rebuild).
Push-Location extension
try {
    if (-not (Test-Path node_modules)) {
        Say "installing the extension's packages (once)"
        npm ci --no-audit --no-fund
        if ($LASTEXITCODE -ne 0) { Say "npm ci failed (extension)"; exit 1 }
    }
    $built = Get-Item dist\manifest.json -ErrorAction SilentlyContinue
    $newest = Get-ChildItem src, static, package.json, build.mjs -Recurse -File |
        Sort-Object LastWriteTime -Descending | Select-Object -First 1
    if (-not $built -or $newest.LastWriteTime -gt $built.LastWriteTime) {
        Say "building the browser extension (extension\dist)"
        npm run build --silent | Out-Null
        if ($LASTEXITCODE -ne 0) { Say "the extension build failed"; exit 1 }
    }
}
finally { Pop-Location }

# 5. Serve it and open the browser (signed in by the link oe serve opens).
$feed = docker exec oe-postgres psql -U oe -d $Database -Atc "SELECT count(*) FROM event_feed" 2>$null
if ($feed -eq "0") { Say "no events yet: run .\scripts\update.ps1 (or & $oe events-build) to fill them" }
# How old the data and the backup are, so neither is forgotten.
$stateFile = Join-Path $repo $(if ($Database -eq "ownership") { "data\update\last-day.txt" } else { "data\update\last-day-$Database.txt" })
if (-not $Update -and (Test-Path $stateFile)) {
    $lastDay = (Get-Content $stateFile -First 1).Trim()
    $age = [int][Math]::Floor(((Get-Date) - (Get-Item $stateFile).LastWriteTime).TotalDays)
    if ($age -ge 1) { Say "the data goes to $lastDay (last updated $age day(s) ago): .\scripts\start.ps1 -Update brings it up to date" }
}
$note = Get-BackupNote $repo
if ($note) { Say $note }
Say "starting the app at http://127.0.0.1:$Port (Ctrl+C stops it)"
if ($NoBrowser) { & $oe serve --port $Port } else { & $oe serve --port $Port --open }
