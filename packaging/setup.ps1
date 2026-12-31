# Windows PowerShell bridge for Inno Setup. The ZIP scripts also use the
# path and process checks below. Windows owns the terminal selection.
param(
    [ValidateSet('Offer', 'Check', 'Finish', 'Remove')][string]$Action,
    [string]$Location, [string]$Package, [switch]$AddPath,
    [string]$DesktopLink, [switch]$DesktopIcon, [switch]$StartMenuIcon
)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\terminal.ps1"
$script:ZipKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Bratan'
$script:SetupKey = "${script:ZipKey}_is1"
# Inno deletes and recreates its Apps key on every upgrade.
$script:StateKey = 'HKCU:\Software\Bratan\Installer'

function Assert-BratanStopped([string]$Directory) {
    # The CLI updater renames its own executable to *.old while it waits
    # for Setup. Only a process using a file we will replace blocks the update.
    $running = Get-CimInstance Win32_Process -Filter "Name='bratan.exe' OR Name='bratan-cli.exe' OR Name='br.exe' OR Name='wr.exe'" |
        Where-Object { $_.ExecutablePath -and [IO.Path]::GetDirectoryName($_.ExecutablePath) -eq $Directory -and
            [IO.Path]::GetExtension($_.ExecutablePath) -eq '.exe' -and (Test-Path -LiteralPath $_.ExecutablePath) }
    if ($running) {
        throw "Close Bratan and run 'bratan-cli ctl server-stop' from another terminal before continuing."
    }
}

function Remove-BratanLegacyAlias([string]$Directory) {
    # An older Bratan installation may have left its alias alongside the new CLI.
    $legacy = Get-Item -LiteralPath "$Directory\wr.exe" -ErrorAction SilentlyContinue
    if ($legacy.VersionInfo.ProductName -eq 'Bratan') {
        Remove-Item -LiteralPath $legacy.FullName
    }
}

function Remove-BratanShortcut(
    [string]$Directory,
    [string]$lnk = "$env:APPDATA\Microsoft\Windows\Start Menu\Programs\Bratan.lnk"
) {
    if ((Test-Path -LiteralPath $lnk) -and
        (New-Object -ComObject WScript.Shell).CreateShortcut($lnk).TargetPath -eq "$Directory\bratan.exe") {
        Remove-Item -LiteralPath $lnk
    }
}

function Set-BratanShortcuts([string]$Directory, [string]$Desktop, [bool]$KeepDesktop, [bool]$KeepStartMenu) {
    $marker = "$Directory\bratan.no-start-menu"
    if ($KeepStartMenu) {
        if (Test-Path -LiteralPath $marker -PathType Leaf) { Remove-Item -LiteralPath $marker }
    } else {
        [IO.File]::WriteAllText($marker, '')
        Remove-BratanShortcut $Directory
    }
    if (!$KeepDesktop) { Remove-BratanShortcut $Directory $Desktop }
}

function Set-BratanUserPath([string]$Directory, [string]$Key, [bool]$Enabled) {
    # Preserve unexpanded variables, empty segments, and the registry value type.
    $environment = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment', $true)
    try {
        $raw = $environment.GetValue('Path', $null, 'DoNotExpandEnvironmentNames')
        $parts = @(([string]$raw) -split ';')
        $owned = (Get-BratanRegistrationValues $Key).PathLocation -eq $Directory
        $kind = if ($null -eq $raw) { 'ExpandString' } else { $environment.GetValueKind('Path') }
        if ($Enabled) {
            foreach ($part in $parts) {
                if ([Environment]::ExpandEnvironmentVariables($part.Trim().Trim('"')).TrimEnd('\') -eq $Directory) { return }
            }
            $value = if ($raw) { "$raw;$Directory" } else { $Directory }
            New-ItemProperty -LiteralPath $Key -Name PathLocation -Value $Directory -Force | Out-Null
            $environment.SetValue('Path', $value, $kind)
        } elseif ($owned) {
            $index = [Array]::LastIndexOf($parts, $Directory)
            if ($index -ge 0) {
                $keep = for ($i = 0; $i -lt $parts.Count; $i++) { if ($i -ne $index) { $parts[$i] } }
                $environment.SetValue('Path', ($keep -join ';'), $kind)
            }
            Remove-ItemProperty -LiteralPath $Key -Name PathLocation
        }
    } finally { if ($environment) { $environment.Dispose() } }
}

if (!$Action) { return }
try {
    if ($Action -eq 'Offer') {
        $null = Test-BratanTerminalPackage $Package
        return
    }
    $Location = [IO.Path]::GetFullPath($Location).TrimEnd('\')
    $setup = Get-BratanRegistrationValues $script:SetupKey
    $zip = Get-BratanRegistrationValues $script:ZipKey
    $state = Get-BratanRegistrationValues $script:StateKey
    foreach ($entry in $setup, $zip, $state) {
        if (!$entry) { continue }
        if (!$entry.InstallLocation -or $entry.InstallLocation.TrimEnd('\') -ne $Location -or
            ($entry.TerminalLocation -and $entry.TerminalLocation -ne $Location)) {
            throw 'Bratan is registered at another location. Repair or uninstall that copy first.'
        }
    }
    if ($Action -ne 'Finish') { Assert-BratanStopped $Location }
    if ($Action -eq 'Check') {
        if ($AddPath -and $Location.Contains(';')) { throw 'Choose a folder without a semicolon to enable PATH.' }
        if ($Package) {
            $owner = if ($state.TerminalLocation) { $state.TerminalLocation } else { $zip.TerminalLocation }
            $null = Test-BratanTerminalUpdate $Package $Location $owner
        }
        return
    }
    if (!$setup) { throw 'Missing Bratan Setup registration. Run Setup again to repair it.' }
    if ($Action -eq 'Remove') {
        if ($zip -or !$state) { throw 'Incomplete installation. Run Setup again to repair it.' }
        Unregister-BratanTerminal $Location $state
        Set-BratanUserPath $Location $script:StateKey $false
        Remove-BratanShortcut $Location
        Remove-BratanShortcut $Location $DesktopLink
        Remove-Item -LiteralPath $script:StateKey -Force
        return
    }
    # Inno has committed its files and Apps entry. Copy both markers before
    # retiring the old ZIP entry, even when upgrading without a sidecar.
    if (!$state) {
        New-Item -Path $script:StateKey -Force | Out-Null
        New-ItemProperty -LiteralPath $script:StateKey -Name InstallLocation -Value $Location | Out-Null
    }
    if ($zip) {
        foreach ($marker in 'TerminalLocation', 'PathLocation') {
            if ($zip.$marker -eq $Location) {
                New-ItemProperty -LiteralPath $script:StateKey -Name $marker -Value $Location -Force | Out-Null
            }
        }
        Remove-Item -LiteralPath $script:ZipKey -Force
    }
    Set-BratanShortcuts $Location $DesktopLink $DesktopIcon $StartMenuIcon
    Remove-BratanLegacyAlias $Location
    Set-BratanUserPath $Location $script:StateKey $AddPath
    if ($Package) { Register-BratanTerminal $Package $Location $script:StateKey }
} catch {
    [Console]::Error.WriteLine($_.Exception.Message)
    exit 1
}
