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
$classPath = 'Software\Classes\CLSID\{C57C5853-136D-4968-94A8-5A402F38D150}'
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

$current = Get-BratanCommand
if ($PSCmdlet.ParameterSetName -eq 'Status') {
    if ($null -eq $current) { "Not registered under HKCU\$serverPath." }
    else { "HKCU\$serverPath (Default) = $current" }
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
if ($null -ne $current) { "Already registered $command"; return }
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
"Registered $command"
