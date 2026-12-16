<#
.SYNOPSIS
  Saves the PostgreSQL database to one file in data\backup\ (pg_dump, custom format,
  compressed), checks the file can be read back, and keeps only the newest few.

.EXAMPLE
  .\scripts\backup.ps1               # core: everything that cannot be rebuilt (a few GB)
  .\scripts\backup.ps1 -Mode full    # every table, rebuildable ones included (about a third of the database size)
  .\scripts\backup.ps1 -Keep 5       # keep the 5 newest of this mode

.NOTES
  - core leaves out the DATA (not the empty tables) of the big derived tables that
    one command rebuilds from the ledger or from files that are still on disk:
    f13_position, f13_holding_member, nport_holding, price_daily, outcome,
    event_feed, f13_event_cache, study_case, people_*, issuer_shares,
    shares_outstanding_fact, financial_fact, issuer_filing_item. Everything else is
    in it, including the ledger, the registry corrections' history, the studies'
    and models' records (a model's spent lockbox window lives in the database
    and cannot be rebuilt). `scripts\restore.ps1` lists the rebuild commands.
  - Not in any backup: the files under data\ (downloads, the Stooq price file, the
    House reports). Copy those yourself if they matter: the SEC files can be
    downloaded again; the House reports and the price file cannot be fetched
    by a program (see docs\how-to-run.md, "Size and backups").
  - Reads the database while it is in use (a consistent snapshot); safe to run
    beside the app, but not worth running during a big load.
  - Takes the container name from docker\compose.yaml (oe-postgres) and the user
    from the development setup (oe).
#>
[CmdletBinding()]
param(
    [ValidateSet('core', 'full')][string]$Mode = 'core',
    [string]$Out,
    [int]$Keep = 3,
    [string]$Database = 'ownership',
    [string]$Container = 'oe-postgres'
)
$ErrorActionPreference = 'Continue'   # native programs write notices to stderr; every step checks its exit code
$repo = Split-Path -Parent $PSScriptRoot
Set-Location $repo
if (-not $Out) { $Out = Join-Path $repo 'data\backup' }
function Say([string]$t) { Write-Host "$(Get-Date -Format T) $t" }

if ($Keep -lt 1) { throw "-Keep must be at least 1" }
if ($Database -notmatch '^[a-z_][a-z0-9_]{0,62}$') { throw "-Database must be a lowercase PostgreSQL identifier (a-z, 0-9, _)" }
if ($Container -notmatch '^[A-Za-z0-9_.-]+$') { throw "-Container may hold only letters, digits, dots, hyphens and underscores" }
$running = docker ps --filter "name=^$Container$" --format '{{.Names}}' 2>$null
if ($running -ne $Container) { throw "The database container '$Container' is not running (docker-compose -f docker/compose.yaml up -d)." }

# The data of these tables is left out of a core backup (their definitions stay).
# Companion tracking tables (f13_member_set, nport_data_set, shares_outstanding_load,
# outcome_build, f13_event_period, lab_signal_build) are excluded alongside their data
# tables so rebuild commands after a restore do not skip empty tables.
$derived = @(
    'f13_position', 'f13_holding_member', 'f13_member_set',
    'nport_holding', 'nport_data_set', 'nport_filing', 'nport_current',
    'price_daily', 'outcome', 'outcome_build',
    'event_feed', 'f13_event_cache', 'f13_event_period',
    'study_case', 'people_token', 'people_candidate', 'people_name',
    'issuer_shares', 'shares_outstanding_fact', 'shares_outstanding_load',
    'financial_fact', 'issuer_filing_item',
    'lab_signal', 'lab_pool', 'lab_signal_build'
)
$exclude = ''
if ($Mode -eq 'core') { $exclude = ($derived | ForEach-Object { "--exclude-table-data=public.$_" }) -join ' ' }

New-Item -ItemType Directory -Force $Out | Out-Null
$Out = (Resolve-Path $Out).Path
$stamp = Get-Date -Format 'yyyyMMdd-HHmm'
$name = "$Database-$Mode-$stamp.dump"
$final = Join-Path $Out $name
$part = "$final.part"
if (Test-Path $part) { Remove-Item $part -Force }

$freeNote = ''
if ($Out -match '^([A-Za-z]):') {
    $drv = Get-PSDrive -Name $Matches[1] -ErrorAction SilentlyContinue
    if ($drv) { $freeNote = " ($([math]::Round($drv.Free / 1GB)) GB free on that drive)" }
}
Say "Backing up '$Database' ($Mode) to $final$freeNote"
$t0 = Get-Date
# cmd's redirection writes the bytes as they are; PowerShell's would re-encode them.
$cmd = "docker exec $Container pg_dump -U oe -Fc -Z 3 $exclude $Database > `"$part`""
cmd /c $cmd
if ($LASTEXITCODE -ne 0) { Remove-Item $part -Force -ErrorAction SilentlyContinue; throw "pg_dump failed (exit $LASTEXITCODE)" }
$size = (Get-Item $part).Length
if ($size -lt 1024) { Remove-Item $part -Force; throw "The dump is only $size bytes: something is wrong." }

# The file must be readable: pg_restore --list reads the whole table of contents.
$toc = cmd /c "docker exec -i $Container pg_restore --list < `"$part`""
if ($LASTEXITCODE -ne 0 -or -not $toc) { throw "The dump could not be read back (pg_restore --list failed); the partial file $part was kept." }
$entries = ($toc | Where-Object { $_ -match '^\d+;' }).Count

Move-Item $part $final -Force
Say ("Done in {0:N0} s: {1:N2} GB, {2} objects, checked with pg_restore --list" -f ((Get-Date) - $t0).TotalSeconds, ($size / 1GB), $entries)

# Keep the newest few of this database and mode.
$old = Get-ChildItem $Out -Filter "$Database-$Mode-*.dump" | Sort-Object Name -Descending | Select-Object -Skip $Keep
foreach ($f in $old) { Say "Removing the older backup $($f.Name)"; Remove-Item $f.FullName -Force }
Say "Restore it with: .\scripts\restore.ps1 -From `"$final`""
