# Per-user Windows default terminal integration. Windows owns both delegation values.
# Dot-source this file from Windows PowerShell. No elevation or certificate import.
$script:BratanConsoleClass = '2EACA947-7F5F-4CFA-BA87-8F7FBEEFBE69'
$script:BratanTerminalClass = 'C57C5853-136D-4968-94A8-5A402F38D150'

function Get-BratanTerminalPackage {
    Get-AppxPackage -Name Bratan.Terminal -ErrorAction Stop | Where-Object { $_.Publisher -eq 'CN=Bratan' }
}

function Get-BratanRegistrationValues([string]$Key) {
    # A missing key is normal on first install or when Windows decides.
    # Other read failures must stop us before replacing or removing files.
    try { Get-ItemProperty -LiteralPath $Key -ErrorAction Stop }
    catch [System.Management.Automation.ItemNotFoundException] { return $null }
}

function Test-BratanTerminalManifest([xml]$Manifest) {
    $identity = $Manifest.Package.Identity
    $app = $Manifest.Package.Applications.Application
    if ($identity.Name -ne 'Bratan.Terminal' -or $identity.Publisher -ne 'CN=Bratan' -or
        $identity.ProcessorArchitecture -ne 'x64' -or $Manifest.Package.Properties.AllowExternalContent -ne 'true' -or
        @($app).Count -ne 1 -or $app.Id -ne 'Bratan' -or $app.Executable -ne 'bratan.exe') {
        throw 'Unexpected Bratan identity package.'
    }
    # The picker pairs extensions from one package. A changed class on upgrade
    # would leave an existing selection pointing at a missing COM server.
    $extensions = $app.Extensions.Extension
    $hosts = $extensions | Where-Object Category -eq 'windows.appExtension'
    $console = @($hosts.AppExtension | Where-Object Name -eq 'com.microsoft.windows.console.host')
    $terminal = @($hosts.AppExtension | Where-Object Name -eq 'com.microsoft.windows.terminal.host')
    $com = $extensions | Where-Object Category -eq 'windows.comServer'
    $server = @($com.ComServer.ExeServer | Where-Object { $_.Class.Id -contains $script:BratanTerminalClass })
    if ($console.Count -ne 1 -or $console[0].Properties.Clsid -ne "{$script:BratanConsoleClass}" -or
        $terminal.Count -ne 1 -or $terminal[0].Properties.Clsid -ne "{$script:BratanTerminalClass}" -or
        $com.ComServer.ExeServer.Class.Id -contains $script:BratanConsoleClass -or
        $server.Count -ne 1 -or $server[0].Executable -ne 'bratan.exe' -or $server[0].Arguments -cne '--terminal-handoff') {
        throw 'The Bratan package does not declare the expected terminal extensions and COM server.'
    }
    return [version]$identity.Version
}

function Test-BratanTerminalPackage([string]$Package) {
    $os = Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion'
    $build = [int]$os.CurrentBuildNumber
    if ($build -lt 22000 -and !($build -eq 19045 -and $os.UBR -ge 3031)) {
        throw 'Windows default terminal selection requires Windows 11 or Windows 10 22H2 with KB5026435 or later.'
    }
    $hostPackage = Get-AppxPackage -Name Microsoft.WindowsTerminal |
        Where-Object { $_.PackageFamilyName -eq 'Microsoft.WindowsTerminal_8wekyb3d8bbwe' -and
            $_.Architecture -eq 'X64' -and [version]$_.Version -ge [version]'1.24' -and $_.Status -eq 'Ok' }
    if (!$hostPackage) { throw 'Install Windows Terminal (stable x64, 1.24 or later) before registering Bratan.' }
    $hostManifest = Get-AppxPackageManifest -Package $hostPackage.PackageFullName -ErrorAction Stop
    $servers = $hostManifest.Package.Applications.Application.Extensions.Extension.ComServer.ExeServer
    if (!($servers | Where-Object { $_.Executable -eq 'OpenConsole.exe' -and $_.Class.Id -contains $script:BratanConsoleClass })) {
        throw 'Windows Terminal does not register the expected OpenConsole class.'
    }
    if (!(Get-Command Add-AppxPackage).Parameters.ContainsKey('ExternalLocation')) {
        throw 'Run the installer in Windows PowerShell with the Appx module.'
    }
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $zip = [IO.Compression.ZipFile]::OpenRead($Package)
    try {
        if (!$zip.GetEntry('AppxSignature.p7x')) { throw 'The Bratan identity package must be signed.' }
        $reader = [IO.StreamReader]::new($zip.GetEntry('AppxManifest.xml').Open())
        try { [xml]$manifest = $reader.ReadToEnd() } finally { $reader.Dispose() }
        $version = Test-BratanTerminalManifest $manifest
    } finally { $zip.Dispose() }
    if ((Get-AuthenticodeSignature -LiteralPath $Package).Status -ne 'Valid') {
        throw 'Windows does not trust the Bratan identity package signature.'
    }
    return $version
}

function Test-BratanTerminalUpdate([string]$Package, [string]$Location, [string]$Owner) {
    $version = Test-BratanTerminalPackage $Package
    $existing = Get-BratanTerminalPackage
    if (($existing -or $Owner) -and $Owner -ne $Location) { throw 'A different install owns the Bratan identity package.' }
    if ($existing -and [version]$existing.Version -gt $version) { throw 'Cannot downgrade the Bratan identity package.' }
    return !$existing -or [version]$existing.Version -lt $version
}

function Register-BratanTerminal([string]$Package, [string]$Location, [string]$Key) {
    $owner = (Get-BratanRegistrationValues $Key).TerminalLocation
    if (!(Test-BratanTerminalUpdate $Package $Location $owner)) { return }
    # Never leave a deployed package pointing to files the uninstaller
    # considers unregistered. An upgrade already has an owner to preserve.
    if (!$owner) {
        New-ItemProperty -LiteralPath $Key -Name TerminalLocation -Value $Location -PropertyType String -ErrorAction Stop | Out-Null
    }
    try {
        # Windows Deployment checks the signature and trust chain. Keep the
        # family and COM class stable during upgrades, including when selected.
        Add-AppxPackage -Path $Package -ExternalLocation $Location -ErrorAction Stop
    } catch {
        if (!$owner) { Remove-ItemProperty -LiteralPath $Key -Name TerminalLocation -ErrorAction Stop }
        throw
    }
}

function Unregister-BratanTerminal([string]$Location, $Registration, [switch]$DryRun) {
    $owner = $Registration.TerminalLocation
    if ($owner -and $owner -ne $Registration.InstallLocation -and
        ($owner -eq $Location -or $Registration.InstallLocation -eq $Location)) {
        throw 'Bratan installation and terminal registration locations disagree. Repair the installation before uninstalling.'
    }
    if (!$owner -or $owner -ne $Location) { return }
    $package = Get-BratanTerminalPackage
    if (!$package) { return }
    $choice = Get-BratanRegistrationValues 'HKCU:\Console\%%Startup'
    if ($choice.DelegationConsole -eq "{$script:BratanConsoleClass}" -and
        $choice.DelegationTerminal -eq "{$script:BratanTerminalClass}") {
        throw 'Bratan is still the default terminal. Choose a different terminal in Windows Terminal > Settings > Startup, then retry uninstall.'
    }
    if ($DryRun) {
        "dry run: would unregister $($package.PackageFullName)"
        return
    }
    Remove-AppxPackage -Package $package.PackageFullName -ErrorAction Stop
}
