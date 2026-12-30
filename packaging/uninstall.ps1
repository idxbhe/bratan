# Remove a per-user Bratan install (the folder this script is in). Settings, layout and logs under
# %APPDATA%\bratan and %LOCALAPPDATA%\bratan are kept; delete those yourself to remove everything.
# Only what install.ps1 put there is deleted: the folder itself goes only if nothing else is in it.
param([switch]$DryRun)
$ErrorActionPreference = 'Stop'
$prefix = $PSScriptRoot
. "$prefix\setup.ps1"
$setup = Get-BratanRegistrationValues $script:SetupKey
if ($setup -and $setup.InstallLocation.TrimEnd('\') -eq $prefix) {
    throw 'Remove this Bratan Setup installation from Windows Settings > Apps.'
}
Assert-BratanStopped $prefix

$payload = Import-PowerShellDataFile -LiteralPath "$prefix\payload.psd1"
$installed = $payload.Binaries + $payload.Support + @($payload.Assets.Keys) + @('bratan-cli.exe.old', 'br.exe.old', 'wr.exe.old')
$remove = @($installed | ForEach-Object { Join-Path $prefix $_ } | Where-Object { Test-Path $_ })
$key = $script:ZipKey
$registration = Get-BratanRegistrationValues $key
$ours = $registration.InstallLocation -eq $prefix
Unregister-BratanTerminal $prefix $registration -DryRun:$DryRun
if ($DryRun) {
    "dry run: would remove $prefix from the user PATH, the Start Menu shortcut if it points here$(if ($ours) { ', the HKCU uninstall entry' }), and:"
    $remove
    "then $prefix itself if nothing else is left in it"
    return
}

if ($ours) { Set-BratanUserPath $prefix $key $false }
Remove-BratanShortcut $prefix
# A copy run from elsewhere (e.g. the unpacked zip) must not drop the real install's entry.
if ($ours) { Remove-Item -Recurse -Force $key }
# This script is one of the files: finish from a detached shell.
$q = { "'" + ($args[0] -replace "'", "''") + "'" }
$list = ($remove | ForEach-Object { & $q $_ }) -join ','
$dir = & $q $prefix
Start-Process powershell.exe -WindowStyle Hidden -ArgumentList "-NoProfile -Command Start-Sleep 1; Remove-Item -Recurse -Force $list; if (-not (Get-ChildItem -Force $dir)) { Remove-Item $dir }"
"Bratan removed"
