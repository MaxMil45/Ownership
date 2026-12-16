<#
.SYNOPSIS
  Restores a backup made by backup.ps1 into a database, by default a scratch one
  (ownership_restore_test), so a backup can be tried without touching the real data.

.EXAMPLE
  .\scripts\restore.ps1 -From data\backup\ownership-core-20261211-1530.dump
  .\scripts\restore.ps1 -From <file> -Compare      # also compare every table's row count with the live database
  .\scripts\restore.ps1 -From <file> -Database ownership -ReplaceLive   # replace the real database (asks nothing: be sure)

.NOTES
  - The target database is dropped and created again. The default target is a
    scratch copy, so this is safe to run any time.
  - Restoring over the live 'ownership' database needs -ReplaceLive. Stop `oe serve`,
    `oe follow` and anything loading first.
  - The dump is copied into the container first (so pg_restore can use 4 jobs):
    have free disk space about the size of the dump.
  - After a core backup the big derived tables are empty; the script lists the
    commands that rebuild them.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$From,
    [string]$Database = 'ownership_restore_test',
    [switch]$ReplaceLive,
    [switch]$Compare,
    [string]$Container = 'oe-postgres'
)
$ErrorActionPreference = 'Continue'   # native programs write notices to stderr; every step checks its exit code
$repo = Split-Path -Parent $PSScriptRoot
Set-Location $repo
function Say([string]$t) { Write-Host "$(Get-Date -Format T) $t" }

if (-not (Test-Path $From)) { throw "No such file: $From" }
$From = (Resolve-Path $From).Path
if ($Database -notmatch '^[a-z_][a-z0-9_]{0,62}$') { throw "-Database must be a lowercase PostgreSQL identifier (a-z, 0-9, _)" }
if ($Container -notmatch '^[A-Za-z0-9_.-]+$') { throw "-Container may hold only letters, digits, dots, hyphens and underscores" }
if ($Database -eq 'ownership' -and -not $ReplaceLive) {
    throw "This would replace the live database. Add -ReplaceLive if that is what you want (stop oe serve and any load first)."
}
$running = docker ps --filter "name=^$Container$" --format '{{.Names}}' 2>$null
if ($running -ne $Container) { throw "The database container '$Container' is not running (docker-compose -f docker/compose.yaml up -d)." }

function Psql([string]$db, [string]$sql) {
    $sql | docker exec -i $Container psql -U oe -d $db -v ON_ERROR_STOP=1 -At -F "`t" -f -
    if ($LASTEXITCODE -ne 0) { throw "psql failed on $db" }
}

$t0 = Get-Date
Say "Copying the dump into the container"
docker cp $From "${Container}:/tmp/restore.dump"
if ($LASTEXITCODE -ne 0) { throw "docker cp failed" }
try {
    Say "Creating an empty database '$Database'"
    Psql 'postgres' "DROP DATABASE IF EXISTS $Database WITH (FORCE); CREATE DATABASE $Database;" | Out-Null
    Say "Restoring (4 jobs)"
    docker exec $Container pg_restore -U oe -d $Database --no-owner --exit-on-error -j 4 /tmp/restore.dump
    if ($LASTEXITCODE -ne 0) { throw "pg_restore failed (exit $LASTEXITCODE)" }
} finally {
    docker exec $Container rm -f /tmp/restore.dump | Out-Null
}
Say "Analyzing"
docker exec $Container vacuumdb -U oe --analyze-only -d $Database | Out-Null

$countSql = @"
SELECT table_name, (xpath('/row/c/text()', query_to_xml(format('select count(*) as c from %I.%I', table_schema, table_name), false, true, '')))[1]::text
FROM information_schema.tables WHERE table_schema = 'public' AND table_type = 'BASE TABLE' ORDER BY 1;
"@
function Counts([string]$db) {
    $h = @{}
    foreach ($line in (Psql $db $countSql)) {
        if ($line) { $p = $line -split "`t"; $h[$p[0]] = [int64]$p[1] }
    }
    return $h
}
$restored = Counts $Database
$empty = $restored.GetEnumerator() | Where-Object { $_.Value -eq 0 } | ForEach-Object { $_.Key } | Sort-Object
Say ("Restored in {0:N0} s: {1} tables, {2} rows in all" -f ((Get-Date) - $t0).TotalSeconds, $restored.Count, ($restored.Values | Measure-Object -Sum).Sum)

$how = [ordered]@{
    'f13_position'            = 'oe bulk-13f --rebuild'
    'f13_holding_member'      = 'oe f13-members'
    'f13_member_set'          = 'oe f13-members'
    'nport_holding'           = 'oe bulk-nport'
    'nport_data_set'          = 'oe bulk-nport'
    'nport_filing'            = 'oe bulk-nport'
    'nport_current'           = 'oe bulk-nport'
    'price_daily'             = 'oe prices-import <the Stooq folder or zip>'
    'outcome'                 = 'oe outcomes-build'
    'outcome_build'           = 'oe outcomes-build'
    'event_feed'              = 'oe events-build'
    'f13_event_cache'         = 'rebuilt by the next oe alerts --db / oe events-build'
    'f13_event_period'        = 'rebuilt by the next oe alerts --db / oe events-build'
    'study_case'              = 'oe study all'
    'people_token'            = 'oe people-index'
    'people_candidate'        = 'oe people-index'
    'people_name'             = 'oe people-index'
    'issuer_shares'           = 'oe shares-outstanding'
    'shares_outstanding_fact' = 'oe shares-outstanding'
    'shares_outstanding_load' = 'oe shares-outstanding'
    'financial_fact'          = 'oe companyfacts-financials'
    'issuer_filing_item'      = 'oe sec-filing-items'
    'lab_signal'              = 'oe lab signals --if-tested'
    'lab_pool'                = 'oe lab signals --if-tested'
    'lab_signal_build'        = 'oe lab signals --if-tested'
}
$missing = $how.Keys | Where-Object { $empty -contains $_ }
if ($missing) {
    Say "These tables are empty (a core backup leaves them out); rebuild them with:"
    $missing | ForEach-Object { Write-Host ("  {0,-26} {1}" -f $_, $how[$_]) }
    Write-Host "  (or run .\scripts\update.ps1, which refreshes most of them)"
}

if ($Compare) {
    if ($Database -eq 'ownership') {
        Say "Skipping -Compare: restored directly over 'ownership'."
    } else {
        Say "Comparing every table's row count with the live database 'ownership'"
        $live = Counts 'ownership'
        $diff = 0
        foreach ($t in ($live.Keys | Sort-Object)) {
            $a = $live[$t]; $b = if ($restored.ContainsKey($t)) { $restored[$t] } else { -1 }
            if ($a -ne $b) {
                $diff++
                $note = if ($how.Contains($t) -and $b -eq 0) { ' (left out of a core backup)' } elseif ($b -eq -1) { ' (missing)' } else { '' }
                Write-Host ("  {0,-30} live {1,14:N0}  restored {2,14:N0}{3}" -f $t, $a, $b, $note)
            }
        }
        if ($diff -eq 0) { Say "Every table has the same number of rows." } else { Say "$diff table(s) differ (rows added since the backup, or tables a core backup leaves out)." }
    }
}
Say "Done. Database '$Database' is ready."
