//! One single-use COM activation per external console. The window remains
//! on its STA thread while RPC dispatches on the MTA.
#![allow(non_snake_case, clippy::too_many_arguments)] // COM ABI
use std::ffi::c_void;
use std::os::windows::io::{BorrowedHandle, FromRawHandle, IntoRawHandle, OwnedHandle};
use std::sync::Mutex;
use std::sync::mpsc::{self, SyncSender};
use std::time::Duration;

use bratan_server::pty::Pty;
use windows::Win32::Foundation::{
    CLASS_E_NOAGGREGATION, E_ACCESSDENIED, E_FAIL, E_HANDLE, E_POINTER, HANDLE,
};
use windows::Win32::Security::{
    EqualSid, GetTokenInformation, SID_AND_ATTRIBUTES, TOKEN_INFORMATION_CLASS, TOKEN_QUERY,
    TokenIntegrityLevel, TokenUser,
};
use windows::Win32::System::Com::*;
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentThread, OpenProcessToken, OpenThreadToken,
};
use windows_core::{
    BOOL, BSTR, GUID, HRESULT, IUnknown, IUnknown_Vtbl, Interface, Ref, Result, implement,
    interface,
};

pub const CLASS: GUID = GUID::from_u128(0xc57c5853_136d_4968_94a8_5a402f38d150);

// Microsoft Terminal src/host/proxy/ITerminalHandoff.idl. BSTRs are borrowed.
#[derive(Default)]
#[repr(C)]
struct StartupInfo {
    title: BSTR,
    icon: BSTR,
    icon_index: i32,
    x: u32,
    y: u32,
    width: u32,
    height: u32,
    columns: u32,
    rows: u32,
    fill: u32,
    flags: u32,
    show: u16,
}

#[interface("6f23da90-15c5-4203-9db0-64e73f1b1b00")]
unsafe trait ITerminalHandoff3: IUnknown {
    fn EstablishPtyHandoff(
        &self,
        input: *mut HANDLE,
        output: *mut HANDLE,
        signal: HANDLE,
        reference: HANDLE,
        server: HANDLE,
        client: HANDLE,
        startup: *const StartupInfo,
    ) -> HRESULT;
}

pub struct Session {
    pub pty: Pty,
    pub title: String,
    pub show: u16,
}

// TokenUser and TokenIntegrityLevel both begin with a SID_AND_ATTRIBUTES.
// Keep backing storage alive until EqualSid has consumed the two SIDs.
fn same_identity(caller: HANDLE, local: HANDLE) -> Result<()> {
    fn info(token: HANDLE, class: TOKEN_INFORMATION_CLASS, buf: &mut [usize; 96]) -> Result<()> {
        let mut len = 0;
        unsafe {
            GetTokenInformation(
                token,
                class,
                Some(buf.as_mut_ptr().cast()),
                size_of_val(buf) as u32,
                &mut len,
            )
        }
    }
    for class in [TokenUser, TokenIntegrityLevel] {
        let mut a = [0; 96];
        let mut b = [0; 96];
        info(caller, class, &mut a)?;
        info(local, class, &mut b)?;
        unsafe {
            EqualSid(
                (*a.as_ptr().cast::<SID_AND_ATTRIBUTES>()).Sid,
                (*b.as_ptr().cast::<SID_AND_ATTRIBUTES>()).Sid,
            )?;
        }
    }
    Ok(())
}

fn check_caller() -> Result<()> {
    unsafe {
        let mut caller = HANDLE::default();
        CoImpersonateClient()?;
        let opened = OpenThreadToken(GetCurrentThread(), TOKEN_QUERY, true, &mut caller);
        if CoRevertToSelf().is_err() {
            // Never return an impersonating thread to the COM pool.
            std::process::abort();
        }
        opened?;
        let _caller = OwnedHandle::from_raw_handle(caller.0);
        let mut local = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut local)?;
        let _local = OwnedHandle::from_raw_handle(local.0);
        same_identity(caller, local)
    }
}

// Force standard COM marshaling so the generated NDR stub transfers the
// system handles. The free-threaded marshaler cannot marshal this contract.
#[implement(ITerminalHandoff3, Agile = false)]
struct Receiver(Mutex<Option<SyncSender<Session>>>);

impl ITerminalHandoff3_Impl for Receiver_Impl {
    unsafe fn EstablishPtyHandoff(
        &self,
        input: *mut HANDLE,
        output: *mut HANDLE,
        signal: HANDLE,
        reference: HANDLE,
        server: HANDLE,
        client: HANDLE,
        startup: *const StartupInfo,
    ) -> HRESULT {
        if input.is_null() || output.is_null() || startup.is_null() {
            return E_POINTER;
        }
        unsafe {
            *input = HANDLE::default();
            *output = HANDLE::default();
        }
        if check_caller().is_err() {
            return E_ACCESSDENIED;
        }
        let Some(tx) = self.0.lock().ok().and_then(|mut sender| sender.take()) else {
            return E_FAIL;
        };
        let copy = |h: HANDLE| -> Result<OwnedHandle> {
            if h.is_invalid() {
                return Err(E_HANDLE.into());
            }
            Ok(unsafe { BorrowedHandle::borrow_raw(h.0) }.try_clone_to_owned()?)
        };
        let result = (|| -> Result<()> {
            let (pty, host_input, host_output) = Pty::adopt(
                copy(server)?,
                copy(reference)?,
                copy(signal)?,
                copy(client)?,
            )?;
            let startup = unsafe { &*startup };
            let title: String = String::from_utf16_lossy(&startup.title)
                .chars()
                .filter(|c| !c.is_control())
                .take(256)
                .collect();
            tx.send(Session {
                pty,
                title,
                show: startup.show,
            })
            .map_err(|_| E_FAIL)?;
            // RPC transfers and closes the two [out, system_handle] values.
            unsafe {
                *input = HANDLE(host_input.into_raw_handle());
                *output = HANDLE(host_output.into_raw_handle());
            }
            Ok(())
        })();
        if let Err(e) = &result {
            tracing::error!("Windows console handoff failed: {e}");
        }
        result.into()
    }
}

#[implement(IClassFactory, Agile = false)]
struct Factory(SyncSender<Session>);

impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(
        &self,
        outer: Ref<IUnknown>,
        iid: *const GUID,
        out: *mut *mut c_void,
    ) -> Result<()> {
        if iid.is_null() || out.is_null() {
            return Err(E_POINTER.into());
        }
        unsafe {
            *out = std::ptr::null_mut();
        }
        if !outer.is_null() {
            return Err(CLASS_E_NOAGGREGATION.into());
        }
        let receiver: ITerminalHandoff3 = Receiver(Mutex::new(Some(self.0.clone()))).into();
        unsafe { receiver.query(iid, out).ok() }
    }

    fn LockServer(&self, _: BOOL) -> Result<()> {
        Ok(())
    }
}

// Register the SDK-generated proxy only in this process. A single-interface
// MIDL proxy defaults to the first IID as its proxy class ID.
fn ensure_proxy() -> Result<()> {
    unsafe extern "system" {
        fn BratanDllGetClassObject(
            class: *const GUID,
            iid: *const GUID,
            result: *mut *mut c_void,
        ) -> HRESULT;
    }
    unsafe {
        let proxy = GUID::from_u128(0xd776818e_96a7_4367_8a86_591ea8fb4969);
        let mut raw = std::ptr::null_mut();
        let ips = GUID::from_u128(0xd5f569d0_593b_101a_b569_08002b2dbf7a);
        BratanDllGetClassObject(&ITerminalHandoff3::IID, &ips, &mut raw).ok()?;
        let factory = IUnknown::from_raw(raw);
        CoRegisterClassObject(&proxy, &factory, CLSCTX_INPROC_SERVER, REGCLS_MULTIPLEUSE)?;
        CoRegisterPSClsid(&ITerminalHandoff3::IID, &proxy)?;
        Ok(())
    }
}

pub fn run() -> Result<()> {
    run_for_class(CLASS)
}

fn run_for_class(class: GUID) -> Result<()> {
    let (tx, rx) = mpsc::sync_channel(1);
    let (stop, done) = mpsc::channel::<()>();
    let worker = std::thread::Builder::new()
        .name("bratan-com".into())
        .spawn(move || unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
            ensure_proxy()?;
            let factory: IClassFactory = Factory(tx).into();
            let registration =
                CoRegisterClassObject(&class, &factory, CLSCTX_LOCAL_SERVER, REGCLS_SINGLEUSE);
            if let Ok(cookie) = registration {
                let _ = done.recv();
                let _ = CoRevokeClassObject(cookie);
            }
            drop(factory);
            CoUninitialize();
            registration.map(|_| ())
        })?;
    let result = match rx.recv_timeout(Duration::from_secs(30)) {
        Ok(session) => crate::app::run_with_handoff(false, Some(session)),
        Err(_) => Err(E_FAIL.into()),
    };
    drop(stop);
    worker.join().map_err(|_| E_FAIL)??;
    result
}

#[cfg(test)]
mod tests;
