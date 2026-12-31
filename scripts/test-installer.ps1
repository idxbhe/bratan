# Run in a fresh Windows PowerShell process after build-installer.ps1 -Profile debug.
# Uses the current user's Apps entry and temporarily appends a project-local PATH entry.
param([string]$PreviousSetup)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$version = (Select-String -LiteralPath "$root\Cargo.toml" -Pattern '^version = "(\d+\.\d+\.\d+)"$').Matches[0].Groups[1].Value
$out = "$root\dist\debug"
$setup = "$out\Bratan-Setup-$version-x64.exe"
$zip = "$out\bratan-$version-x64.zip"
$key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Bratan_is1'
$state = 'HKCU:\Software\Bratan\Installer'
if ((Test-Path -LiteralPath $state) -or (Test-Path -LiteralPath $key) -or (Test-Path -LiteralPath ($key -replace '_is1$'))) {
    throw 'Use an account without an existing Bratan installation.'
}
if (Test-Path -LiteralPath "$out\Bratan.Terminal.msix") { throw 'Run this test without a signed sidecar.' }
$id = [guid]::NewGuid()
$base = "$root\.temp\setup-$id"
$dir = "$base\Installed Bratan"
$portable = "$base\Portable"
$env:TMP = $env:TEMP = $env:TMPDIR = "$root\.temp"
$env:APPDATA = $env:LOCALAPPDATA = $env:USERPROFILE = "$base\Profile"
$env:BRATAN_PIPE_NAME = "\\.\pipe\bratan-setup-$id"
$env:BRATAN_LAYOUT_PATH = "$env:LOCALAPPDATA\bratan\layout.json"
$config = "$env:APPDATA\bratan\config"
$link = "$env:APPDATA\Microsoft\Windows\Start Menu\Programs\Bratan.lnk"
$env:BRATAN_TEST_DESKTOP = "$base\Redirected Desktop"
$desktop = "$env:BRATAN_TEST_DESKTOP\Bratan.lnk"
New-Item -ItemType Directory -Force -Path $env:BRATAN_TEST_DESKTOP, (Split-Path $link), (Split-Path $config) | Out-Null
[IO.File]::WriteAllText($config, "command = cmd.exe /d`nwindows-terminal-profiles = false`nkeybind = global:super+backquote=unbind`n")
$settings = (Get-FileHash -LiteralPath $config).Hash
function Read-PathValue {
    [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment').GetValue('Path', $null, 'DoNotExpandEnvironmentNames')
}
function Read-Selection {
    $choice = Get-ItemProperty -LiteralPath 'HKCU:\Console\%%Startup' -ErrorAction SilentlyContinue
    "$($choice.DelegationConsole)|$($choice.DelegationTerminal)"
}
$original = Read-PathValue
$selection = Read-Selection

function Invoke-Setup([string]$Exe, [string]$Label, [string]$Options, [switch]$Reject) {
    $log = "$base\$Label.log"
    $arguments = "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /LOG=`"$log`" $Options"
    $run = Start-Process -FilePath $Exe -ArgumentList $arguments -WindowStyle Hidden -Wait -PassThru
    if (($run.ExitCode -ne 0) -ne $Reject.IsPresent) { throw "$Label returned $($run.ExitCode). See $log" }
    "$Label returned $($run.ExitCode)"
}
function Test-Launch([string]$Folder, [string]$Target, [string]$ExpectedVersion = $version, [string]$ShortName = 'br') {
    foreach ($cli in 'bratan-cli', $ShortName) {
        if ((& "$Folder\$cli.exe" --version) -ne "Bratan CLI $ExpectedVersion") { throw "$cli version mismatch" }
    }
    $window = Start-Process -FilePath $Target -WindowStyle Hidden -PassThru
    try {
        for ($i = 0; $i -lt 60; $i++) {
            Start-Sleep -Milliseconds 250
            $panes = & {
                $ErrorActionPreference = 'Continue'
                & "$Folder\bratan-cli.exe" ctl list 2>$null
            }
            if ($panes -match 'attached\s+running') { break }
        }
        if (!($panes -match 'attached\s+running')) { throw "No attached pane in $Folder" }
        & "$Folder\$ShortName.exe" ctl server-stop
        if ($LASTEXITCODE) { throw 'Could not stop the fixture server' }
        for ($i = 0; $i -lt 60 -and !(Test-Path -LiteralPath $env:BRATAN_LAYOUT_PATH); $i++) {
            Start-Sleep -Milliseconds 200
        }
    } finally {
        if ($window -and !$window.HasExited) {
            $null = $window.CloseMainWindow()
            if (!$window.WaitForExit(5000)) { $window.Kill() }
        }
    }
    if (!(Get-Content -LiteralPath $env:BRATAN_LAYOUT_PATH -Raw | ConvertFrom-Json)) { throw 'Missing saved session' }
    "Opened $Target and saved a session"
}
function Test-Preserved {
    if ((Get-FileHash -LiteralPath $config).Hash -ne $settings -or
        (Get-FileHash -LiteralPath $env:BRATAN_LAYOUT_PATH).Hash -ne $session) { throw 'Profile changed' }
    if ((Read-Selection) -ne $selection) { throw 'Terminal choice changed' }
}
function Test-TerminalScript([string]$Folder) {
    $source = Get-FileHash -LiteralPath "$PSScriptRoot\make-default-term.ps1"
    $copy = Get-FileHash -LiteralPath "$Folder\make-default-term.ps1"
    if ($copy.Hash -ne $source.Hash -or !(Test-Path -LiteralPath "$Folder\bratan.exe" -PathType Leaf)) {
        throw "Expected make-default-term.ps1 alongside bratan.exe in $Folder"
    }
}
function Test-Shortcut([string]$Path) {
    $shortcut = (New-Object -ComObject WScript.Shell).CreateShortcut($Path)
    $folder = (New-Object -ComObject Shell.Application).Namespace((Split-Path $Path))
    $item = $folder.ParseName('Bratan.lnk')
    if ($shortcut.TargetPath -ne "$dir\bratan.exe" -or $shortcut.WorkingDirectory -ne $env:USERPROFILE -or
        $item.ExtendedProperty('System.AppUserModel.ID') -cne 'Bratan.Terminal') {
        throw "Incorrect shortcut at $Path"
    }
}
function Test-Removed {
    if ((Test-Path -LiteralPath $desktop) -or (Test-Path -LiteralPath "$dir\bratan.no-start-menu")) {
        throw 'Shortcut or opt-out marker left behind'
    }
    if ((Test-Path -LiteralPath $state) -or (Test-Path -LiteralPath $key) -or (Test-Path -LiteralPath $link) -or
        (Test-Path -LiteralPath "$dir\make-default-term.ps1") -or
        (Test-Path -LiteralPath "$dir\bratan.exe") -or (Read-PathValue) -cne $original) { throw 'Incomplete uninstall' }
    Test-Preserved
}

"Fixture $base"
Add-Type -AssemblyName System.IO.Compression.FileSystem
[IO.Compression.ZipFile]::ExtractToDirectory($zip, $portable)
Test-TerminalScript $portable
$destination = "/DIR=`"$dir`""
try {
    if ($PreviousSetup) {
        Invoke-Setup $PreviousSetup 'install' "$destination /TASKS=path"
    } else {
        Invoke-Setup $setup 'install' "$destination /TASKS=path,startmenuicon,desktopicon"
        Test-Shortcut $desktop
    }
    if (((Read-PathValue) -split ';') -notcontains $dir) { throw 'Missing PATH entry' }
    if ((New-Object -ComObject WScript.Shell).CreateShortcut($link).TargetPath -ne "$dir\bratan.exe") {
        throw 'Incorrect shortcut'
    }
    $shortName = if ($PreviousSetup -and !(Test-Path -LiteralPath "$dir\br.exe")) { 'wr' } else { 'br' }
    Test-Launch $dir $link (Get-Item -LiteralPath "$dir\bratan.exe").VersionInfo.ProductVersion $shortName
    $session = (Get-FileHash -LiteralPath $env:BRATAN_LAYOUT_PATH).Hash
    Invoke-Setup $setup 'conflict' "/DIR=`"$base\Elsewhere`"" -Reject
    Set-Content -LiteralPath "$dir\THIRD-PARTY-NOTICES.txt" -Value 'outdated'
    Set-Content -LiteralPath "$dir\user-file.txt" -Value 'keep'
    # Exercise the real upgrade and removal guard without deploying a package.
    New-ItemProperty -LiteralPath $state -Name TerminalLocation -Value $dir | Out-Null
    try {
        Invoke-Setup $setup 'upgrade' '/TASKS=path,startmenuicon,desktopicon'
        Test-Shortcut $link
        Test-Shortcut $desktop
        Test-TerminalScript $dir
        if (Test-Path -LiteralPath "$dir\wr.exe") { throw 'Upgrade left the old CLI alias installed' }
        if ((Get-ItemProperty -LiteralPath $state).TerminalLocation -ne $dir) { throw 'Upgrade lost terminal owner' }
        Set-ItemProperty -LiteralPath $state -Name TerminalLocation -Value "$base\Elsewhere"
        Invoke-Setup "$dir\unins000.exe" 'protected' -Reject
        if (!(Test-Path -LiteralPath "$dir\bratan.exe")) { throw 'Protected uninstall removed the app' }
    } finally {
        Remove-ItemProperty -LiteralPath $state -Name TerminalLocation
    }
    Test-Preserved
    if ((Get-ItemProperty -LiteralPath $key).DisplayVersion -ne $version) { throw 'Version mismatch' }
    if (@(((Read-PathValue) -split ';') | Where-Object { $_ -eq $dir }).Count -ne 1) { throw 'Duplicate or missing PATH' }
    $files = Get-ChildItem -LiteralPath $portable -Recurse -File
    foreach ($file in $files) {
        $installed = $dir + $file.FullName.Substring($portable.Length)
        if ((Get-FileHash -LiteralPath $file.FullName).Hash -ne (Get-FileHash -LiteralPath $installed).Hash) {
            throw "Mismatch in $installed"
        }
    }
    "$($files.Count) ZIP files match the upgraded installation"
    Invoke-Setup "$dir\unins000.exe" 'uninstall'
    Test-Removed
    if (!(Test-Path -LiteralPath "$dir\user-file.txt")) { throw 'Uninstalled unrelated files' }
    Invoke-Setup $setup 'reinstall' "$destination /TASKS=`"`""
    Test-TerminalScript $dir
    Test-Preserved
    if ((Read-PathValue) -cne $original) { throw 'PATH opt-out ignored' }
    Invoke-Setup $setup 'remember-opt-out'
    Test-Launch $dir "$dir\bratan.exe"
    $session = (Get-FileHash -LiteralPath $env:BRATAN_LAYOUT_PATH).Hash
    if ((Test-Path -LiteralPath $desktop) -or (Test-Path -LiteralPath $link)) { throw 'Shortcut opt-out ignored' }
    Invoke-Setup $setup 'desktop-only' '/TASKS=desktopicon'
    Test-Shortcut $desktop
    if (Test-Path -LiteralPath $link) { throw 'Unexpected Start Menu shortcut' }
    Invoke-Setup $setup 'start-only' '/TASKS=startmenuicon'
    Test-Shortcut $link
    if ((Test-Path -LiteralPath $desktop) -or (Test-Path -LiteralPath "$dir\bratan.no-start-menu")) {
        throw 'Shortcut selection did not change on upgrade'
    }
    Invoke-Setup "$dir\unins000.exe" 'remove-again'
    Test-Removed
    if (Test-Path -LiteralPath "$portable\wr.exe") { throw 'Portable ZIP contains the old CLI alias' }
    Test-Launch $portable "$portable\bratan.exe"
    if ((Read-Selection) -ne $selection) { throw 'Portable launch changed terminal choice' }
    if (!(Test-Path -LiteralPath $link)) { throw 'Portable launch did not create Start Menu shortcut' }
    'Installer and portable checks passed'
} finally {
    if ((Test-Path -LiteralPath "$dir\unins000.exe") -and
        (Get-ItemProperty -LiteralPath $key).InstallLocation.TrimEnd('\') -eq $dir) {
        Invoke-Setup "$dir\unins000.exe" 'cleanup'
    }
}
