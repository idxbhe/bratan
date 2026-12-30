#requires -Version 5.1
# Exercise make-default-term.ps1 against an in-memory registry and a debug executable.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
[xml]$manifest = Get-Content -LiteralPath "$root\packaging\terminal\AppxManifest.xml" -Raw
$serverInfo = ($manifest.Package.Applications.Application.Extensions.Extension |
    Where-Object Category -eq 'windows.comServer').ComServer.ExeServer
$expectedClass = "Software\Classes\CLSID\{$($serverInfo.Class.Id)}"

# Only the class in the manifest and its LocalServer32 child may be accessed.
class TestComKey {
    [string]$ChildName
    [TestComKey]$Child
    [int]$SubKeyCount
    [int]$ValueCount
    [string]$Command
    [Microsoft.Win32.RegistryValueKind]$Kind
    [bool]$DenyRead
    [bool]$ReadOnly

    TestComKey([string]$name) { $this.ChildName = $name }
    [TestComKey]OpenSubKey([string]$name) {
        if ($this.DenyRead) { throw 'Registry read denied' }
        if ($name -cne $this.ChildName) { throw "Unexpected read of $name" }
        return $this.Child
    }
    [TestComKey]CreateSubKey([string]$name) {
        if ($this.ReadOnly -or $name -cne "$($this.ChildName)\LocalServer32") {
            throw "Unexpected creation of $name"
        }
        if ($this.Child) { return $this.Child.Child }
        $this.Child = [TestComKey]::new('LocalServer32')
        $this.Child.Child = [TestComKey]::new('')
        $this.Child.SubKeyCount = 1
        return $this.Child.Child
    }
    [void]DeleteSubKey([string]$name) {
        if ($this.ReadOnly) { throw 'Unexpected machine write' }
        if ($name -ceq "$($this.ChildName)\LocalServer32") {
            $this.Child.Child = $null
            $this.Child.SubKeyCount--
        } elseif ($name -ceq $this.ChildName -and !$this.Child.SubKeyCount -and !$this.Child.ValueCount) {
            $this.Child = $null
        } else { throw "Unexpected deletion of $name" }
    }
    [void]SetValue([string]$name, [string]$value, [Microsoft.Win32.RegistryValueKind]$type) {
        if ($name -or $this.ValueCount -or $this.ReadOnly) { throw 'Unexpected registry write' }
        $this.ValueCount = 1
        $this.Command = $value
        $this.Kind = $type
    }
    [object]GetValue([string]$name, [object]$fallback, [Microsoft.Win32.RegistryValueOptions]$options) {
        if ($name -or !$this.ValueCount) { return $fallback }
        return $this.Command
    }
    [Microsoft.Win32.RegistryValueKind]GetValueKind([string]$name) { return $this.Kind }
    [void]Dispose() {}
}

$cu = [TestComKey]::new($expectedClass)
$lm = [TestComKey]::new($expectedClass)
$lm.ReadOnly = $true
$packagePresent = $false
$choice = @{}
function Get-AppxPackage([string]$Name) {
    if ($Name -ne 'Bratan.Terminal') { throw 'Unexpected package lookup' }
    if ($packagePresent) { [pscustomobject]@{ Publisher = 'CN=Bratan' } }
}
function Get-ItemProperty([string]$LiteralPath) {
    if ($LiteralPath -ne 'HKCU:\Console\%%Startup') { throw 'Unexpected selection lookup' }
    return $choice
}
function Get-Item([string]$LiteralPath) {
    if ($LiteralPath -eq 'HKCU:\') { return $cu }
    if ($LiteralPath -eq 'HKLM:\') { return $lm }
    if ($LiteralPath -ne $exe) { throw "Unexpected path $LiteralPath" }
    Microsoft.PowerShell.Management\Get-Item -LiteralPath $LiteralPath
}
function Assert-Rejected([scriptblock]$Action, [string]$Expected) {
    try { & $Action } catch {
        if ($_.Exception.Message -notlike $Expected) { throw }
        return
    }
    throw "Expected failure matching '$Expected'"
}

$dir = "$root\.temp\Bratan COM [$([guid]::NewGuid())]"
$scriptFile = "$dir\make-default-term.ps1"
# Windows PowerShell treats brackets as wildcard syntax when resolving & paths.
$scriptPath = [Management.Automation.WildcardPattern]::Escape($scriptFile)
$exe = "$dir\bratan.exe"
$expected = '"{0}" {1}' -f $exe, $serverInfo.Arguments
$null = [IO.Directory]::CreateDirectory($dir)
try {
    # Invoke from outside the install directory to catch lookups relative to $PWD.
    [IO.File]::Copy("$PSScriptRoot\make-default-term.ps1", $scriptFile)
    $status = @(& $scriptPath -Status)
    if ($status[0] -notlike 'Not registered*' -or $status[1] -notlike 'Bratan.Terminal is missing*') {
        throw 'Expected an unregistered COM server and missing terminal package'
    }
    Assert-Rejected { & $scriptPath } 'Place make-default-term.ps1*'
    [IO.File]::WriteAllText($exe, 'invalid')
    Assert-Rejected { & $scriptPath } 'Expected a Bratan executable*'
    [IO.File]::Copy("$root\target\debug\bratan.exe", $exe, $true)
    $lm.Child = [TestComKey]::new('')
    Assert-Rejected { & $scriptPath } '*already registered for all users*'
    $lm.Child = $null
    $cu.DenyRead = $true
    Assert-Rejected { & $scriptPath } 'Registry read denied'
    $cu.DenyRead = $false
    & $scriptPath -WhatIf
    if ($cu.Child) { throw 'Preview created a key' }

    & $scriptPath
    $server = $cu.Child.Child
    $status = @(& $scriptPath -Status)
    if ($server.Command -cne $expected -or $server.Kind -ne 'String' -or
        $status[0] -cne "HKCU\$expectedClass\LocalServer32 (Default) = $expected" -or
        $status[1] -notlike 'Bratan.Terminal is missing*') {
        throw 'Registration does not match the Bratan manifest'
    }
    $packagePresent = $true
    $choice.DelegationTerminal = "{$($serverInfo.Class.Id)}"
    if (@(& $scriptPath -Status)[1] -notlike 'To select Bratan*') { throw 'A partial selection is not enough' }
    $choice.DelegationConsole = '{2EACA947-7F5F-4CFA-BA87-8F7FBEEFBE69}'
    if (@(& $scriptPath -Status)[1] -ne 'Bratan is the Windows default terminal.') { throw 'Expected Bratan selection' }
    & $scriptPath
    & $scriptPath -Unregister -WhatIf
    if ($cu.Child.Child -ne $server -or $server.Command -cne $expected -or
        $server.ValueCount -ne 1 -or $server.Kind -ne 'String') {
        throw 'Repeated registration or removal preview changed the registration'
    }
    $server.Command = '"{0}\target\debug\bratan.exe" --terminal-handoff' -f $root
    Assert-Rejected { & $scriptPath } 'A different COM command*'
    Assert-Rejected { & $scriptPath -Unregister } 'A different COM command*'
    $server.Command = "$expected --other"
    Assert-Rejected { & $scriptPath -Unregister } 'A different COM command*'
    $server.Command = $expected
    $server.Kind = 'ExpandString'
    Assert-Rejected { & $scriptPath -Unregister } 'Expected only*'
    $server.Kind = 'String'
    foreach ($key in @($server, $cu.Child)) {
        foreach ($field in 'ValueCount', 'SubKeyCount') {
            $key.$field++
            Assert-Rejected { & $scriptPath } '*HKCU*'
            Assert-Rejected { & $scriptPath -Unregister } '*HKCU*'
            $key.$field--
        }
    }
    if ($cu.Child.Child -ne $server -or $server.Command -cne $expected) { throw 'Registration changed' }

    # Retry when the server key was created but the command was never written.
    $server.ValueCount = 0
    $server.Command = ''
    & $scriptPath
    if ($server.Command -cne $expected) { throw 'Failed to populate an empty LocalServer32' }

    [IO.File]::Delete($exe)
    & $scriptPath -Unregister
    & $scriptPath -Unregister
    if ($cu.Child) { throw 'Class was not removed' }
    'Bratan COM registration simulation passed.'
} finally {
    [IO.File]::Delete($exe)
    [IO.File]::Delete($scriptFile)
    [IO.Directory]::Delete($dir)
}
