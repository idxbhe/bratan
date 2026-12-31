//! Win32 top-level window: per-monitor DPI, dark title bar, message loop.
use std::cell::RefCell;

use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, RECT, WAIT_OBJECT_0, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    BLACK_BRUSH, GetMonitorInfoW, GetStockObject, HBRUSH, MONITOR_DEFAULTTONEAREST, MONITORINFO,
    MonitorFromWindow,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow, GetSystemMetricsForDpi,
    SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_PROCESSKEY;
use windows::Win32::UI::WindowsAndMessaging::{
    CS_HREDRAW, CS_VREDRAW, CW_USEDEFAULT, CreateWindowExW, DefWindowProcW, DispatchMessageW,
    GetClientRect, GetWindowPlacement, IDC_ARROW, IsZoomed, LoadCursorW, LoadIconW, MSG,
    MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, NCCALCSIZE_PARAMS, PM_REMOVE, PeekMessageW,
    PostQuitMessage, QS_ALLINPUT, RegisterClassExW, SM_CXFRAME, SM_CXPADDEDBORDER, SM_CYFRAME,
    SW_HIDE, SW_SHOW, SW_SHOWMAXIMIZED, SWP_FRAMECHANGED, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
    SetWindowPlacement, SetWindowPos, ShowWindow, TranslateMessage, WINDOWPLACEMENT, WM_CLOSE,
    WM_DESTROY, WM_DPICHANGED, WM_KEYDOWN, WM_NCCALCSIZE, WM_QUIT, WM_SIZE, WNDCLASSEXW,
    WPF_RESTORETOMAXIMIZED, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_OVERLAPPEDWINDOW, WS_POPUP,
};
use windows::core::{PCWSTR, Result, w};

/// Messages the app cares about; everything else arrives as `Raw` (keys, mouse, IME, focus).
pub enum WinMsg {
    Resize {
        w: u32,
        h: u32,
    },
    DpiChanged {
        dpi: u32,
        suggested: RECT,
    },
    Close,
    Raw {
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    },
}

type Handler = Box<dyn FnMut(HWND, WinMsg) -> Option<LRESULT>>;

thread_local! {
    static HANDLER: RefCell<Option<Handler>> = const { RefCell::new(None) };
}

pub struct Window {
    hwnd: HWND,
}

fn placement_path() -> Option<std::path::PathBuf> {
    Some(
        std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA")?)
            .join("bratan")
            .join("window-state"),
    )
}

fn parse_placement(value: &str) -> Option<(RECT, bool)> {
    let mut parts = value.split_whitespace();
    let mut number = || parts.next()?.parse::<i32>().ok();
    let rect = RECT {
        left: number()?,
        top: number()?,
        right: number()?,
        bottom: number()?,
    };
    let maximized = match number()? {
        0 => false,
        1 => true,
        _ => return None,
    };
    let width = rect.right.checked_sub(rect.left)?;
    let height = rect.bottom.checked_sub(rect.top)?;
    (parts.next().is_none() && (64..=32768).contains(&width) && (32..=32768).contains(&height))
        .then_some((rect, maximized))
}

impl Window {
    pub fn create(title: &str, w: i32, h: i32) -> Result<Window> {
        Window::create_ex(title, w, h, false)
    }

    /// `quick`: the quick terminal's window: a frameless popup, topmost, with no taskbar button.
    pub fn create_ex(title: &str, w: i32, h: i32, quick: bool) -> Result<Window> {
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let hinst = GetModuleHandleW(None)?;
            let class = w!("BratanWindow");
            let wc = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(wndproc),
                hInstance: hinst.into(),
                // Resource 1 from build.rs; the system also takes the small icon from it.
                hIcon: LoadIconW(Some(hinst.into()), PCWSTR(1 as _)).unwrap_or_default(),
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0),
                lpszClassName: class,
                ..Default::default()
            };
            RegisterClassExW(&wc);
            let title: Vec<u16> = title.encode_utf16().chain([0]).collect();
            // No redirection bitmap: the flip-model swap chain (HWND or composition) is the only surface.
            let (ex, style) = if quick {
                (
                    WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                    WS_POPUP,
                )
            } else {
                (WS_EX_NOREDIRECTIONBITMAP, WS_OVERLAPPEDWINDOW)
            };
            let hwnd = CreateWindowExW(
                ex,
                class,
                PCWSTR(title.as_ptr()),
                style,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                w,
                h,
                None,
                None,
                Some(hinst.into()),
                None,
            )?;
            if !quick && let Err(e) = crate::notify::set_window_app_id(hwnd) {
                tracing::warn!("taskbar app id: {e}");
            }
            let dark: i32 = 1;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                (&raw const dark).cast(),
                4,
            );
            let _ = SetWindowPos(
                hwnd,
                None,
                0,
                0,
                0,
                0,
                SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER,
            );
            Ok(Window { hwnd })
        }
    }

    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }

    pub(crate) fn restore_placement(&self) -> Option<bool> {
        let (normal, maximized) =
            parse_placement(&std::fs::read_to_string(placement_path()?).ok()?)?;
        let placement = WINDOWPLACEMENT {
            length: size_of::<WINDOWPLACEMENT>() as u32,
            showCmd: SW_HIDE.0 as u32,
            rcNormalPosition: normal,
            ..Default::default()
        };
        unsafe { SetWindowPlacement(self.hwnd, &placement) }.ok()?;
        Some(maximized)
    }

    pub(crate) fn save_placement(&self) {
        let Some(path) = placement_path() else { return };
        let mut placement = WINDOWPLACEMENT {
            length: size_of::<WINDOWPLACEMENT>() as u32,
            ..Default::default()
        };
        if unsafe { GetWindowPlacement(self.hwnd, &mut placement) }.is_err() {
            return;
        }
        let maximized = placement.showCmd == SW_SHOWMAXIMIZED.0 as u32
            || placement.flags.contains(WPF_RESTORETOMAXIMIZED);
        let RECT {
            left,
            top,
            right,
            bottom,
        } = placement.rcNormalPosition;
        let value = format!("{left} {top} {right} {bottom} {}", u8::from(maximized));
        if let Err(error) = std::fs::create_dir_all(path.parent().unwrap())
            .and_then(|_| std::fs::write(path, value))
        {
            tracing::warn!(%error, "cannot save window placement");
        }
    }

    pub(crate) fn show_maximized(&self) {
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOWMAXIMIZED);
        }
    }

    pub fn show(&self) {
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOW);
        }
    }

    pub fn is_maximized(&self) -> bool {
        unsafe { IsZoomed(self.hwnd) }.as_bool()
    }

    pub fn dpi(&self) -> u32 {
        unsafe { GetDpiForWindow(self.hwnd) }.max(96)
    }

    pub fn client_size(&self) -> (u32, u32) {
        let mut r = RECT::default();
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut r);
        }
        (
            (r.right - r.left).max(0) as u32,
            (r.bottom - r.top).max(0) as u32,
        )
    }
}

/// Blur what is behind the window where it is transparent (`background-blur`). The region is the
/// window's accent policy: `ACCENT_ENABLE_BLURBEHIND` blurs the backdrop without tinting it, so the
/// pane's own background and opacity still choose the colour. Off clears the accent.
pub fn set_blur(hwnd: HWND, mode: u8) {
    #[repr(C)]
    struct AccentPolicy {
        state: u32,
        flags: u32,
        gradient_color: u32,
        animation_id: u32,
    }
    #[repr(C)]
    struct Data {
        attrib: u32,
        data: *mut std::ffi::c_void,
        size: usize,
    }
    const WCA_ACCENT_POLICY: u32 = 19;
    const ACCENT_DISABLED: u32 = 0;
    const ACCENT_ENABLE_BLURBEHIND: u32 = 3;
    const ACCENT_ENABLE_ACRYLICBLURBEHIND: u32 = 4;
    let mut policy = AccentPolicy {
        state: match mode {
            1 => ACCENT_ENABLE_BLURBEHIND,
            2 => ACCENT_ENABLE_ACRYLICBLURBEHIND,
            _ => ACCENT_DISABLED,
        },
        flags: 0,
        gradient_color: if mode == 2 { 0x20000000 } else { 0 },
        animation_id: 0,
    };
    let mut data = Data {
        attrib: WCA_ACCENT_POLICY,
        data: (&raw mut policy).cast(),
        size: std::mem::size_of::<AccentPolicy>(),
    };
    // Undocumented and missing from user32.lib: look it up in the loaded DLL, and do nothing without it.
    type SetAccent = unsafe extern "system" fn(isize, *mut Data) -> i32;
    unsafe {
        let Ok(lib) = windows::Win32::System::LibraryLoader::GetModuleHandleW(windows::core::w!(
            "user32.dll"
        )) else {
            return;
        };
        if let Some(p) = windows::Win32::System::LibraryLoader::GetProcAddress(
            lib,
            windows::core::s!("SetWindowCompositionAttribute"),
        ) {
            let f: SetAccent = std::mem::transmute(p);
            if f(hwnd.0 as isize, &raw mut data) == 0 && mode == 2 {
                set_blur(hwnd, 1);
            }
        }
    }
}

pub enum LoopControl {
    Continue,
    Exit,
}

/// What `idle` asks of the loop: whether to keep going, how long it may sleep, and an optional
/// handle to wait on as well (the swap chain's frame-latency object while a frame is pending).
pub struct Idle {
    pub ctl: LoopControl,
    pub sleep_ms: u32,
    pub wait_on: Option<HANDLE>,
}

/// Run until `WM_QUIT`. `handler` receives window messages; `idle(signaled)` runs whenever the queue
/// is empty. `signaled` is true when the loop woke because `wait_on` fired: that wait *acquired* it.
pub fn run_message_loop(
    handler: impl FnMut(HWND, WinMsg) -> Option<LRESULT> + 'static,
    mut idle: impl FnMut(bool) -> Idle,
) {
    let mut signaled = false;
    HANDLER.with(|h| *h.borrow_mut() = Some(Box::new(handler)));
    let mut msg = MSG::default();
    loop {
        // Window messages (input) are always drained before the app does frame work.
        while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
            if msg.message == WM_QUIT {
                HANDLER.with(|h| h.borrow_mut().take());
                return;
            }
            // TranslateMessage only for IME keys (it drives ImmTranslateMessage -> WM_IME_COMPOSITION);
            // everything else goes to input::KeyTranslator, which owns key->text and dead-key state.
            unsafe {
                if msg.message == WM_KEYDOWN && msg.wParam.0 == usize::from(VK_PROCESSKEY.0) {
                    let _ = TranslateMessage(&msg);
                }
                DispatchMessageW(&msg);
            }
        }
        let next = idle(std::mem::take(&mut signaled));
        if let LoopControl::Exit = next.ctl {
            HANDLER.with(|h| h.borrow_mut().take());
            return;
        }
        let handles: Vec<HANDLE> = next.wait_on.into_iter().collect();
        let r = unsafe {
            MsgWaitForMultipleObjectsEx(
                Some(&handles),
                next.sleep_ms,
                QS_ALLINPUT,
                MWMO_INPUTAVAILABLE,
            )
        };
        signaled = !handles.is_empty() && r == WAIT_OBJECT_0;
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        let ev = match msg {
            WM_SIZE => Some(WinMsg::Resize {
                w: (lparam.0 & 0xffff) as u32,
                h: ((lparam.0 >> 16) & 0xffff) as u32,
            }),
            WM_DPICHANGED => Some(WinMsg::DpiChanged {
                dpi: (wparam.0 & 0xffff) as u32,
                suggested: *(lparam.0 as *const RECT),
            }),
            // Custom chrome: the client area is the whole window. Keeping Windows' frame here would
            // leave an unpainted strip around the content; resize edges are hit-tested from inside the
            // client by `titlebar::nc_hit` instead.
            WM_NCCALCSIZE if wparam.0 != 0 => {
                let p = &mut *(lparam.0 as *mut NCCALCSIZE_PARAMS);
                if IsZoomed(hwnd).as_bool() {
                    let dpi = GetDpiForWindow(hwnd);
                    let frame_x = GetSystemMetricsForDpi(SM_CXFRAME, dpi)
                        + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi);
                    let frame_y = GetSystemMetricsForDpi(SM_CYFRAME, dpi)
                        + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi);
                    let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
                    let mut info = MONITORINFO {
                        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                        ..Default::default()
                    };
                    if GetMonitorInfoW(monitor, &mut info).as_bool() {
                        let work = info.rcWork;
                        if p.rgrc[0].left < work.left {
                            p.rgrc[0].left += frame_x;
                        }
                        if p.rgrc[0].right > work.right {
                            p.rgrc[0].right -= frame_x;
                        }
                        if p.rgrc[0].top < work.top {
                            p.rgrc[0].top += frame_y;
                        }
                        if p.rgrc[0].bottom > work.bottom {
                            p.rgrc[0].bottom -= frame_y;
                        }
                    }
                }
                return LRESULT(0);
            }
            WM_CLOSE => Some(WinMsg::Close),
            WM_DESTROY => {
                crate::notify::clear_window_app_id(hwnd);
                PostQuitMessage(0);
                None
            }
            _ => Some(WinMsg::Raw {
                msg,
                wparam,
                lparam,
            }),
        };
        if let Some(ev) = ev {
            // try_borrow: a handler that re-enters (e.g. SetWindowPos inside DpiChanged) falls back to default.
            let r = HANDLER.with(|h| {
                h.try_borrow_mut()
                    .ok()
                    .and_then(|mut h| h.as_mut().and_then(|f| f(hwnd, ev)))
            });
            if let Some(r) = r {
                return r;
            }
        }
        DefWindowProcW(hwnd, msg, wparam, lparam)
    }
}

/// Windows' "Show animations" setting (Settings › Accessibility › Visual effects).
pub fn animations_enabled() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{
        SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
    };
    let mut on = windows::core::BOOL(1);
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&raw mut on).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    ok.is_err() || on.as_bool()
}
