#requires -Version 5.1
# Register only Bratan's per-user COM server. The Windows terminal picker
# uses package extensions and is independent of this registration.
# Place this script next to bratan.exe and run .\make-default-term.ps1.
# Optional switches: -WhatIf, -Status, -Unregister.
[CmdletBinding(SupportsShouldProcess, DefaultParameterSetName = 'Change')]
param(
    [Parameter(ParameterSetName = 'Status')][switch]$Status,
    [Parameter(ParameterSetName = 'Change')][switch]$Unregister
)
$ErrorActionPreference = 'Stop'
$terminalClass = '{C57C5853-136D-4968-94A8-5A402F38D150}'
$classPath = "Software\Classes\CLSID\$terminalClass"
$serverPath = "$classPath\LocalServer32"
$user = Get-Item -LiteralPath 'HKCU:\'

function Get-BratanCommand {
    $class = $user.OpenSubKey($classPath)
    if (!$class) { return }
    $server = $null
    try {
        $server = $class.OpenSubKey('LocalServer32')
        if ($class.ValueCount -or $class.SubKeyCount -gt [int]($null -ne $server)) {
            throw "Unexpected data under HKCU\$classPath. Refusing to modify this class."
        }
        # A previous run may have stopped between CreateSubKey and SetValue.
        if (!$server -or (!$server.ValueCount -and !$server.SubKeyCount)) { return }
        $value = $server.GetValue('', $null, 'DoNotExpandEnvironmentNames')
        if ($server.SubKeyCount -or $server.ValueCount -ne 1 -or $null -eq $value -or
            $server.GetValueKind('') -ne 'String') {
            throw "Expected only the default REG_SZ value under HKCU\$serverPath."
        }
        return $value
    } finally {
        if ($server) { $server.Dispose() }
        $class.Dispose()
    }
}

function Show-BratanTerminalStatus {
    # COM activation, visibility in the picker and the user's choice are separate.
    try {
        $package = Get-AppxPackage -Name Bratan.Terminal -ErrorAction Stop |
            Where-Object { $_.Publisher -eq 'CN=Bratan' }
    } catch {
        Write-Warning 'Cannot check Bratan.Terminal. Run this script with -Status in Windows PowerShell 5.1.'
        return
    }
    if (!$package) {
        'Bratan.Terminal is missing. COM registration alone does not add Bratan to the Windows terminal picker.'
        'Place a trusted, signed Bratan.Terminal.msix beside Bratan Setup, then rerun Setup and select terminal registration.'
        return
    }
    try { $choice = Get-ItemProperty -LiteralPath 'HKCU:\Console\%%Startup' -ErrorAction Stop }
    catch [System.Management.Automation.ItemNotFoundException] { $choice = $null }
    if ($choice.DelegationTerminal -eq $terminalClass -and
        $choice.DelegationConsole -eq '{2EACA947-7F5F-4CFA-BA87-8F7FBEEFBE69}') {
        'Bratan is the Windows default terminal.'
    } else {
        'To select Bratan, open Windows Terminal > Settings > Startup > Default terminal application, choose Bratan and save.'
    }
}

$current = Get-BratanCommand
if ($PSCmdlet.ParameterSetName -eq 'Status') {
    if ($null -eq $current) { "Not registered under HKCU\$serverPath." }
    else { "HKCU\$serverPath (Default) = $current" }
    Show-BratanTerminalStatus
    return
}

# Unregistration also works after the adjacent executable has been removed.
$path = Join-Path $PSScriptRoot 'bratan.exe'
$command = '"{0}" --terminal-handoff' -f $path
if ($null -ne $current -and !$command.Equals($current)) {
    throw 'A different COM command is registered. Check -Status and run this script with -Unregister from the original installation folder.'
}

if ($Unregister) {
    if ($null -eq $current) { 'Bratan COM server is already unregistered.'; return }
    if (!$PSCmdlet.ShouldProcess("HKCU\$serverPath", "Unregister $command")) { return }
    # Check again after any confirmation prompt. DeleteSubKey never recurses.
    if (!$command.Equals((Get-BratanCommand))) { throw 'COM registration changed during confirmation.' }
    $user.DeleteSubKey($serverPath)
    $class = $user.OpenSubKey($classPath)
    if ($class) {
        try { $empty = !$class.ValueCount -and !$class.SubKeyCount }
        finally { $class.Dispose() }
        if ($empty) { $user.DeleteSubKey($classPath) }
    }
    "Unregistered $command"
    return
}

if (![IO.File]::Exists($path)) {
    throw 'Place make-default-term.ps1 in the same folder as bratan.exe.'
}
$file = Get-Item -LiteralPath $path
if ($file -isnot [IO.FileInfo] -or $file.VersionInfo.ProductName -cne 'Bratan') {
    throw 'Expected a Bratan executable with product name Bratan.'
}
if ($null -ne $current) {
    "COM server already registered $command"
    Show-BratanTerminalStatus
    return
}
$machine = (Get-Item -LiteralPath 'HKLM:\').OpenSubKey($classPath)
if ($machine) {
    $machine.Dispose()
    throw 'The Bratan COM class is already registered for all users.'
}
if (!$PSCmdlet.ShouldProcess("HKCU\$serverPath", "Register $command")) { return }
if ($null -ne (Get-BratanCommand)) { throw 'COM registration changed during confirmation.' }
$server = $user.CreateSubKey($serverPath)
try {
    if ($server.ValueCount -or $server.SubKeyCount) { throw 'LocalServer32 is no longer empty.' }
    $server.SetValue('', $command, 'String')
} finally { $server.Dispose() }
"Registered COM server $command"
Show-BratanTerminalStatus
