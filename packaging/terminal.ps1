# Per-user Windows default terminal integration. Windows owns both delegation values.
# Dot-source this file from Windows PowerShell. No elevation or certificate import.
function Get-BratanTerminalPackage {
    Get-AppxPackage -Name Bratan.Terminal | Where-Object { $_.Publisher -eq 'CN=Bratan' }
}

function Test-BratanTerminalPackage([string]$Package) {
    $os = Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion'
    $build = [int]$os.CurrentBuildNumber
    if ($build -lt 22000 -and !($build -eq 19045 -and $os.UBR -ge 3031)) {
        throw 'Windows default terminal selection requires Windows 11 or Windows 10 22H2 with KB5026435 or later.'
    }
    $hostPackage = Get-AppxPackage -Name Microsoft.WindowsTerminal |
        Where-Object { $_.PackageFamilyName -eq 'Microsoft.WindowsTerminal_8wekyb3d8bbwe' -and [version]$_.Version -ge [version]'1.24' -and $_.Status -eq 'Ok' }
    if (!$hostPackage) { throw 'Install Windows Terminal (stable, 1.24 or later) before registering Bratan.' }
    if (!(Get-Command Add-AppxPackage).Parameters.ContainsKey('ExternalLocation')) {
        throw 'Run the installer in Windows PowerShell with the Appx module.'
    }
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $zip = [IO.Compression.ZipFile]::OpenRead($Package)
    try {
        if (!$zip.GetEntry('AppxSignature.p7x')) { throw 'The Bratan identity package must be signed.' }
        $reader = [IO.StreamReader]::new($zip.GetEntry('AppxManifest.xml').Open())
        try { [xml]$manifest = $reader.ReadToEnd() } finally { $reader.Dispose() }
        $identity = $manifest.Package.Identity
        if ($identity.Name -ne 'Bratan.Terminal' -or $identity.Publisher -ne 'CN=Bratan' -or
            $manifest.Package.Applications.Application.Executable -ne 'bratan.exe') {
            throw 'Unexpected Bratan identity package.'
        }
        return [version]$identity.Version
    } finally { $zip.Dispose() }
}

function Register-BratanTerminal([string]$Package, [string]$Location, [string]$Key) {
    $version = Test-BratanTerminalPackage $Package
    $existing = Get-BratanTerminalPackage
    $owner = (Get-ItemProperty -LiteralPath $Key -ErrorAction SilentlyContinue).TerminalLocation
    if ($existing -and $owner -ne $Location) { throw 'A different install owns the Bratan identity package.' }
    if ($existing -and [version]$existing.Version -gt $version) { throw 'Cannot downgrade the Bratan identity package.' }
    if (!$existing -or [version]$existing.Version -lt $version) {
        # Windows Deployment checks the signature and trust chain. Keep the
        # family and COM class stable during upgrades, including when selected.
        Add-AppxPackage -Path $Package -ExternalLocation $Location -ErrorAction Stop
    }
    New-ItemProperty -LiteralPath $Key -Name TerminalLocation -Value $Location -PropertyType String -Force | Out-Null
}

function Unregister-BratanTerminal([string]$Location, [string]$Key) {
    $owner = (Get-ItemProperty -LiteralPath $Key -ErrorAction SilentlyContinue).TerminalLocation
    if (!$owner -or $owner -ne $Location) { return }
    $package = Get-BratanTerminalPackage
    if (!$package) { return }
    $choice = Get-ItemProperty -LiteralPath 'HKCU:\Console\%%Startup' -ErrorAction SilentlyContinue
    if ($choice.DelegationTerminal -eq '{C57C5853-136D-4968-94A8-5A402F38D150}') {
        throw 'Bratan is still the default terminal. Choose a different terminal in Windows Terminal > Settings > Startup, then retry uninstall.'
    }
    Remove-AppxPackage -Package $package.PackageFullName -ErrorAction Stop
}
