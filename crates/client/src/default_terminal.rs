//! Read Windows' selection. Only the Windows picker changes it.
use windows::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, HWND};
use windows::Win32::Storage::Packaging::Appx::{
    GetPackagesByPackageFamily, PACKAGE_ID, PackageFamilyNameFromId,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegGetValueW,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    IDOK, MB_ICONINFORMATION, MB_OK, MB_OKCANCEL, MessageBoxW, SW_SHOWNORMAL,
};
use windows::core::{GUID, PCWSTR, PWSTR, w};

const HOST: GUID = GUID::from_u128(0x2eaca947_7f5f_4cfa_ba87_8f7fbeefbe69);
const INBOX: GUID = GUID::from_u128(0xb23d10c0_e52e_411e_9d5b_c09fdf709c7d);
const OS: PCWSTR = w!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion");
const STARTUP: PCWSTR = w!(r"Console\%%Startup");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Unsupported,
    MissingHost,
    Unregistered,
    Automatic,
    ConsoleHost,
    Other,
    Bratan,
}

impl Status {
    pub fn label(self) -> &'static str {
        match self {
            Self::Unsupported => "Windows default terminal unavailable",
            Self::MissingHost => "Default terminal requires Windows Terminal 1.24+",
            Self::Unregistered => "Default terminal registration required",
            Self::Automatic => "Make Bratan the default terminal (Windows decides)",
            Self::ConsoleHost => "Make Bratan the default terminal (Console Host)",
            Self::Other => "Make Bratan the default terminal (another app)",
            Self::Bratan => "Bratan is the Windows default terminal",
        }
    }

    pub fn help(self) -> &'static str {
        match self {
            Self::Unsupported => "Install Windows 11 or Windows 10 22H2 with KB5026435 or later.",
            Self::MissingHost => {
                "Install or update Windows Terminal (stable, 1.24 or later). Bratan uses its OpenConsole host for external consoles."
            }
            Self::Unregistered => {
                "Install Bratan with the signed Windows terminal integration package. The portable ZIP alone cannot register a default terminal."
            }
            _ => {
                "In Windows Terminal, open Settings → Startup → Default terminal application. Select Bratan and save. This does not change your default shell profile."
            }
        }
    }

    pub fn read() -> Self {
        let build = read_string(HKEY_LOCAL_MACHINE, OS, w!("CurrentBuildNumber"))
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        let mut revision = 0u32;
        unsafe {
            let mut bytes = 4;
            let _ = RegGetValueW(
                HKEY_LOCAL_MACHINE,
                OS,
                w!("UBR"),
                RRF_RT_REG_DWORD,
                None,
                Some((&raw mut revision).cast()),
                Some(&mut bytes),
            );
        }
        if !supported(build, revision) {
            return Self::Unsupported;
        }
        if host_package().is_none() {
            return Self::MissingHost;
        }
        if !registered() {
            return Self::Unregistered;
        }
        let read = |key| read_string(HKEY_CURRENT_USER, STARTUP, key).unwrap_or_default();
        selection(
            &read(w!("DelegationConsole")),
            &read(w!("DelegationTerminal")),
        )
    }

    pub fn choose(self, hwnd: HWND) {
        let available = matches!(
            self,
            Self::Automatic | Self::ConsoleHost | Self::Other | Self::Bratan
        );
        let show = |text: &str, buttons| {
            let wide: Vec<_> = text.encode_utf16().chain([0]).collect();
            unsafe {
                MessageBoxW(
                    Some(hwnd),
                    PCWSTR(wide.as_ptr()),
                    w!("Windows default terminal"),
                    MB_ICONINFORMATION | buttons,
                )
            }
        };
        if !available {
            show(self.help(), MB_OK);
            return;
        }
        if show(
            &format!("{}\n\nOpen Windows Terminal now?", self.help()),
            MB_OKCANCEL,
        ) != IDOK
        {
            return;
        }
        // Use the installed package's AUMID, independent of PATH and the wt execution alias.
        let result = unsafe {
            ShellExecuteW(
                Some(hwnd),
                w!("open"),
                w!(r"shell:AppsFolder\Microsoft.WindowsTerminal_8wekyb3d8bbwe!App"),
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            )
        };
        if result.0 as isize <= 32 {
            show(
                "Open Windows Terminal from Start, then go to Settings → Startup → Default terminal application.",
                MB_OK,
            );
        }
    }
}

fn supported(build: u32, revision: u32) -> bool {
    build >= 22000 || (build == 19045 && revision >= 3031)
}

fn host_version(name: &str) -> bool {
    let Some(version) = name.split('_').nth(1) else {
        return false;
    };
    let mut parts = version.split('.').map(|n| n.parse::<u32>().unwrap_or(0));
    (parts.next(), parts.next()) >= (Some(1), Some(24))
}

pub(crate) fn host_package() -> Option<String> {
    packages(w!("Microsoft.WindowsTerminal_8wekyb3d8bbwe"))
        .into_iter()
        .find(|name| name.contains("_x64__") && host_version(name))
}

fn selection(console: &str, terminal: &str) -> Status {
    let matches = |s: &str, id: GUID| s.eq_ignore_ascii_case(&format!("{{{id:?}}}"));
    for s in [console, terminal] {
        if s.is_empty() || matches(s, GUID::zeroed()) {
            return Status::Automatic;
        }
    }
    if matches(console, INBOX) || matches(terminal, INBOX) {
        return Status::ConsoleHost;
    }
    if matches(console, HOST) && matches(terminal, crate::handoff::CLASS) {
        Status::Bratan
    } else {
        Status::Other
    }
}

fn read_string(root: HKEY, key: PCWSTR, value: PCWSTR) -> Option<String> {
    let mut buf = [0u16; 128];
    let mut len = size_of_val(&buf) as u32;
    unsafe {
        RegGetValueW(
            root,
            key,
            value,
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut len),
        )
        .ok()
        .ok()?;
    }
    Some(String::from_utf16_lossy(
        &buf[..buf.iter().position(|&c| c == 0)?],
    ))
}

fn packages(family: PCWSTR) -> Vec<String> {
    let (mut count, mut size) = (0, 0);
    unsafe {
        if GetPackagesByPackageFamily(family, &mut count, None, &mut size, None)
            != ERROR_INSUFFICIENT_BUFFER
        {
            return Vec::new();
        }
        let mut names = vec![PWSTR::null(); count as usize];
        let mut buf = vec![0; size as usize];
        if GetPackagesByPackageFamily(
            family,
            &mut count,
            Some(names.as_mut_ptr()),
            &mut size,
            Some(PWSTR(buf.as_mut_ptr())),
        )
        .is_err()
        {
            return Vec::new();
        }
        names[..count as usize]
            .iter()
            .filter_map(|s| s.to_string().ok())
            .collect()
    }
}

fn registered() -> bool {
    package_family().is_some_and(|family| !packages(PCWSTR(family.as_ptr())).is_empty())
}

fn package_family() -> Option<[u16; 128]> {
    let id = PACKAGE_ID {
        name: PWSTR(w!("Bratan.Terminal").as_ptr().cast_mut()),
        publisher: PWSTR(w!("CN=Bratan").as_ptr().cast_mut()),
        ..Default::default()
    };
    let mut buf = [0u16; 128];
    let mut len = buf.len() as u32;
    unsafe {
        PackageFamilyNameFromId(&id, &mut len, Some(PWSTR(buf.as_mut_ptr())))
            .is_ok()
            .then_some(buf)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_matches_windows_package_names() {
        let family = package_family().expect("Windows could not derive Bratan's package family");
        let name = unsafe { PCWSTR(family.as_ptr()).to_string() }.unwrap();
        assert!(name.starts_with("Bratan.Terminal_"));
        eprintln!("family {name}, status {:?}", Status::read());
    }

    #[test]
    fn checks_windows_servicing_and_host_version() {
        assert!(!supported(19044, 6000));
        assert!(!supported(19045, 3030));
        assert!(supported(19045, 3031));
        assert!(supported(22000, 0));
        assert!(!host_version("Microsoft.WindowsTerminal_1.9.0.0_x64__test"));
        assert!(host_version("Microsoft.WindowsTerminal_1.24.0.0_x64__test"));
    }

    #[test]
    fn only_our_complete_pair_is_selected() {
        let host = format!("{{{HOST:?}}}");
        let ours = format!("{{{:?}}}", crate::handoff::CLASS).to_lowercase();
        assert_eq!(selection(&host, &ours), Status::Bratan);
        assert_eq!(selection(&host, ""), Status::Automatic);
        assert_eq!(
            selection(&host, "{00000000-0000-0000-0000-000000000000}"),
            Status::Automatic
        );
        assert_eq!(selection(&host, &host), Status::Other);
        assert_eq!(selection(&ours, &ours), Status::Other);
        assert_eq!(
            selection(&format!("{{{INBOX:?}}}"), &ours),
            Status::ConsoleHost
        );
    }
}
