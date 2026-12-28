# Install Bratan for the current user (no admin): run from the unpacked release folder, or remotely:
#   irm https://idxbhe.github.io/xraith/install.ps1 | iex
#   install.ps1 [-Prefix <dir>] [-TerminalPackage <signed.msix>] [-DryRun]
# Copies the files to <Prefix> (default %LOCALAPPDATA%\Programs\Bratan), puts bratan-cli.exe and wr.exe on the user PATH,
# creates the Start Menu shortcut (with the app id toasts need) and an "Apps & features" entry.
# -DryRun copies the files but changes nothing else (PATH, Start Menu, registry) and says what it would do.
param([string]$Prefix = (Join-Path $env:LOCALAPPDATA 'Programs\Bratan'), [switch]$DryRun, [string]$TerminalPackage)
$ErrorActionPreference = 'Stop'
if ($TerminalPackage) { $TerminalPackage = (Resolve-Path -LiteralPath $TerminalPackage).Path }
$src = $PSScriptRoot

# Run remotely (no release files alongside): fetch the latest release and run the installer it ships.
# A separate process, since the default execution policy blocks running a downloaded .ps1 file.
if (-not $src -or -not (Test-Path (Join-Path $src 'bratan.exe'))) {
    $rel = Invoke-RestMethod 'https://api.github.com/repos/idxbhe/xraith/releases/latest'
    $asset = $rel.assets | Where-Object name -Like 'bratan-*-x64.zip' | Select-Object -First 1
    if (-not $asset) { throw "release $($rel.tag_name) has no x64 zip" }
    $tmp = Join-Path ([IO.Path]::GetTempPath()) "bratan-install-$([guid]::NewGuid())"
    New-Item -ItemType Directory $tmp | Out-Null
    try {
        "downloading Bratan $($rel.tag_name)"
        $zip = Join-Path $tmp $asset.name
        Invoke-WebRequest $asset.browser_download_url -OutFile $zip -UseBasicParsing
        # Not Expand-Archive: Windows PowerShell started under PowerShell 7 (as `bratan-cli update` does) inherits
        # its PSModulePath and loads the PowerShell 7 Archive module, which fails here.
        Add-Type -AssemblyName System.IO.Compression.FileSystem
        [IO.Compression.ZipFile]::ExtractToDirectory($zip, (Join-Path $tmp 'files'))
        $run = '-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', (Join-Path $tmp 'files\install.ps1'), '-Prefix', $Prefix
        if ($DryRun) { $run += '-DryRun' }
        if ($TerminalPackage) { $run += '-TerminalPackage', $TerminalPackage }
        & powershell.exe @run
        if ($LASTEXITCODE) { throw "the installer failed (exit $LASTEXITCODE)" }
    } finally {
        Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
    }
    return
}
$files = 'bratan.exe', 'bratan-cli.exe', 'wr.exe', 'OpenConsole.exe', 'conpty.dll', 'install.ps1', 'uninstall.ps1', 'THIRD-PARTY-NOTICES.txt', 'LICENSE-libghostty-rs.txt'
$files += 'terminal.ps1'
foreach ($f in $files) { if (-not (Test-Path (Join-Path $src $f))) { throw "missing $f next to install.ps1" } }
$Prefix = [IO.Path]::GetFullPath($Prefix)
if ($Prefix -eq [IO.Path]::GetPathRoot($Prefix)) { throw 'Choose an installation directory below the drive root.' }
$Prefix = $Prefix.TrimEnd('\')
$key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Bratan'
$owner = (Get-ItemProperty -LiteralPath $key -ErrorAction SilentlyContinue).TerminalLocation
if ($owner -and $owner -ne $Prefix -and !$DryRun) {
    throw 'Uninstall the registered Bratan installation before changing its location.'
}
if ($TerminalPackage) {
    . (Join-Path $src 'terminal.ps1')
    # Reject a downgrade or conflicting registration before replacing any files.
    $null = Test-BratanTerminalUpdate $TerminalPackage $Prefix $key
}

# Replacing files under a running Bratan would fail half-way; refuse instead.
$target = [IO.Path]::GetFullPath((Join-Path $Prefix 'bratan.exe'))
$running = Get-CimInstance Win32_Process -Filter "Name='bratan.exe'" | Where-Object { $_.ExecutablePath -and ([IO.Path]::GetFullPath($_.ExecutablePath) -eq $target) }
if ($running) { throw "Bratan is running from $Prefix (pids $($running.ProcessId -join ', ')); close it (and run 'bratan-cli ctl server-stop') first" }

New-Item -ItemType Directory -Force $Prefix | Out-Null
foreach ($f in $files) { Copy-Item (Join-Path $src $f) $Prefix -Force }
Remove-Item -Recurse -Force (Join-Path $Prefix 'themes') -ErrorAction SilentlyContinue
Copy-Item -Recurse (Join-Path $src 'themes') (Join-Path $Prefix 'themes')
"installed to $Prefix"

$version = (Get-Item (Join-Path $Prefix 'bratan.exe')).VersionInfo.ProductVersion
if ($DryRun) {
    "dry run: would add $Prefix to the user PATH, run 'bratan.exe --register' (Start Menu shortcut) and write HKCU uninstall entry 'Bratan'"
    return
}

$path = [Environment]::GetEnvironmentVariable('Path', 'User')
if (-not (($path -split ';') -contains $Prefix)) {
    [Environment]::SetEnvironmentVariable('Path', (($path.TrimEnd(';'), $Prefix) -join ';').TrimStart(';'), 'User')
    "added $Prefix to the user PATH (new terminals see it)"
}
& (Join-Path $Prefix 'bratan.exe') --register | Out-Null
if ($LASTEXITCODE) { Write-Warning "could not create the Start Menu shortcut; Bratan creates it on first start" }

if (!(Test-Path -LiteralPath $key)) { New-Item -Force $key | Out-Null }
$props = @{
    DisplayName = 'Bratan'
    DisplayVersion = $version
    Publisher = 'Bratan'
    InstallLocation = $Prefix
    DisplayIcon = (Join-Path $Prefix 'bratan.exe')
    UninstallString = "powershell.exe -NoProfile -ExecutionPolicy Bypass -File `"$(Join-Path $Prefix 'uninstall.ps1')`""
    NoModify = 1
    NoRepair = 1
}
foreach ($k in $props.Keys) { New-ItemProperty -Force -Path $key -Name $k -Value $props[$k] | Out-Null }
if ($TerminalPackage) { Register-BratanTerminal $TerminalPackage $Prefix $key }
"done: start Bratan from the Start Menu, or run 'bratan' / 'bratan-cli' in a new terminal"
