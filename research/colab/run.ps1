<#
.SYNOPSIS
  Run an oe_research command on a Google Colab runtime and bring the results home.

.DESCRIPTION
  1. Prints the compute-unit balance.
  2. Optionally refreshes the exports (`oe model-export --all`, needs the database).
  3. Packs research/oe_research and data/research/exports into one zip (SEC-derived
     numbers only; prices and House reports are never packed).
  4. Starts a named Colab session (CPU unless -Gpu), uploads, runs, downloads
     data/research/runs/<OutName>/, and ALWAYS stops the session, even on errors.
  5. Prints the balance again and the units spent.

  {EXPORTS} and {OUT} in -Arguments are replaced on the VM.

.EXAMPLE
  .\research\colab\run.ps1 -OutName smoke -Arguments 'check --exports {EXPORTS}'
.EXAMPLE
  .\research\colab\run.ps1 -OutName capacity -Arguments 'capacity --exports {EXPORTS} --out {OUT}'
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)] [string] $Arguments,
    [Parameter(Mandatory)] [string] $OutName,
    [string] $Session = "oe-research",
    [ValidateSet("", "T4", "L4", "G4", "A100")] [string] $Gpu = "",
    [switch] $Export,
    [string] $Colab = "$env:USERPROFILE\.venvs\colab\Scripts\colab.exe"
)
$ErrorActionPreference = "Stop"
$repo = (Resolve-Path "$PSScriptRoot\..\..").Path
$exports = Join-Path $repo "data\research\exports"
$outDir = Join-Path $repo "data\research\runs\$OutName"
if (-not (Test-Path $Colab)) { throw "Colab CLI not found at $Colab" }

function Get-Balance {
    $u = & $Colab usage 2>$null | Out-String
    if ($u -match "Current balance:\s*([\d.]+)") { return [double]$Matches[1] }
    return $null
}

$before = Get-Balance
Write-Host "Colab balance before: $before compute units"

if ($Export) {
    Push-Location $repo
    try { & "$repo\target\release\oe.exe" model-export --all; if ($LASTEXITCODE) { throw "model-export failed" } }
    finally { Pop-Location }
}
if (-not (Get-ChildItem $exports -Recurse -Filter meta.json -ErrorAction SilentlyContinue)) {
    throw "no exports in $exports (run with -Export, or oe model-export --all)"
}

# Bundle: the package and the exports, nothing else.
$bundle = Join-Path $env:TEMP "oe_bundle_$OutName.zip"
$py = Join-Path $repo "research\.venv\Scripts\python.exe"
if (-not (Test-Path $py)) { $py = "python" }
& $py -c @"
import os, sys, zipfile
repo, out = sys.argv[1], sys.argv[2]
with zipfile.ZipFile(out, 'w', zipfile.ZIP_DEFLATED) as z:
    for top, prefix in ((os.path.join(repo, 'research', 'oe_research'), 'research/oe_research'),
                        (os.path.join(repo, 'research', 'specs'), 'research/specs'),
                        (os.path.join(repo, 'data', 'research', 'exports'), 'exports')):
        for base, dirs, files in os.walk(top):
            dirs[:] = [d for d in dirs if d != '__pycache__']
            for f in files:
                if f.endswith('.pyc'):
                    continue
                p = os.path.join(base, f)
                z.write(p, prefix + '/' + os.path.relpath(p, top).replace(os.sep, '/'))
print('bundle', round(os.path.getsize(out) / 1e6, 1), 'MB')
"@ $repo $bundle
if ($LASTEXITCODE) { throw "could not build the bundle" }

$started = Get-Date
try {
    $newArgs = @("new", "-s", $Session)
    if ($Gpu) { $newArgs += @("--gpu", $Gpu) }
    & $Colab @newArgs
    if ($LASTEXITCODE) { throw "colab new failed" }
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
    & $Colab stop -s $Session
    Remove-Item $bundle -ErrorAction SilentlyContinue
    $after = Get-Balance
    $mins = [math]::Round(((Get-Date) - $started).TotalMinutes, 1)
    if ($null -ne $before -and $null -ne $after) {
        Write-Host ("Colab balance after: {0} ({1:N2} units spent, {2} min)" -f $after, ($before - $after), $mins)
    }
}
