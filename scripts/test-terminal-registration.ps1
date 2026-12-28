# Simulate registration without changing AppX, the registry or the default.
# Optionally read the installed Windows Terminal manifest and an unsigned build.
param([string]$UnsignedPackage)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\..\packaging\terminal.ps1"

function Assert-Rejected([scriptblock]$Action, [string]$Expected) {
    try { & $Action } catch {
        if ($_.Exception.Message -notlike $Expected) { throw }
        return
    }
    throw "Expected failure matching '$Expected'"
}

$source = Get-Content -LiteralPath "$PSScriptRoot\..\packaging\terminal\AppxManifest.xml" -Raw
$null = Test-BratanTerminalManifest ([xml]$source)
foreach ($change in @(
    $source.Replace('com.microsoft.windows.console.host', 'wrong.console'),
    $source.Replace('com.microsoft.windows.terminal.host', 'wrong.terminal'),
    $source.Replace('2EACA947', '2EACA948'),
    $source.Replace('C57C5853', 'C57C5854'),
    $source.Replace('--terminal-handoff', '--server')
)) {
    Assert-Rejected { Test-BratanTerminalManifest ([xml]$change) } 'The Bratan package does not declare*'
}
Assert-Rejected { Test-BratanTerminalManifest ([xml]$source.Replace('CN=Bratan', 'CN=Other')) } 'Unexpected Bratan identity*'
if ($UnsignedPackage) {
    $file = (Resolve-Path -LiteralPath $UnsignedPackage).Path
    Assert-Rejected { Test-BratanTerminalPackage $file } 'The Bratan identity package must be signed.'
    $zip = [IO.Compression.ZipFile]::OpenRead($file)
    try {
        $reader = [IO.StreamReader]::new($zip.GetEntry('AppxManifest.xml').Open())
        try { $version = Test-BratanTerminalManifest ([xml]$reader.ReadToEnd()) } finally { $reader.Dispose() }
    } finally { $zip.Dispose() }
    "Verified installed OpenConsole class, unsigned package rejection and manifest $version."
}

$script:actions = @()
$script:owner = $null
$script:package = $null
$script:choice = @{
    DelegationConsole = '{2EACA947-7F5F-4CFA-BA87-8F7FBEEFBE69}'
    DelegationTerminal = '{E12CFF52-A866-4C77-9A90-F570A7AA2C6B}'
}
$script:version = [version]'1.2.3.0'
$script:failDeployment = $false
$script:failOwnerWrite = $false
$script:failRemoval = $false
$script:unreadable = $null
$here = $PSScriptRoot
$script:installLocation = $here
function Test-BratanTerminalPackage { $script:version }
function Get-BratanTerminalPackage { $script:package }
function Get-ItemProperty {
    [CmdletBinding()]
    param([string]$LiteralPath)
    if ($LiteralPath -eq $script:unreadable) {
        Write-Error 'Cannot read terminal registration'
        return
    }
    if ($LiteralPath -eq 'HKCU:\Console\%%Startup') {
        if (!$script:choice) { throw [System.Management.Automation.ItemNotFoundException]::new() }
        return $script:choice.Clone()
    }
    if ($LiteralPath -ne 'mock') { throw "Unexpected key $LiteralPath" }
    @{TerminalLocation=$script:owner; InstallLocation=$script:installLocation}
}
function New-ItemProperty($LiteralPath, $Name, $Value) {
    if ($LiteralPath -ne 'mock' -or $Name -ne 'TerminalLocation') { throw 'Unexpected registry write' }
    if ($script:failOwnerWrite) { throw 'Cannot record terminal owner' }
    $script:owner = $Value
}
function Remove-ItemProperty($LiteralPath, $Name) {
    if ($LiteralPath -ne 'mock' -or $Name -ne 'TerminalLocation') { throw 'Unexpected registry removal' }
    $script:owner = $null
}
function Add-AppxPackage($Path, $ExternalLocation) {
    if ($ExternalLocation -ne $here -or $Path -ne 'signed.msix') { throw 'Unexpected package' }
    if ($script:failDeployment) { throw 'Deployment failed' }
    $script:actions += 'add'
    $script:package = @{Version=$script:version; PackageFullName='Bratan.Terminal_Test'}
}
function Remove-AppxPackage($Package) {
    if ($Package -ne 'Bratan.Terminal_Test') { throw 'Unexpected package removal' }
    if ($script:failRemoval) { throw 'Removal failed' }
    $script:actions += 'remove'
    $script:package = $null
}
function Unregister-Fixture([string]$Location, [switch]$DryRun) {
    Unregister-BratanTerminal $Location (Get-BratanRegistrationValues mock) -DryRun:$DryRun
}
$script:failOwnerWrite = $true
Assert-Rejected { Register-BratanTerminal 'signed.msix' $here mock } 'Cannot record terminal owner'
if ($script:package -or $script:actions.Count) { throw 'Deployed the package without recording its owner' }
$script:failOwnerWrite = $false
$script:owner = 'another install'
Assert-Rejected { Register-BratanTerminal 'signed.msix' $here mock } 'A different install owns*'
$script:owner = $null
$script:failDeployment = $true
Assert-Rejected { Register-BratanTerminal 'signed.msix' $here mock } 'Deployment failed'
if ($script:owner) { throw 'Failed deployment recorded an owner' }
$script:failDeployment = $false
Register-BratanTerminal 'signed.msix' $here mock
Register-BratanTerminal 'signed.msix' $here mock
if ($script:actions.Count -ne 1 -or $script:owner -ne $here) { throw 'Reinstall was not idempotent' }
Assert-Rejected { Register-BratanTerminal 'signed.msix' 'another install' mock } 'A different install owns*'
$script:version = [version]'1.0.0.0'
Assert-Rejected { Register-BratanTerminal 'signed.msix' $here mock } 'Cannot downgrade*'
$script:version = [version]'1.3.0.0'
$script:choice.DelegationTerminal = '{C57C5853-136D-4968-94A8-5A402F38D150}'
$script:failDeployment = $true
Assert-Rejected { Register-BratanTerminal 'signed.msix' $here mock } 'Deployment failed'
if ($script:owner -ne $here -or $script:package.Version -ne [version]'1.2.3.0') {
    throw 'Failed upgrade lost the previous registration'
}
Assert-Rejected { Unregister-Fixture $here } 'Bratan is still the default*'
$script:failDeployment = $false
Register-BratanTerminal 'signed.msix' $here mock
Assert-Rejected { Unregister-Fixture $here } 'Bratan is still the default*'
Assert-Rejected { Unregister-Fixture $here -DryRun } 'Bratan is still the default*'
foreach ($script:unreadable in 'mock', 'HKCU:\Console\%%Startup') {
    if ($script:unreadable -eq 'mock') {
        Assert-Rejected { Register-BratanTerminal 'signed.msix' $here mock } 'Cannot read terminal registration'
    }
    Assert-Rejected { Unregister-Fixture $here } 'Cannot read terminal registration'
    if (!$script:package) { throw 'Removed the package without confirming the owner and selection' }
}
$script:unreadable = $null
$script:choice.DelegationTerminal = '{E12CFF52-A866-4C77-9A90-F570A7AA2C6B}'
$script:version = [version]'1.4.0.0'
Register-BratanTerminal 'signed.msix' $here mock
$script:installLocation = 'another install'
Assert-Rejected { Unregister-Fixture $here } 'Bratan installation and terminal registration locations disagree*'
Assert-Rejected { Unregister-Fixture 'another install' } 'Bratan installation and terminal registration locations disagree*'
$script:installLocation = $here
$preview = Unregister-Fixture $here -DryRun
if ($preview -notlike '*Bratan.Terminal_Test' -or !$script:package) { throw 'Invalid uninstall preview' }
Unregister-Fixture 'another install'
if (!$script:package) { throw 'Another install removed the package' }
$script:failRemoval = $true
Assert-Rejected { Unregister-Fixture $here } 'Removal failed'
if ($script:owner -ne $here -or $script:package.Version -ne [version]'1.4.0.0') {
    throw 'Failed removal lost the upgraded registration'
}
$script:failRemoval = $false
Unregister-Fixture $here
Unregister-Fixture $here
if (($script:actions -join ',') -ne 'add,add,add,remove') { throw 'Lifecycle mismatch' }
if ($script:choice.DelegationTerminal -ne '{E12CFF52-A866-4C77-9A90-F570A7AA2C6B}') { throw 'Terminal selection changed' }
$script:choice = $null
Register-BratanTerminal 'signed.msix' $here mock
Unregister-Fixture $here
if ($script:package) { throw 'Missing selection key blocked uninstall' }
'Manifest, ownership, install, reinstall, upgrade, downgrade, rollback, selection, read failures and uninstall preview/removal passed.'
