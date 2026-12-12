<#
.SYNOPSIS
  Run an oe_research command on a Google Colab runtime and bring the results home.

.DESCRIPTION
  1. Prints the compute-unit balance.
  2. Optionally refreshes the exports (`oe model-export --all`, needs the database).
  3. Runs a mandatory preflight & sanitization gate: verifies zero lockbox cases and
     zero Track 2 exports, and strips any price-derived columns (such as `size_band_ord`
     on legacy `insider.next_buyer@1`) into a clean staging folder so zero Stooq/price
     values or House reports can ever leave this machine (ADR 0003).
  4. Packs research/oe_research, research/specs and the sanitized exports into one zip.
  5. Starts a named Colab session (CPU unless -Gpu), uploads, runs, downloads
     data/research/runs/<OutName>/, and ALWAYS stops the session, even on errors.
  6. Prints the balance again and the units spent.

  {EXPORTS} and {OUT} in -Arguments are replaced on the VM.

.EXAMPLE
  .\research\colab\run.ps1 -OutName smoke -Arguments 'check --exports {EXPORTS}'
.EXAMPLE
  .\research\colab\run.ps1 -OutName capacity_v2 -Gpu L4 -Arguments 'capacity-v2 --exports {EXPORTS} --out {OUT}'
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)] [string] $Arguments,
    [Parameter(Mandatory)] [string] $OutName,
    [string] $ExportsDir = "data\research\exports",
    [string] $Session = "oe-research",
    [ValidateSet("", "T4", "L4", "G4", "A100")] [string] $Gpu = "",
    [switch] $Export,
    [switch] $DryRun,
    [string] $Colab = "$env:USERPROFILE\.venvs\colab\Scripts\colab.exe"
)
$ErrorActionPreference = "Stop"
$repo = (Resolve-Path "$PSScriptRoot\..\..").Path
$exports = if ([System.IO.Path]::IsPathRooted($ExportsDir)) { $ExportsDir } else { Join-Path $repo $ExportsDir }
$outDir = Join-Path $repo "data\research\runs\$OutName"
if (-not $DryRun -and -not (Test-Path $Colab)) { throw "Colab CLI not found at $Colab" }

function Get-Balance {
    if (-not (Test-Path $Colab)) { return $null }
    $u = & $Colab usage 2>$null | Out-String
    if ($u -match "Current balance:\s*([\d.]+)") { return [double]$Matches[1] }
    return $null
}

$before = if ($DryRun) { $null } else { Get-Balance }
if ($null -ne $before) { Write-Host "Colab balance before: $before compute units" }

if ($Export) {
    Push-Location $repo
    try { & "$repo\target\release\oe.exe" model-export --all; if ($LASTEXITCODE) { throw "model-export failed" } }
    finally { Pop-Location }
}
if (-not (Get-ChildItem $exports -Recurse -Filter meta.json -ErrorAction SilentlyContinue)) {
    throw "no exports in $exports (run with -Export, or oe model-export --all)"
}

$py = Join-Path $repo "research\.venv\Scripts\python.exe"
if (-not (Test-Path $py)) { $py = "python" }

# Stage sanitized pure-SEC exports and verify preflight gate before packing.
$stage = Join-Path $env:TEMP "oe_stage_$OutName"
$bundle = Join-Path $env:TEMP "oe_bundle_$OutName.zip"
if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
New-Item -ItemType Directory -Force $stage | Out-Null

try {
    Push-Location (Join-Path $repo "research")
    try {
        & $py -m oe_research sanitize --exports $exports --out $stage
        if ($LASTEXITCODE) { throw "preflight/sanitization gate failed" }
    }
    finally { Pop-Location }

    # Pack only the Python package, specs, and sanitized pure-SEC exports.
    & $py -c @"
import os, sys, zipfile
repo, stage, out = sys.argv[1], sys.argv[2], sys.argv[3]
with zipfile.ZipFile(out, 'w', zipfile.ZIP_DEFLATED) as z:
    for top, prefix in ((os.path.join(repo, 'research', 'oe_research'), 'research/oe_research'),
                        (os.path.join(repo, 'research', 'specs'), 'research/specs'),
                        (stage, 'exports')):
        for base, dirs, files in os.walk(top):
            dirs[:] = [d for d in dirs if d != '__pycache__']
            for f in files:
                if f.endswith('.pyc'):
                    continue
                p = os.path.join(base, f)
                z.write(p, prefix + '/' + os.path.relpath(p, top).replace(os.sep, '/'))
print('bundle', round(os.path.getsize(out) / 1e6, 1), 'MB')
"@ $repo $stage $bundle
    if ($LASTEXITCODE) { throw "could not build the bundle" }

    if ($DryRun) {
        Write-Host "DryRun OK: sanitized bundle built and verified at $bundle (nothing uploaded)."
        return
    }

    $started = Get-Date
    $sessionStarted = $false
    try {
        $newArgs = @("new", "-s", $Session)
        if ($Gpu) { $newArgs += @("--gpu", $Gpu) }
        & $Colab @newArgs
        if ($LASTEXITCODE) { throw "colab new failed" }
        $sessionStarted = $true
        & $Colab upload -s $Session $bundle /content/oe_bundle.zip
        if ($LASTEXITCODE) { throw "upload failed" }
        & $Colab exec -s $Session --timeout 0 --env "OE_ARGS=$Arguments" -f (Join-Path $PSScriptRoot "remote_main.py")
        $runCode = $LASTEXITCODE
        New-Item -ItemType Directory -Force $outDir | Out-Null
        $zip = Join-Path $outDir "colab_out.zip"
        & $Colab download -s $Session /content/oe_out.zip $zip
        if ($LASTEXITCODE -eq 0 -and (Test-Path $zip)) {
            Expand-Archive -Force $zip $outDir
            Remove-Item $zip
            Write-Host "Results in $outDir"
        }
        if ($runCode) { throw "the run on Colab exited with $runCode" }
    }
    finally {
        if ($sessionStarted) { & $Colab stop -s $Session }
        $after = Get-Balance
        $mins = [math]::Round(((Get-Date) - $started).TotalMinutes, 1)
        if ($null -ne $before -and $null -ne $after) {
            Write-Host ("Colab balance after: {0} ({1:N2} units spent, {2} min)" -f $after, ($before - $after), $mins)
        }
    }
}
finally {
    Remove-Item -Recurse -Force $stage -ErrorAction SilentlyContinue
    if (-not $DryRun) { Remove-Item $bundle -ErrorAction SilentlyContinue }
}
