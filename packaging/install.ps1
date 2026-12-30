# Install Bratan for the current user (no admin): run from the unpacked release folder, or remotely:
#   irm https://idxbhe.github.io/xraith/install.ps1 | iex
#   install.ps1 [-Prefix <dir>] [-TerminalPackage <signed.msix>] [-DryRun]
# Copies the files to <Prefix> (default %LOCALAPPDATA%\Programs\Bratan), puts bratan-cli.exe and br.exe on the user PATH,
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
    # bratan-cli update also calls this bootstrap. Keep Inno's uninstall log,
    # PATH preference and optional package owner across in-place updates.
    $setupKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Bratan_is1'
    $useSetup = Test-Path -LiteralPath $setupKey
    if ($useSetup) {
        $installed = (Get-ItemProperty -LiteralPath $setupKey).InstallLocation.TrimEnd('\')
        if ($installed -ne [IO.Path]::GetFullPath($Prefix).TrimEnd('\') -or $DryRun -or $TerminalPackage) {
            throw 'Use Bratan Setup to update this installation in its original folder.'
        }
    }
    $version = $rel.tag_name.TrimStart('v')
    if ($version -notmatch '^\d+\.\d+\.\d+$') { throw 'Unexpected Bratan release version.' }
    $name = if ($useSetup) { "Bratan-Setup-$version-x64.exe" } else { "bratan-$version-x64.zip" }
    $asset = $rel.assets | Where-Object name -eq $name | Select-Object -First 1
    if (!$asset) { throw "release $($rel.tag_name) has no $name" }
    $tmp = Join-Path ([IO.Path]::GetTempPath()) "bratan-install-$([guid]::NewGuid())"
    New-Item -ItemType Directory $tmp | Out-Null
    try {
        "downloading Bratan $($rel.tag_name)"
        $download = Join-Path $tmp $name
        Invoke-WebRequest $asset.browser_download_url -OutFile $download -UseBasicParsing
        if ($useSetup) {
            $process = Start-Process -FilePath $download -ArgumentList '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART' -WindowStyle Hidden -PassThru -Wait
            if ($process.ExitCode) { throw "Bratan Setup failed (exit $($process.ExitCode))" }
            return
        }
        # Not Expand-Archive: Windows PowerShell started under PowerShell 7 (as `bratan-cli update` does) inherits
        # its PSModulePath and loads the PowerShell 7 Archive module, which fails here.
        Add-Type -AssemblyName System.IO.Compression.FileSystem
        [IO.Compression.ZipFile]::ExtractToDirectory($download, (Join-Path $tmp 'files'))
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
$payload = Import-PowerShellDataFile -LiteralPath "$src\payload.psd1"
$files = $payload.Binaries + $payload.Support + @($payload.Assets.Keys)
foreach ($f in $files) { if (!(Test-Path -LiteralPath "$src\$f")) { throw "missing $f next to install.ps1" } }
$Prefix = [IO.Path]::GetFullPath($Prefix)
if ($Prefix -eq [IO.Path]::GetPathRoot($Prefix)) { throw 'Choose an installation directory below the drive root.' }
$Prefix = $Prefix.TrimEnd('\')
if ($Prefix.Contains(';')) { throw 'Choose a folder without a semicolon for PATH.' }
. "$src\setup.ps1"
$key = $script:ZipKey
$setup = Get-BratanRegistrationValues $script:SetupKey
if ($setup -and (!$DryRun -or $setup.InstallLocation.TrimEnd('\') -eq $Prefix)) {
    throw 'Use Bratan Setup to update this installation.'
}
$owner = (Get-BratanRegistrationValues $key).TerminalLocation
if ($owner -and $owner -ne $Prefix -and !$DryRun) {
    throw 'Uninstall the registered Bratan installation before changing its location.'
}
if ($TerminalPackage) {
    # Reject a downgrade or conflicting registration before replacing any files.
    $null = Test-BratanTerminalUpdate $TerminalPackage $Prefix $owner
}

# Replacing files under a running Bratan would fail half-way; refuse instead.
Assert-BratanStopped $Prefix

New-Item -ItemType Directory -Force $Prefix | Out-Null
foreach ($f in $files) { Copy-Item -LiteralPath "$src\$f" -Destination $Prefix -Recurse -Force }
Remove-BratanLegacyAlias $Prefix
"installed to $Prefix"

$version = (Get-Item (Join-Path $Prefix 'bratan.exe')).VersionInfo.ProductVersion
if ($DryRun) {
    "dry run: would add $Prefix to the user PATH, run 'bratan.exe --register' (Start Menu shortcut) and write HKCU uninstall entry 'Bratan'"
    return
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
Set-BratanUserPath $Prefix $key $true
if ($TerminalPackage) { Register-BratanTerminal $TerminalPackage $Prefix $key }
"done: start Bratan from the Start Menu, or run 'bratan' / 'bratan-cli' in a new terminal"
