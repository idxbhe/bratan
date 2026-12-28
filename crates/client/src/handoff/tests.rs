use super::*;
use crate::link::ServerLink;
use bratan_proto::pane::{PaneCmd, PaneEvent, SpawnOpts};
use bratan_proto::wire::{ClientMsg, ServerMsg};
use bratan_proto::{KeyAction, KeyCode, KeyEvent, Mods, Win32Key};
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::time::Instant;
use windows::Win32::Foundation::{HANDLE_FLAG_INHERIT, LPARAM, SetHandleInformation, WPARAM};
use windows::Win32::System::Console::*;
use windows::Win32::System::Pipes::CreatePipe;
use windows::Win32::System::Threading::{
    CREATE_NO_WINDOW, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_RETURN;
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible, PostMessageW,
    WM_KEYDOWN, WM_KEYUP,
};
use windows::core::{PCWSTR, w};

// Never activate the user's installed Bratan or change COM registration.
const FIXTURE: GUID = GUID::from_u128(0x328fb762_3d80_4d30_868a_11bb5446fd1e);
const WINDOW_FIXTURE: GUID = GUID::from_u128(0x115fcac9_3895_41aa_9ce8_4f91560b91f6);

// Run inside the external cmd.exe. Report the shell PID before handoff,
// then observe the actual console dimensions and interrupt from inside it.
fn console_probe(pid_file: std::path::PathBuf, window: bool) {
    use std::sync::atomic::{AtomicBool, Ordering};
    static INTERRUPTED: AtomicBool = AtomicBool::new(false);
    unsafe extern "system" fn on_ctrl(event: u32) -> BOOL {
        INTERRUPTED.store(event == CTRL_C_EVENT, Ordering::Release);
        (event == CTRL_C_EVENT).into()
    }
    let mut pids = [0; 2];
    unsafe {
        assert_eq!(GetConsoleProcessList(&mut pids), 2);
        SetConsoleCtrlHandler(None, false).unwrap();
        SetConsoleCtrlHandler(Some(on_ctrl), true).unwrap();
    }
    let shell = pids.into_iter().find(|p| *p != std::process::id()).unwrap();
    let out = unsafe { GetStdHandle(STD_OUTPUT_HANDLE) }.unwrap();
    let size = || {
        let mut info = CONSOLE_SCREEN_BUFFER_INFO::default();
        unsafe { GetConsoleScreenBufferInfo(out, &mut info) }.unwrap();
        (info.dwSize.X, info.dwSize.Y)
    };
    let initial = size();
    std::fs::write(&pid_file, shell.to_string()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(15);
    let resized = |current| {
        if window {
            current != initial
        } else {
            current == (113, 37)
        }
    };
    while !resized(size()) {
        assert!(Instant::now() < deadline, "console was not resized");
        std::thread::sleep(Duration::from_millis(20));
    }
    if window {
        unsafe { SetConsoleTitleW(w!("bratan-awaiting-enter")) }.unwrap();
        let mut line = String::new();
        io::stdin().read_line(&mut line).unwrap();
        assert!(matches!(line.as_str(), "\n" | "\r\n"), "input: {line:?}");
        std::fs::write(pid_file.with_extension("entered"), b"ok").unwrap();
        return;
    }
    println!("bratan-resized");
    while !INTERRUPTED.load(Ordering::Acquire) {
        assert!(Instant::now() < deadline, "Ctrl+C was not delivered");
        std::thread::sleep(Duration::from_millis(20));
    }
    println!("bratan-interrupted");
}

#[test]
fn manifest_matches_com_contract() {
    let manifest = include_str!("../../../../packaging/terminal/AppxManifest.xml");
    assert!(manifest.contains(&format!("com:Class Id=\"{CLASS:?}\"")));
    assert!(manifest.contains(&format!("<Clsid>{{{CLASS:?}}}</Clsid>")));
    assert!(manifest.contains("Arguments=\"--terminal-handoff\""));
    assert_eq!(size_of::<StartupInfo>(), 56);
}

#[test]
#[ignore = "Requires Windows COM activation and bundled ConPTY"]
fn cross_process_handoff() {
    exercise_handoff("handoff::tests::cross_process_handoff", FIXTURE);
}

#[test]
#[ignore = "Opens a Bratan window and requires Windows COM, bundled ConPTY and a desktop"]
fn cross_process_window_handoff() {
    exercise_handoff(
        "handoff::tests::cross_process_window_handoff",
        WINDOW_FIXTURE,
    );
}

// Address only the test receiver's window. The title comes from the probe
// running inside the original cmd.exe, after it observes a console resize.
fn send_enter_when_ready(receiver: u32) -> bool {
    unsafe {
        let mut previous = None;
        while let Ok(hwnd) = FindWindowExW(None, previous, w!("BratanWindow"), PCWSTR::null()) {
            previous = Some(hwnd);
            let mut pid = 0;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if pid != receiver || !IsWindowVisible(hwnd).as_bool() {
                continue;
            }
            let mut title = [0; 128];
            let n = GetWindowTextW(hwnd, &mut title) as usize;
            if String::from_utf16_lossy(&title[..n]).starts_with("bratan-awaiting-enter") {
                let key = WPARAM(VK_RETURN.0.into());
                PostMessageW(Some(hwnd), WM_KEYDOWN, key, LPARAM(0x001c0001)).unwrap();
                PostMessageW(Some(hwnd), WM_KEYUP, key, LPARAM(0xc01c0001)).unwrap();
                return true;
            }
        }
    }
    false
}

fn exercise_handoff(test: &str, class: GUID) {
    let window = class == WINDOW_FIXTURE;
    if let Some(path) = std::env::var_os("BRATAN_TEST_CMD_PID") {
        return console_probe(path.into(), window);
    }
    if std::env::var_os("BRATAN_TEST_COM_RECEIVER").is_some() {
        if window {
            return run_for_class(class).unwrap();
        }
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap();
            ensure_proxy().unwrap();
            let (tx, rx) = mpsc::sync_channel(1);
            let factory: IClassFactory = Factory(tx).into();
            let _cookie =
                CoRegisterClassObject(&class, &factory, CLSCTX_LOCAL_SERVER, REGCLS_SINGLEUSE)
                    .unwrap();
            let console = rx.recv_timeout(Duration::from_secs(12)).unwrap();
            assert_eq!(console.title, "Test console");
            serve_console(console.pty);
        }
        return;
    }
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap();
        ensure_proxy().expect("process-local proxy registration");
        let id = CoCreateGuid().unwrap();
        let cwd = std::env::temp_dir();
        let profile = cwd.join(format!("bratan-handoff-{id:?}"));
        let settings = profile.join("bratan");
        let placement = settings.join("window-state");
        let saved = "20 20 420 420 0";
        if window {
            std::fs::create_dir_all(&settings).unwrap();
            std::fs::write(&placement, saved).unwrap();
            std::fs::write(
                settings.join("config"),
                "close-on-exit = always\nwindows-terminal-profiles = false\nworkspace = persistent\n",
            )
            .unwrap();
        }
        let mut receiver = Command::new(std::env::current_exe().unwrap())
            .args(["--ignored", "--exact", test, "--nocapture"])
            .env("BRATAN_TEST_COM_RECEIVER", "1")
            .env("APPDATA", &profile)
            .env("LOCALAPPDATA", &profile)
            .env(
                "BRATAN_PIPE_NAME",
                format!(r"\\.\pipe\bratan-fixture-{id:?}"),
            )
            .spawn()
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        let handoff: ITerminalHandoff3 = loop {
            match CoCreateInstance(&class, None, CLSCTX_LOCAL_SERVER) {
                Ok(h) => break h,
                Err(e) if Instant::now() > deadline => panic!("Activation failed: {e}"),
                Err(_) => std::thread::sleep(Duration::from_millis(100)),
            }
        };
        // Stand in for the OS launcher only. A real headless OpenConsole
        // handles the inherited signal pipe, terminal I/O and console APIs.
        let bratan_server::pty::Backend::Bundled(backend) = bratan_server::pty::default_backend()
        else {
            panic!("requires bundled OpenConsole");
        };
        let (mut read, mut signal) = (HANDLE::default(), HANDLE::default());
        CreatePipe(&mut read, &mut signal, None, 0).unwrap();
        let read_end = OwnedHandle::from_raw_handle(read.0);
        let signal_end = OwnedHandle::from_raw_handle(signal.0);
        SetHandleInformation(read, HANDLE_FLAG_INHERIT.0, HANDLE_FLAG_INHERIT).unwrap();
        let pid_file = cwd.join(format!("bratan-cmd-{id:?}.pid"));
        let mut host = Command::new(backend.path.with_file_name("OpenConsole.exe"))
            .args(["--headless", "--signal", &format!("{:p}", read.0)])
            .args(["--", "cmd.exe", "/d", "/q"])
            .creation_flags(CREATE_NO_WINDOW.0)
            .current_dir(&cwd)
            .env("BRATAN_TEST_CMD_PID", &pid_file)
            .env("BRATAN_TEST_PROBE", std::env::current_exe().unwrap())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        drop(read_end);
        let mut stdin = host.stdin.take().unwrap();
        let mut stdout = host.stdout.take().unwrap();
        let exit = if window { " & exit 37" } else { "" };
        write!(
            stdin,
            "\"%BRATAN_TEST_PROBE%\" --ignored --exact {test} --nocapture{exit}\r"
        )
        .unwrap();
        let deadline = Instant::now() + Duration::from_secs(8);
        let pid = loop {
            if let Ok(text) = std::fs::read_to_string(&pid_file)
                && let Ok(pid) = text.parse::<u32>()
            {
                break pid;
            }
            assert!(Instant::now() < deadline, "cmd.exe did not start the probe");
            std::thread::sleep(Duration::from_millis(20));
        };
        std::fs::remove_file(&pid_file).unwrap();
        let client = OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            false,
            pid,
        )
        .unwrap();
        let _client = OwnedHandle::from_raw_handle(client.0);
        // The host is already connected, so the reference is a placeholder.
        let reference = File::open(std::env::current_exe().unwrap()).unwrap();
        let startup = StartupInfo {
            title: BSTR::from("Test console"),
            show: 1,
            ..Default::default()
        };
        let (mut input, mut output) = (HANDLE::default(), HANDLE::default());
        handoff
            .EstablishPtyHandoff(
                &mut input,
                &mut output,
                signal,
                HANDLE(reference.as_raw_handle()),
                HANDLE(host.as_raw_handle()),
                client,
                &startup,
            )
            .ok()
            .unwrap();
        let mut input = File::from_raw_handle(input.0);
        let mut output = File::from_raw_handle(output.0);
        // OpenConsole started before COM supplied its pipe ends. Relay bytes
        // unchanged, with the real resize signal going directly to the host.
        // Verify the terminal status reply before forwarding the real stream.
        output.write_all(b"\x1b[5n").unwrap();
        let relay = std::thread::spawn(move || {
            let mut reply = [0; 4];
            input.read_exact(&mut reply).unwrap();
            assert_eq!(&reply, b"\x1b[0n");
            let _ = io::copy(&mut input, &mut stdin);
        });
        std::thread::spawn(move || {
            let _ = io::copy(&mut stdout, &mut output);
        });
        drop(handoff);
        drop(signal_end);
        let deadline = Instant::now() + Duration::from_secs(22);
        let mut sent_enter = false;
        while receiver.try_wait().unwrap().is_none() || host.try_wait().unwrap().is_none() {
            if window && !sent_enter {
                sent_enter = send_enter_when_ready(receiver.id());
            }
            if Instant::now() > deadline {
                let _ = host.kill();
                let _ = receiver.kill();
                panic!("console or receiver did not exit (sent Enter: {sent_enter})");
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(receiver.wait().unwrap().success());
        assert!(host.wait().unwrap().success());
        relay.join().unwrap();
        if window {
            assert!(sent_enter);
            let marker = pid_file.with_extension("entered");
            assert_eq!(std::fs::read(&marker).unwrap(), b"ok");
            std::fs::remove_file(marker).unwrap();
            assert_eq!(std::fs::read_to_string(placement).unwrap(), saved);
            assert!(!settings.join("layout.json").exists());
            std::fs::remove_dir_all(profile).unwrap();
        }
        CoUninitialize();
    }
}

fn serve_console(pty: Pty) {
    let pid = pty.pid();
    let name = format!(r"\\.\pipe\bratan-handoff-test-{}", std::process::id());
    let spawn = SpawnOpts {
        cmdline: "must-never-be-launched.exe".into(),
        cwd: None,
        env: vec![],
        cols: 80,
        rows: 25,
        cell_w_px: 8,
        cell_h_px: 16,
        scrollback_lines: 100,
        default_fg: (255, 255, 255),
        default_bg: (0, 0, 0),
        palette: vec![],
        image_storage_limit: 0,
        agent_detect: vec![],
    };
    let server =
        bratan_server::session::spawn_handoff_server(&name, pty, "Test console".into(), spawn)
            .unwrap();
    let mut link = ServerLink::connect_bound(&name).unwrap();
    link.send(ClientMsg::AttachWindow { workspace: None });
    link.send(ClientMsg::List);
    let pane = loop {
        if let ServerMsg::Panes(panes) = link.msgs.recv_timeout(Duration::from_secs(5)).unwrap() {
            assert_eq!(panes.len(), 1);
            assert_eq!(panes[0].shell_pid, pid);
            break panes[0].id;
        }
    };
    link.send(ClientMsg::Subscribe { panes: vec![pane] });
    let send = |cmd| assert!(link.send(ClientMsg::Cmd { pane, cmd }));
    let wait_for = |description: &str, matched: &dyn Fn(&PaneEvent) -> bool| {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let msg = link
                .msgs
                .recv_deadline(deadline)
                .unwrap_or_else(|_| panic!("missing {description}"));
            if let ServerMsg::Event { pane: id, ev } = msg {
                assert_eq!(id, pane);
                if let PaneEvent::Frame(frame) = &ev {
                    send(PaneCmd::Ready(frame.seq));
                }
                if matched(&ev) {
                    break;
                }
                if let PaneEvent::Exited(code) = ev {
                    panic!("unexpected exit {code} waiting for {description}");
                }
            }
        }
    };
    let wait_for_text = |marker: &str| {
        wait_for(marker, &|ev| {
            matches!(ev, PaneEvent::Frame(frame)
            if frame.dirty_rows.iter().any(|row|
                row.runs.iter().any(|r| r.text.contains(marker))))
        });
    };
    send(PaneCmd::Resize {
        cols: 113,
        rows: 37,
        cell_w_px: 8,
        cell_h_px: 16,
    });
    wait_for_text("bratan-resized");
    send(PaneCmd::Key(KeyEvent {
        code: KeyCode::KeyC,
        mods: Mods(Mods::CTRL),
        text: None,
        action: KeyAction::Press,
        composing: false,
        unshifted: Some('c'),
        win32: Some(Win32Key {
            vk: 0x43,
            scan: 0x2e,
            control_state: 8,
            repeat_count: 1,
            units: vec![3],
        }),
    }));
    wait_for_text("bratan-interrupted");
    send(PaneCmd::Text("title bratan-cwd-%CD%\r".into()));
    let cwd = std::env::temp_dir();
    let expected = format!(
        "bratan-cwd-{}",
        cwd.to_string_lossy().trim_end_matches('\\')
    );
    wait_for(
        "working directory",
        &|ev| matches!(ev, PaneEvent::Title(title) if title.ends_with(&expected)),
    );
    send(PaneCmd::Text("exit 37\r".into()));
    wait_for("exit status", &|ev| matches!(ev, PaneEvent::Exited(37)));
    link.send(ClientMsg::ExitOnLastWindow(true));
    link.finish(ClientMsg::DetachWindow);
    server.join().unwrap().unwrap();
}
