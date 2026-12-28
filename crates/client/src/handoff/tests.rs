use super::*;
use crate::link::ServerLink;
use bratan_proto::pane::SpawnOpts;
use bratan_proto::wire::{ClientMsg, ServerMsg};
use std::fs::File;
use std::io::{Read, Write};
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::time::Instant;
use windows::Win32::System::Pipes::CreatePipe;

// Never activate the user's installed Bratan or change COM registration.
const FIXTURE: GUID = GUID::from_u128(0x328fb762_3d80_4d30_868a_11bb5446fd1e);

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
    if std::env::var_os("BRATAN_TEST_COM_RECEIVER").is_some() {
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap();
            ensure_proxy().unwrap();
            let (tx, rx) = mpsc::sync_channel(1);
            let factory: IClassFactory = Factory(tx).into();
            let _cookie =
                CoRegisterClassObject(&FIXTURE, &factory, CLSCTX_LOCAL_SERVER, REGCLS_SINGLEUSE)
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
        let mut receiver = Command::new(std::env::current_exe().unwrap())
            .args([
                "--ignored",
                "--exact",
                "handoff::tests::cross_process_handoff",
                "--nocapture",
            ])
            .env("BRATAN_TEST_COM_RECEIVER", "1")
            .spawn()
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        let handoff: ITerminalHandoff3 = loop {
            match CoCreateInstance(&FIXTURE, None, CLSCTX_LOCAL_SERVER) {
                Ok(h) => break h,
                Err(e) if Instant::now() > deadline => panic!("Activation failed: {e}"),
                Err(_) => std::thread::sleep(Duration::from_millis(100)),
            }
        };
        // A disposable process supplies real process handles. It exits when
        // stdin closes and is never assigned to Bratan's job.
        let mut host = Command::new("cmd.exe")
            .args(["/d", "/q"])
            .creation_flags(0x08000000)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let process = HANDLE(host.as_raw_handle());
        let (mut read, mut signal) = (HANDLE::default(), HANDLE::default());
        CreatePipe(&mut read, &mut signal, None, 0).unwrap();
        let _read = OwnedHandle::from_raw_handle(read.0);
        let _signal = OwnedHandle::from_raw_handle(signal.0);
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
                process,
                process,
                &startup,
            )
            .ok()
            .unwrap();
        let mut input = File::from_raw_handle(input.0);
        let mut output = File::from_raw_handle(output.0);
        output.write_all(b"external console\r\n\x1b[5n").unwrap();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let mut answer = [0; 4];
            if input.read_exact(&mut answer).is_ok() {
                let _ = tx.send(answer);
            }
        });
        let response = rx.recv_timeout(Duration::from_secs(8));
        drop(output);
        drop(host.stdin.take());
        host.wait().unwrap();
        drop(handoff);
        let deadline = Instant::now() + Duration::from_secs(10);
        while receiver.try_wait().unwrap().is_none() {
            if Instant::now() > deadline {
                receiver.kill().unwrap();
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(receiver.wait().unwrap().success());
        assert_eq!(&response.unwrap(), b"\x1b[0n");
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
    loop {
        if let ServerMsg::Panes(panes) = link.msgs.recv_timeout(Duration::from_secs(5)).unwrap() {
            assert_eq!(panes.len(), 1);
            assert_eq!(panes[0].shell_pid, pid);
            break;
        }
    }
    // Wait until the client exits so the output reader can answer the
    // host's terminal-status query even when attachment races the first frame.
    let deadline = Instant::now() + Duration::from_secs(10);
    while bratan_server::pty::is_alive(pid) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    link.finish(ClientMsg::ServerStop);
    server.join().unwrap().unwrap();
}
