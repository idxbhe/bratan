# Remove a per-user Bratan install (the folder this script is in). Settings, layout and logs under
# %APPDATA%\bratan and %LOCALAPPDATA%\bratan are kept; delete those yourself to remove everything.
# Only what install.ps1 put there is deleted: the folder itself goes only if nothing else is in it.
param([switch]$DryRun)
$ErrorActionPreference = 'Stop'
$prefix = $PSScriptRoot
$target = [IO.Path]::GetFullPath((Join-Path $prefix 'bratan.exe'))
$running = Get-CimInstance Win32_Process -Filter "Name='bratan.exe'" | Where-Object { $_.ExecutablePath -and ([IO.Path]::GetFullPath($_.ExecutablePath) -eq $target) }
if ($running) { throw "Bratan is running from $prefix (pids $($running.ProcessId -join ', ')); close it (and run 'bratan-cli ctl server-stop') first" }

# Keep in step with install.ps1's file list.
$installed = 'bratan.exe', 'bratan-cli.exe', 'wr.exe', 'bratan-cli.exe.old', 'wr.exe.old', 'OpenConsole.exe', 'conpty.dll', 'install.ps1', 'uninstall.ps1', 'THIRD-PARTY-NOTICES.txt', 'LICENSE-libghostty-rs.txt', 'themes'
$installed += 'terminal.ps1'
$remove = @($installed | ForEach-Object { Join-Path $prefix $_ } | Where-Object { Test-Path $_ })
$key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Bratan'
. (Join-Path $prefix 'terminal.ps1')
$registration = Get-BratanRegistrationValues $key
$ours = $registration.InstallLocation -eq $prefix
Unregister-BratanTerminal $prefix $registration -DryRun:$DryRun
if ($DryRun) {
    "dry run: would remove $prefix from the user PATH, the Start Menu shortcut if it points here$(if ($ours) { ', the HKCU uninstall entry' }), and:"
    $remove
    "then $prefix itself if nothing else is left in it"
    return
}

$path = [Environment]::GetEnvironmentVariable('Path', 'User')
if (($path -split ';') -contains $prefix) {
    [Environment]::SetEnvironmentVariable('Path', ((($path -split ';') | Where-Object { $_ -and $_ -ne $prefix }) -join ';'), 'User')
}
$lnk = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs\Bratan.lnk'
if ((Test-Path $lnk) -and ((New-Object -ComObject WScript.Shell).CreateShortcut($lnk).TargetPath -eq $target)) { Remove-Item $lnk }
# A copy run from elsewhere (e.g. the unpacked zip) must not drop the real install's entry.
if ($ours) { Remove-Item -Recurse -Force $key }
# This script is one of the files: finish from a detached shell.
$q = { "'" + ($args[0] -replace "'", "''") + "'" }
$list = ($remove | ForEach-Object { & $q $_ }) -join ','
$dir = & $q $prefix
Start-Process powershell.exe -WindowStyle Hidden -ArgumentList "-NoProfile -Command Start-Sleep 1; Remove-Item -Recurse -Force $list; if (-not (Get-ChildItem -Force $dir)) { Remove-Item $dir }"
"Bratan removed"
