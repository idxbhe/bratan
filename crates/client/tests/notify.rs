//! When an agent notification shows, and how (spec §5.4).
use bratan_client::notify::{Ways, notify_ways};
use bratan_client::window::Window;
use bratan_config::AgentNotify;
use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Variant::VT_LPWSTR;
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
use windows::Win32::UI::WindowsAndMessaging::DestroyWindow;

fn window_app_id(quick: bool) -> windows::core::Result<PROPVARIANT> {
    let window = Window::create_ex("Bratan", 320, 200, quick)?;
    unsafe {
        let store: IPropertyStore = SHGetPropertyStoreForWindow(window.hwnd())?;
        let id = store.GetValue(&PKEY_AppUserModel_ID);
        DestroyWindow(window.hwnd())?;
        id
    }
}

#[test]
fn taskbar_window_matches_the_installer_shortcut_before_show() -> windows::core::Result<()> {
    let id = window_app_id(false)?;
    assert_eq!(id.vt(), VT_LPWSTR);
    assert_eq!(id.to_string(), bratan_client::notify::AUMID);
    let setup = include_str!("../../../packaging/bratan.iss");
    for task in ["desktopicon", "startmenuicon"] {
        assert!(setup.lines().any(|line| {
            line.contains(&format!("Tasks: {task}"))
                && line.contains(&format!(r#"AppUserModelID: "{id}""#))
        }));
    }
    Ok(())
}

#[test]
fn quick_terminal_has_no_explicit_taskbar_id() -> windows::core::Result<()> {
    assert!(window_app_id(true)?.is_empty());
    Ok(())
}

fn cfg() -> AgentNotify {
    AgentNotify::default()
}

#[test]
fn defaults_toast_flash_badge_when_unfocused() {
    let w = notify_ways(&cfg(), false, true, 12 * 60);
    assert_eq!(
        w,
        Ways {
            toast: true,
            flash: true,
            badge: true,
            sound: false
        }
    );
}

#[test]
fn foreground_and_visible_shows_nothing_unless_always() {
    assert_eq!(
        notify_ways(&cfg(), true, true, 600),
        Ways::default(),
        "the user is looking at it"
    );
    assert!(
        notify_ways(&cfg(), true, false, 600).toast,
        "foreground but the pane is hidden"
    );
    assert!(
        !notify_ways(&cfg(), true, false, 600).flash,
        "no taskbar flash for a foreground window"
    );
    let always = AgentNotify {
        when_always: true,
        ..cfg()
    };
    assert!(notify_ways(&always, true, true, 600).toast);
}

#[test]
fn quiet_hours_silence_everything_but_the_badge() {
    let quiet = AgentNotify {
        quiet: Some((22 * 60, 8 * 60)),
        sound: true,
        ..cfg()
    };
    let at = |h: u32| notify_ways(&quiet, false, false, h * 60);
    assert_eq!(
        at(23),
        Ways {
            toast: false,
            flash: false,
            badge: true,
            sound: false
        },
        "across midnight"
    );
    assert_eq!(
        at(3),
        Ways {
            toast: false,
            flash: false,
            badge: true,
            sound: false
        }
    );
    assert!(at(12).toast && at(12).sound);
}

#[test]
fn config_subset_is_respected() {
    let only_flash = AgentNotify {
        toast: false,
        badge: false,
        ..cfg()
    };
    assert_eq!(
        notify_ways(&only_flash, false, false, 600),
        Ways {
            toast: false,
            flash: true,
            badge: false,
            sound: false
        }
    );
}
