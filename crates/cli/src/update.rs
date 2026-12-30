//! `bratan-cli update`: install the latest GitHub release over this install, as a graceful restart. The server
//! stops (saving every tab and its history), the windows close, the published installer
//! (packaging/install.ps1) runs, and the windows come back with their tabs restored around new shells.
use std::os::windows::process::CommandExt;
use std::process::Command;

const CREATE_NEW_CONSOLE: u32 = 0x10;
const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;

const SCRIPT: &str = r#"
$ErrorActionPreference = 'Stop'
$prefix = $env:BRATAN_PREFIX
$cli = Join-Path $prefix 'bratan-cli.exe'
$exe = Join-Path $prefix 'bratan.exe'
$tag = (Invoke-RestMethod 'https://api.github.com/repos/idxbhe/xraith/releases/latest').tag_name
if ($tag.TrimStart('v') -eq $env:BRATAN_VERSION) { "Bratan $env:BRATAN_VERSION is the latest release"; return }
"updating Bratan $env:BRATAN_VERSION -> $tag"

function Ours { Get-CimInstance Win32_Process -Filter "Name='bratan.exe'" | Where-Object { $_.ExecutablePath -and [IO.Path]::GetFullPath($_.ExecutablePath) -eq $exe } }
# The quick terminal isn't counted: the first window starts it again.
$windows = @(Ours | Where-Object { $_.CommandLine -notlike '*--server*' -and $_.CommandLine -notlike '*--quick-terminal*' }).Count
if (Ours | Where-Object CommandLine -Like '*--server*') {
    "stopping the server (tabs and history are saved)"
    & $cli ctl server-stop
    Ours | Where-Object CommandLine -Like '*--server*' | ForEach-Object { Wait-Process -Id $_.ProcessId -Timeout 20 -ErrorAction SilentlyContinue }
}
# The windows only show "[server stopped]" now; they hold nothing the server didn't save.
Ours | ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue; Wait-Process -Id $_.ProcessId -Timeout 10 -ErrorAction SilentlyContinue }

# Either CLI name may be in use. Windows allows renaming a running executable.
$moved = @()
try {
    foreach ($name in 'bratan-cli.exe', 'br.exe') {
        $path = Join-Path $prefix $name
        if (Test-Path -LiteralPath $path) {
            Remove-Item -LiteralPath "$path.old" -ErrorAction SilentlyContinue
            Rename-Item -LiteralPath $path -NewName "$name.old"
            $moved += $path
        }
    }
    & ([scriptblock]::Create((Invoke-RestMethod 'https://idxbhe.github.io/xraith/install.ps1'))) -Prefix $prefix
} finally {
    foreach ($path in $moved) {
        if (-not (Test-Path -LiteralPath $path)) {
            Rename-Item -LiteralPath "$path.old" -NewName ([IO.Path]::GetFileName($path))
        }
    }
    # Each new window attaches the most recently detached workspace.
    # shortcut: a fixed pause between launches, not a wait for each attach; upgrade if windows swap workspaces.
    for ($i = 0; $i -lt $windows; $i++) { Start-Process $exe; Start-Sleep 2 }
}
"#;

pub fn run() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let dir = exe.parent().ok_or("bratan-cli.exe has no folder")?;
    // Only an installed copy (cargo builds have no installer alongside) gets overwritten.
    if !dir.join("install.ps1").exists() {
        return Err(format!(
            "{} is not an installed Bratan; install with: irm https://idxbhe.github.io/xraith/install.ps1 | iex",
            dir.display()
        ));
    }
    let mut ps = Command::new("powershell.exe");
    // Run from PowerShell 7, we inherit its PSModulePath, and Windows PowerShell would load PowerShell 7
    // modules that fail in it. Without the variable it builds its own default.
    ps.env("BRATAN_VERSION", env!("CARGO_PKG_VERSION"))
        .env("BRATAN_PREFIX", dir)
        .env_remove("PSModulePath");
    // Inside a pane, stopping the server kills this console and everything in the pane's job: run
    // the update in its own window, outside that job, and leave it open to show how it went.
    if std::env::var_os("BRATAN_PANE_ID").is_some() {
        ps.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-NoExit", "-Command", SCRIPT])
            .creation_flags(CREATE_NEW_CONSOLE | CREATE_BREAKAWAY_FROM_JOB)
            .spawn()
            .map_err(|e| format!("could not start the updater outside this pane ({e}); run 'bratan-cli update' from a terminal outside Bratan"))?;
        println!("updating in a new window; Bratan restarts with your tabs when it is done");
        return Ok(());
    }
    match ps
        .args([
            "-NoProfile",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            SCRIPT,
        ])
        .status()
    {
        Ok(s) if s.success() => Ok(()),
        Ok(s) => Err(format!("update failed ({s})")),
        Err(e) => Err(format!("could not run powershell.exe: {e}")),
    }
}
