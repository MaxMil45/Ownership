<#
.SYNOPSIS
  Helpers for start.ps1 and update.ps1 (dot-sourced, not run on its own): checks
  that the database can be reached from Windows, not only inside its container,
  and says what to do when it cannot.
#>

# Can a program on this computer open the port?
function Test-DbPort([int]$Port = 55432) {
    $c = New-Object System.Net.Sockets.TcpClient
    try { return ($c.ConnectAsync('127.0.0.1', $Port).Wait(2000) -and $c.Connected) }
    catch { return $false }
    finally { $c.Dispose() }
}

# The range of ports Windows keeps for itself that holds $Port, or $null.
# Only numbers are read: the headings are in the language of Windows. A range
# marked `*` was set aside on purpose (the fix below) and does not block Docker.
function Get-ReservedRange([int]$Port, [string[]]$Lines = (netsh interface ipv4 show excludedportrange protocol=tcp)) {
    foreach ($l in $Lines) {
        if ($l -match '^\s*(\d+)\s+(\d+)\s*$' -and [int]$Matches[1] -le $Port -and [int]$Matches[2] -ge $Port) {
            return "$($Matches[1])-$($Matches[2])"
        }
    }
    return $null
}

# $true when the database answers on its port. Starts the container again once
# when it runs without its port; otherwise prints why and what to do.
function Confirm-DbPort([int]$Port = 55432, [string]$Container = 'oe-postgres') {
    foreach ($i in 1..5) { if (Test-DbPort $Port) { return $true }; Start-Sleep 1 }
    $range = Get-ReservedRange $Port
    if (-not $range) {
        Write-Host "$(Get-Date -Format T) the database runs but port $Port does not answer; starting its container again"
        docker restart -t 60 $Container *> $null
        foreach ($i in 1..30) { if (Test-DbPort $Port) { return $true }; Start-Sleep 1 }
    }
    if ($range) {
        Write-Host @"

The database is running, but Windows has reserved ports $range, and the
database needs port $Port. Your data is fine. To fix it for good, open
PowerShell as administrator and run these one at a time:

    net stop winnat
    netsh int ipv4 add excludedportrange protocol=tcp startport=$Port numberofports=1 store=persistent
    net start winnat

If the second line says the file is in use, restart the computer and run the
three lines before opening Docker Desktop. Then, in a normal window:

    docker restart -t 60 $Container

and run this script again.
"@
    } else {
        Write-Host "$(Get-Date -Format T) the database container runs, but port $Port cannot be reached. See: docker logs --tail 20 $Container"
    }
    return $false
}

# One line about the newest backup, or $null when it is recent.
function Get-BackupNote([string]$Repo, [int]$MaxDays = 7) {
    $new = Get-ChildItem (Join-Path $Repo 'data\backup') -Filter '*.dump' -ErrorAction SilentlyContinue |
        Sort-Object LastWriteTime -Descending | Select-Object -First 1
    if (-not $new) { return "there is no backup of the database in data\backup: run .\scripts\backup.ps1 (-Out <folder> for another drive)" }
    $days = [int][Math]::Floor(((Get-Date) - $new.LastWriteTime).TotalDays)
    if ($days -lt $MaxDays) { return $null }
    return "the newest backup in data\backup is $days days old: run .\scripts\backup.ps1 (-Out <folder> for another drive)"
}
