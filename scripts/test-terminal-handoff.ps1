#requires -Version 5.1
# Live desktop check. Choose Bratan in Windows Terminal before running this test.
param([Parameter(Mandatory)][string]$Location)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\..\packaging\terminal.ps1"

$exe = (Get-Item -LiteralPath (Join-Path $Location 'bratan.exe')).FullName
$package = Get-BratanTerminalPackage
if (!$package -or $package.Status -ne 'Ok') { throw 'Register the signed Bratan.Terminal package first.' }
$manifest = Get-AppxPackageManifest -Package $package.PackageFullName -ErrorAction Stop
$version = Test-BratanTerminalManifest $manifest
$choice = Get-BratanRegistrationValues 'HKCU:\Console\%%Startup'
if ($choice.DelegationConsole -ne "{$script:BratanConsoleClass}" -or
    $choice.DelegationTerminal -ne "{$script:BratanTerminalClass}") {
    throw 'Choose Bratan in Windows Terminal > Settings > Startup and save before running this test.'
}

# Launch only the console client. Its unique title must reach a new window
# through the actual Windows handoff, even if other Bratan windows are open.
$existing = @(Get-Process -Name bratan -ErrorAction SilentlyContinue | ForEach-Object Id)
$title = 'Bratan-check-' + [guid]::NewGuid().ToString('N')
$argsForCmd = "/d /q /c title $title & echo Bratan handoff test. The command exits in 8 seconds. & `"$env:SystemRoot\System32\timeout.exe`" /t 8 /nobreak >nul"
$client = Start-Process -FilePath "$env:SystemRoot\System32\cmd.exe" -ArgumentList $argsForCmd -WindowStyle Normal -PassThru
$deadline = [DateTime]::UtcNow.AddSeconds(15)
$receiver = $null
do {
    $receiver = Get-Process -Name bratan -ErrorAction SilentlyContinue | Where-Object {
        $_.Id -notin $existing -and $_.MainWindowHandle -and $_.MainWindowTitle.Contains($title)
    } | Select-Object -First 1
    if ($receiver) { break }
    Start-Sleep -Milliseconds 150
} while (!$client.HasExited -and [DateTime]::UtcNow -lt $deadline)

if (!$receiver) { throw "No new Bratan window displayed the title of cmd.exe PID $($client.Id)." }
$process = Get-CimInstance Win32_Process -Filter "ProcessId=$($receiver.Id)"
if ($process.ExecutablePath -ne $exe -or $process.CommandLine -notmatch '\s--terminal-handoff(\s|$)') {
    throw "Expected the terminal handoff server from $exe."
}
if (!$client.WaitForExit(15000) -or $client.ExitCode -ne 0) { throw 'The test console did not exit successfully.' }
"Bratan.Terminal $version handed cmd.exe PID $($client.Id) to $exe PID $($receiver.Id)."
