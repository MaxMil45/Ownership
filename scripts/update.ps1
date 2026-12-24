<#
.SYNOPSIS
  Brings everything up to date: downloads every SEC filing since the last
  time this script finished, loads them into the database, and rebuilds the
  events and the name index. Run it whenever you like; there is nothing to
  schedule. It always continues from where it last stopped.

.EXAMPLE
  .\scripts\update.ps1                  # from the last finished day to yesterday (US Eastern)
  .\scripts\update.ps1 -ThroughToday    # also today (the SEC's index for a day appears in the evening)
  .\scripts\update.ps1 -From 2026-11-10 # start from a given day instead
  .\scripts\update.ps1 -Quick           # daily filings only: skip the quarterly fund data sets

.NOTES
  - Needs OE_USER_AGENT (see run-day.ps1) and Docker Desktop for the database.
  - Rebuild steps run only when something they read changed (`--if-changed`;
    `oe step-stamps` lists them, `oe step-stamps --clear` makes all run again).
  - Takes about 10 minutes for one day, longer after a long break (a full
    day of filings downloads in 5 to 10 minutes at the SEC's 8 requests a second).
  - Stops if it is already running or if `oe follow` is running (both use the
    SEC's request limit). Safe to stop and run again: saved filings are skipped,
    and the "last finished day" moves forward only when every download worked.
  - On an empty database with no -From it takes the last weekday only. A run
    without -Quick also downloads what is missing of the quarterly 13F and
    N-PORT data sets and of each company's SEC filing list (former names):
    on the first run about 2 GB and most of an hour. -Quick leaves them for
    a later run.
  - Does not download House reports (they need your own OE_OFFICIALS_ACK) or the
    SEC's quarterly Form 3/4/5 data sets (`oe bulk-insider` when a new quarter appears).
#>
[CmdletBinding()]
param(
    [string]$From,
    [switch]$ThroughToday,
    [switch]$Quick,
    [ValidatePattern('^[a-z_][a-z0-9_]{0,62}$')][string]$Database = "ownership"
)
$ErrorActionPreference = 'Continue'   # native programs write progress to stderr; every step checks its exit code
$repo = Split-Path -Parent $PSScriptRoot
Set-Location $repo
$env:DATABASE_URL = "postgres://oe:oe_dev_only@127.0.0.1:55432/$Database"

# Confirm-DbPort, Get-BackupNote
. (Join-Path $PSScriptRoot "db-ready.ps1")

function Say([string]$t) { Write-Host "$(Get-Date -Format T) $t" }

if (-not $env:OE_USER_AGENT) {
    $envFile = Join-Path $repo '.env'
    if (-not (Test-Path $envFile)) { throw "Set `$env:OE_USER_AGENT or create .env (see run-day.ps1)." }
    foreach ($raw in Get-Content $envFile) {
        $line = $raw.Trim()
        if (-not $line -or $line.StartsWith('#')) { continue }
        if ($line -match '^\$env:(OE_[A-Z0-9_]+)\s*=\s*"([^"`$;]+)"$') {
            [Environment]::SetEnvironmentVariable($Matches[1], $Matches[2], 'Process')
        } else {
            throw ".env lines must be `#` comments or `$env:OE_* = `"value`"` (got: $line)"
        }
    }
    if (-not $env:OE_USER_AGENT) { throw ".env must set `$env:OE_USER_AGENT = `"Your Name your.email@example.com`"" }
}

# One update at a time, and not beside `oe follow` or another download: each
# `oe` keeps its own count of SEC requests.
$stateDir = Join-Path $repo "data\update"
New-Item -ItemType Directory -Force $stateDir | Out-Null
$lock = Join-Path $stateDir "running.txt"
if (Test-Path $lock) {
    $other = [int](Get-Content $lock -ErrorAction SilentlyContinue | Select-Object -First 1)
    if ($other -and (Get-Process -Id $other -ErrorAction SilentlyContinue)) { Say "another update is running (process $other)"; exit 1 }
}
$busy = Get-CimInstance Win32_Process -Filter "Name = 'oe.exe'" -ErrorAction SilentlyContinue |
    Where-Object { $_.CommandLine -match '\s(follow|daily-\S+|bulk-insider|house-ptr|recent-form4|npx)(\s|$)' }
if ($busy) { Say "a download is running (oe $($busy[0].CommandLine -replace '^.*oe.exe\"?\s*','')). Wait for it, or close it: they share the SEC's request limit."; exit 1 }
# Any other oe from this folder (a long load such as bulk-13f) keeps Windows
# from replacing oe.exe, so the build below would fail.
$exe = Join-Path $repo "target\release\oe.exe"
$running = Get-CimInstance Win32_Process -Filter "Name = 'oe.exe'" -ErrorAction SilentlyContinue |
    Where-Object { $_.ExecutablePath -eq $exe }
if ($running) {
    $what = $running | ForEach-Object { "process $($_.ProcessId): oe $($_.CommandLine -replace '^.*oe.exe\"?\s*','')" }
    Say "oe is still running, so it cannot be rebuilt: $($what -join '; '). Wait for it to finish, or stop it (Stop-Process -Id <process>)."
    exit 1
}
Set-Content $lock $PID

try {
    $eastern = [TimeZoneInfo]::ConvertTimeBySystemTimeZoneId([DateTime]::UtcNow, "Eastern Standard Time")
    $to = if ($ThroughToday) { $eastern.Date } else { $eastern.Date.AddDays(-1) }

    Say "building oe"
    cargo build --release -q -p oe-cli
    if ($LASTEXITCODE -ne 0) { throw "build failed" }
    $oe = Join-Path $repo "target\release\oe.exe"

    docker info *> $null
    if ($LASTEXITCODE -ne 0) {
        Say "starting Docker Desktop"
        Start-Process "C:\Program Files\Docker\Docker\Docker Desktop.exe"
        $t = Get-Date
        do { Start-Sleep 5; docker info *> $null } while ($LASTEXITCODE -ne 0 -and ((Get-Date) - $t).TotalMinutes -lt 5)
    }
    docker-compose -f docker/compose.yaml up -d *> $null
    if ($LASTEXITCODE -ne 0) { throw "docker-compose failed to start the database container" }
    if ($Database -ne "ownership") {
        $t = Get-Date
        do { Start-Sleep 1; docker exec oe-postgres pg_isready -U oe -d ownership *> $null } while ($LASTEXITCODE -ne 0 -and ((Get-Date) - $t).TotalSeconds -lt 60)
        if ($LASTEXITCODE -ne 0) { throw "the database is not reachable" }
        $exists = docker exec oe-postgres psql -U oe -d ownership -Atc "SELECT 1 FROM pg_database WHERE datname = '$Database'"
        if ($exists -ne "1") {
            Say "creating the database $Database"
            docker exec oe-postgres psql -U oe -d ownership -qc "CREATE DATABASE $Database" *> $null
            if ($LASTEXITCODE -ne 0) { throw "could not create the database $Database" }
        }
    }
    # Ready inside its container, then reachable from Windows.
    $t = Get-Date
    do { Start-Sleep 1; docker exec oe-postgres pg_isready -U oe -d ownership *> $null } while ($LASTEXITCODE -ne 0 -and ((Get-Date) - $t).TotalSeconds -lt 120)
    if ($LASTEXITCODE -ne 0) { throw "the database did not become ready" }
    if (-not (Confirm-DbPort)) { exit 1 }
    # Ready as soon as it answers (it was a fixed 10 s wait).
    $t = Get-Date
    do {
        & $oe db-migrate 2>$null | Out-Null
        if ($LASTEXITCODE -eq 0) { break }
        Start-Sleep 1
    } while (((Get-Date) - $t).TotalSeconds -lt 60)
    if ($LASTEXITCODE -ne 0) { throw "the database is not reachable" }

    # Where to start: -From, else the last finished day, else the newest
    # filing in the database (3 days back, to be safe).
    # Each database keeps its own place.
    $stateFile = Join-Path $stateDir $(if ($Database -eq "ownership") { "last-day.txt" } else { "last-day-$Database.txt" })
    if ($From) { $start = [DateTime]::ParseExact($From, "yyyy-MM-dd", $null) }
    elseif (Test-Path $stateFile) { $start = [DateTime]::ParseExact((Get-Content $stateFile -First 1).Trim(), "yyyy-MM-dd", $null).AddDays(1) }
    else {
        $status = & $oe db-status | Out-String
        if ($status -match 'accepted between .+? and (\d{4}-\d{2}-\d{2})') {
            $start = [DateTime]::ParseExact($Matches[1], "yyyy-MM-dd", $null).AddDays(-3)
            Say "first run: starting 3 days before the newest filing in the database ($($Matches[1]))"
        } else {
            # An empty database: one day to start with, the newest the SEC has
            # published (its daily index can be days late). The contested-proxy
            # download is the cheap probe: one index and a few 1 KB headers.
            $start = $to
            for ($tries = 0; $tries -lt 15; $tries++) {
                while ($start.DayOfWeek -in 'Saturday', 'Sunday') { $start = $start.AddDays(-1) }
                $probe = & $oe daily-proxy $start.ToString('yyyy-MM-dd') --all 2>&1 | Out-String
                if ($LASTEXITCODE -eq 0 -and $probe -notmatch 'no daily index') { break }
                Say "no SEC daily index for $($start.ToString('yyyy-MM-dd')) yet; trying the day before"
                $start = $start.AddDays(-1)
            }
            if ($tries -ge 15) { throw 'found no published SEC daily index in the last three weeks; use -From YYYY-MM-DD' }
            $to = $start
            Say "empty database: starting with $($start.ToString('yyyy-MM-dd')) only (use -From for more)"
        }
    }
    if ($start -gt $to) { Say "already up to date (through $($to.ToString('yyyy-MM-dd')))"; exit 0 }
    $a = $start.ToString("yyyy-MM-dd"); $b = $to.ToString("yyyy-MM-dd")
    Say "updating $a to $b (weekdays; holidays are skipped)"

    $failed = @()
    $steps = @(
        @{ Name = "Forms 3/4/5";      Args = @("daily-form4", $a, "--to", $b, "--all", "--include-amendments") },
        @{ Name = "Form 144";         Args = @("daily-form144", $a, "--to", $b, "--all", "--include-amendments") },
        @{ Name = "Schedule 13D/G";   Args = @("daily-13dg", $a, "--to", $b, "--all", "--include-amendments") },
        @{ Name = "contested proxies"; Args = @("daily-proxy", $a, "--to", $b, "--all") },
        @{ Name = "10-Q/10-K";        Args = @("daily-periodic", $a, "--to", $b, "--all") }
    )
    # Days with no daily index: holidays, or days the SEC has not published yet.
    # All five daily commands read the same EDGAR daily form index; if the first
    # step finds no published index for any weekday in the range, skip the rest.
    $weekdays = 0
    for ($d = $start; $d -le $to; $d = $d.AddDays(1)) {
        if ($d.DayOfWeek -notin 'Saturday', 'Sunday') { $weekdays++ }
    }
    $noIndex = @{}
    foreach ($s in $steps) {
        Say "downloading $($s.Name)"
        $out = & $oe @($s.Args)
        $code = $LASTEXITCODE
        $out | Select-Object -Last 3
        foreach ($l in $out) { if ("$l" -match '^(\d{4}-\d{2}-\d{2}): skipped, no daily index') { $noIndex[$Matches[1]] = $true } }
        $LASTEXITCODE = $code
        if ($LASTEXITCODE -ne 0) { $failed += $s.Name; Say "$($s.Name): some days failed (listed above); run again to retry them" }
        elseif ($weekdays -gt 0 -and $noIndex.Count -ge $weekdays) {
            Say "no SEC daily index published for $a to $b; skipping the other daily forms"
            break
        }
    }

    $dbFailed = @()
    function Check-DbStep([string]$label) {
        if ($LASTEXITCODE -ne 0) {
            $script:dbFailed += $label
            Say "FAILED: $label (exit $LASTEXITCODE)"
        }
    }

    $days = [int][Math]::Ceiling(((Get-Date) - $start).TotalDays) + 1
    Say "loading files written in the last $days day(s)"
    foreach ($dir in "data/form4", "data/form144", "data/sched13", "data/proxy", "data/periodic") {
        if (Test-Path $dir) {
            & $oe db-load $dir --changed-within $days | Select-Object -Last 1
            Check-DbStep "db-load $dir"
        }
    }

    Say "refreshing the database statistics"
    & $oe db-maintain --if-changed
    Check-DbStep "db-maintain"

    if (Test-Path "data\officials\house") {
        Say "reading the House members' reports"
        & $oe ptr-load --if-changed
        Check-DbStep "ptr-load"
    }

    # A new 13F data set appears every three months; only missing ones are downloaded.
    Say "refreshing the SEC's company list"
    & $oe sec-companies | Select-Object -Last 1
    Check-DbStep "sec-companies"
    if ($Quick) { Say "-Quick: fund data sets (13F, N-PORT, shares outstanding, industry codes) and former company names left for a run without -Quick" }
    else {
    Say "checking for a new Form 13F data set"
    & $oe bulk-13f | Select-Object -Last 2
    if ($LASTEXITCODE -ne 0) {
        $dbFailed += "bulk-13f"
        Say "13F data sets: not updated (see above); the rest goes on"
    }
    Say "13F fund families (other managers)"
    & $oe f13-families | Select-Object -Last 1
    Check-DbStep "f13-families"
    Say "13F lines by included manager (fund families)"
    & $oe f13-members | Select-Object -Last 1
    Check-DbStep "f13-members"
    Say "mutual fund and ETF holdings (Form N-PORT data sets)"
    & $oe bulk-nport | Select-Object -Last 1
    Check-DbStep "bulk-nport"
    Say "private offerings (Form D data sets)"
    & $oe bulk-form-d | Select-Object -Last 1
    Check-DbStep "bulk-form-d"
    Say "shares outstanding for each 13F quarter (percent of the company)"
    & $oe shares-outstanding --if-changed | Select-Object -Last 1
    Check-DbStep "shares-outstanding"
    Say "industry codes of held companies (fund pages)"
    & $oe sic-codes --if-changed | Select-Object -Last 1
    Check-DbStep "sic-codes"
    }
    if (-not $Quick) {
        # One SEC request per known company (about 8,000; about 1 GB, kept a year).
        Say "former company names (search and company pages)"
        & $oe aliases --if-changed | Select-Object -Last 1
        Check-DbStep "aliases"
    }
    Say "company directory (search and pages for every issuer)"
    & $oe company-directory --if-changed
    Check-DbStep "company-directory"
    Say "rebuilding the name index"
    & $oe people-index --if-changed
    Check-DbStep "people-index"
    Say "investor registry"
    $regOut = & $oe registry-build --if-changed 2>&1
    $regExit = $LASTEXITCODE
    $regOut | Select-Object -Last 40
    if ($regExit -ne 0) {
        $regText = ($regOut | Out-String)
        if ($regText -match 'jumped sharply') {
            Say "registry not rebuilt (rule counts jumped sharply, see above; people-index already updated); check, then run oe registry-build --allow-jump"
        } else {
            Say "registry build failed (see above; people-index already updated)"
        }
        $dbFailed += "registry-build"
    }

    # Rebuild the event feed AFTER 13F, shares-outstanding and registry-build so
    # fund-position events and canonical investor_ids in event_feed stay current.
    Say "rebuilding the events"
    # 8-K items (company.leadership_change@1) come from the SEC's 1.6 GB bulk
    # submissions.zip: download it again once it is a week old.
    $subs = Join-Path $repo "data\sec\submissions.zip"
    if (-not $Quick -and (-not (Test-Path $subs) -or (Get-Item $subs).LastWriteTime -lt (Get-Date).AddDays(-7))) {
        Say "8-K items (weekly: the SEC's bulk submissions file, 1.6 GB)"
        & $oe sec-filing-items --refresh | Select-Object -Last 2
        Check-DbStep "sec-filing-items"
    }
    & $oe events-build --if-changed | Select-Object -Last 1
    Check-DbStep "events-build"
    Say "measuring what happened after events and trades (when prices are imported)"
    & $oe outcomes-build --if-changed
    Check-DbStep "outcomes-build"
    # model_method@4: log each new forward case's frozen prediction once (no labels
    # read). A case only counts if logged within 14 days of its filing, so run
    # this script at least once a week during the 2027 window.
    Say "logging forward-check predictions"
    & $oe model-scorecard --all --if-changed
    Check-DbStep "model-scorecard"
    # Personal Strategy Lab (ADR 0018): refresh the signals today's picks come
    # from (only once a strategy has been backtested; about ten minutes), log the
    # picks of frozen strategies before their entry prices exist, then mark the
    # paper book. Paper and mark do nothing when nothing is frozen.
    Say "strategy lab signals and paper book"
    & $oe lab signals --if-tested --if-changed | Select-Object -Last 3
    Check-DbStep "lab signals"
    & $oe lab paper --all | Select-Object -Last 3
    Check-DbStep "lab paper"
    & $oe lab mark | Select-Object -Last 3
    Check-DbStep "lab mark"

    # Lobbying and contracts (ADR 0020) come last: nothing else reads them, the
    # monthly contracts run takes about an hour, and when one of these sites is
    # down the day still counts as up to date.
    if (-not $Quick) {
        # Only tops up what a first sweep (run by you, see docs/how-to-run.md) read.
        Say "lobbying reports posted since the last run (lda.gov)"
        & $oe lda-reports --if-swept | Select-Object -Last 3
        if ($LASTEXITCODE -ne 0) { Say "lobbying reports: not updated (see above); the next run tries again" }
        Say "federal contracts (USAspending, at most once every 30 days; then about an hour)"
        & $oe federal-contracts --max-age-days 30 | Select-Object -Last 3
        if ($LASTEXITCODE -ne 0) { Say "federal contracts: not updated (see above); the next run goes on from here" }
        # Form N-PX (ADR 0021): mostly filed in August. Only after a first run of
        # `oe npx`, and at most 2,000 new filings a run (about ten minutes).
        Say "proxy voting records filed since the last run (Form N-PX)"
        & $oe npx --if-loaded --max 2000 | Select-Object -Last 6
        if ($LASTEXITCODE -ne 0) { Say "voting records: not all updated (see above); the next run tries again" }
    }

    # The rebuilds above analyze the tables they refill; this last pass also sets
    # the visibility maps after the day's loads (the first one, after db-load,
    # gives the steps in between fresh numbers).
    Say "refreshing the database statistics (end of run)"
    & $oe db-maintain --if-changed
    Check-DbStep "db-maintain (end of run)"

    if ($dbFailed.Count -gt 0) {
        Say "done, but not marked up to date: database step(s) failed ($($dbFailed -join ', ')). Run .\scripts\update.ps1 again."
        exit 4
    }
    if ($failed.Count -gt 0) {
        Say "done, but not marked up to date: $($failed -join ', ') had failed days. Run .\scripts\update.ps1 again."
        exit 2
    }
    # Not-yet-published days at the end of the range are not done: step back
    # over them (and weekends) so the next run fetches them. A holiday at the
    # end is simply checked again next time.
    $last = $to
    while ($last -ge $start -and ($last.DayOfWeek -in 'Saturday', 'Sunday' -or $noIndex.ContainsKey($last.ToString("yyyy-MM-dd")))) {
        $last = $last.AddDays(-1)
    }
    if ($last -lt $start) { Say "done: no new daily index yet after $($start.AddDays(-1).ToString('yyyy-MM-dd'))"; exit 0 }
    $b = $last.ToString("yyyy-MM-dd")
    if ($last -lt $to) { Say "the SEC has not published $($last.AddDays(1).ToString('yyyy-MM-dd')) to $($to.ToString('yyyy-MM-dd')) yet: the next run starts there" }
    Set-Content $stateFile $b
    $note = Get-BackupNote $repo
    if ($note) { Say $note }
    Say "done: up to date through $b"
}
finally {
    Remove-Item $lock -ErrorAction SilentlyContinue
}
