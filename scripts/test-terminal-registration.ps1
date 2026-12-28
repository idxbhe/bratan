# Test the lifecycle without touching AppX, the registry or the user's default.
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\..\packaging\terminal.ps1"
$script:actions = @()
$script:owner = $null
$script:package = $null
$script:choice = '{E12CFF52-A866-4C77-9A90-F570A7AA2C6B}'
$here = $PSScriptRoot
function Test-BratanTerminalPackage { [version]'1.2.3.0' }
function Get-BratanTerminalPackage { $script:package }
function Get-ItemProperty($LiteralPath) {
    if ($LiteralPath -eq 'HKCU:\Console\%%Startup') { return @{DelegationTerminal=$script:choice} }
    if ($LiteralPath -ne 'mock') { throw "Unexpected key $LiteralPath" }
    @{TerminalLocation=$script:owner}
}
function New-ItemProperty($LiteralPath, $Name, $Value) {
    if ($LiteralPath -ne 'mock' -or $Name -ne 'TerminalLocation') { throw 'Unexpected registry write' }
    $script:owner = $Value
}
function Add-AppxPackage($Path, $ExternalLocation) {
    if ($ExternalLocation -ne $here -or $Path -ne 'signed.msix') { throw 'Unexpected package' }
    $script:actions += 'add'
    $script:package = @{Version='1.2.3.0'; PackageFullName='Bratan.Terminal_Test'}
}
function Remove-AppxPackage($Package) {
    if ($Package -ne 'Bratan.Terminal_Test') { throw 'Unexpected package removal' }
    $script:actions += 'remove'
}
Register-BratanTerminal 'signed.msix' $here mock
Register-BratanTerminal 'signed.msix' $here mock
if ($script:actions.Count -ne 1 -or $script:owner -ne $here) { throw 'Reinstall was not idempotent' }
$script:package.Version = '1.0.0.0'
Register-BratanTerminal 'signed.msix' $here mock
Unregister-BratanTerminal 'another install' mock
$script:choice = '{C57C5853-136D-4968-94A8-5A402F38D150}'
try {
    Unregister-BratanTerminal $here mock
    throw 'Removed the selected terminal'
} catch {
    if ($_.Exception.Message -notlike 'Bratan is still the default*') { throw }
}
$script:choice = '{E12CFF52-A866-4C77-9A90-F570A7AA2C6B}'
Unregister-BratanTerminal $here mock
if (($script:actions -join ',') -ne 'add,add,remove') { throw 'Lifecycle mismatch' }
'Install, reinstall, upgrade, ownership, selected and unselected uninstall passed.'
