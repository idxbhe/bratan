//! The profile list a window offers (wt-profiles spec §3): Windows Terminal's profiles when its
//! settings could be read, else the detected shells; then the config's `profile` and `profile-*` lines.
use bratan_config::wt::WtSettings;
use bratan_config::{Config, ProfileExtra, font_list, font_size, opacity, padding};
use bratan_server::profile::{Profile, ShellKind, from_config, split_command};

pub struct Merged {
    pub profiles: Vec<Profile>,
    pub default: Option<String>,
    /// Problems worth a log line: WT settings that did not parse, `profile-*` lines naming no profile.
    pub warnings: Vec<String>,
}

/// A profile's opacity as Windows Terminal sets it. Ignored while the config sets
/// `background-opacity` itself, so turning the global opacity back to 1 is not undone by WT's
/// `defaults`; a `profile-opacity` line applied afterwards still wins.
fn wt_opacity(o: Option<f32>, c: &Config) -> Option<f32> {
    if c.background_opacity_set { None } else { o }
}

/// A profile's colour scheme as Windows Terminal sets it. Ignored while the config sets colours
/// itself (a `theme`, or `background`/`foreground`/`palette` lines), so choosing a theme in Bratan
/// is not undone by WT's `defaults`; a `profile-theme` line applied afterwards still wins.
fn wt_scheme(s: Option<String>, c: &Config) -> Option<String> {
    if c.colors_set { None } else { s }
}

/// A profile's font family as Windows Terminal sets it. Ignored while the config sets
/// `font-family` itself; a `profile-font` line applied afterwards still wins.
fn wt_font<T>(f: Option<T>, c: &Config) -> Option<T> {
    if c.font_family_set { None } else { f }
}

/// A profile's font size as Windows Terminal sets it. Ignored while the config sets `font-size`
/// itself; a `profile-font-size` line applied afterwards still wins.
fn wt_font_size(s: Option<f32>, c: &Config) -> Option<f32> {
    if c.font_size_set { None } else { s }
}

/// WT's profiles replace detection (WT already lists the same shells under its own names, so both
/// would show each WSL distro twice); `detected` runs only without them.
pub fn merge(
    wt: Option<&Result<WtSettings, String>>,
    detected: impl FnOnce() -> Vec<Profile>,
    config: &Config,
) -> Merged {
    let mut warnings = Vec::new();
    let mut detected = Some(detected);
    let mut detect = || detected.take().map_or_else(Vec::new, |f| f());
    let wt = wt.filter(|_| config.windows_terminal_profiles);
    let (mut profiles, wt_default) = match wt {
        Some(Ok(s)) => {
            let ps = s
                .profiles
                .iter()
                .map(|p| Profile {
                    dir: p.dir.clone(),
                    icon: p.icon.clone(),
                    scheme: wt_scheme(p.scheme.clone(), config),
                    font: wt_font(p.font.clone(), config),
                    font_size: wt_font_size(p.font_size, config),
                    padding: p.padding,
                    opacity: wt_opacity(p.opacity, config),
                    ..from_config(&p.name, &p.command)
                })
                .collect();
            (ps, s.default.clone())
        }
        Some(Err(e)) => {
            warnings.push(format!("Windows Terminal profiles not loaded: {e}"));
            (
                if config.profile_detect {
                    detect()
                } else {
                    Vec::new()
                },
                None,
            )
        }
        None => (
            if config.profile_detect {
                detect()
            } else {
                Vec::new()
            },
            None,
        ),
    };
    for (name, cmd) in &config.profiles {
        let p = from_config(name, cmd);
        match profiles
            .iter()
            .position(|q| q.name.eq_ignore_ascii_case(name))
        {
            Some(i) => profiles[i] = p,
            None => profiles.push(p),
        }
    }
    if profiles.is_empty() {
        // Even fallback detection must receive profile-icon and the other overrides.
        profiles = detect();
    }
    for (name, kind, value) in &config.profile_extras {
        let Some(p) = profiles
            .iter_mut()
            .find(|p| p.name.eq_ignore_ascii_case(name))
        else {
            let key = match kind {
                ProfileExtra::Dir => "profile-dir",
                ProfileExtra::Theme => "profile-theme",
                ProfileExtra::Icon => "profile-icon",
                ProfileExtra::Font => "profile-font",
                ProfileExtra::FontSize => "profile-font-size",
                ProfileExtra::Padding => "profile-padding",
                ProfileExtra::Opacity => "profile-opacity",
            };
            warnings.push(format!("{key} names `{name}`, which is not a profile"));
            continue;
        };
        // keys.rs already rejected values that do not parse, so a `None` here is ignored.
        match kind {
            ProfileExtra::Dir => p.dir = Some(value.clone()),
            ProfileExtra::Theme => p.scheme = Some(value.clone()),
            ProfileExtra::Icon => p.icon = Some(value.clone()),
            ProfileExtra::Font => p.font = font_list(value).or(p.font.take()),
            ProfileExtra::FontSize => p.font_size = font_size(value).or(p.font_size),
            ProfileExtra::Padding => p.padding = padding(value).or(p.padding),
            ProfileExtra::Opacity => p.opacity = opacity(value).or(p.opacity),
        }
    }
    Merged {
        profiles,
        default: config.default_profile.clone().or(wt_default),
        warnings,
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum BuiltinIcon {
    AlmaLinux,
    Alpine,
    Arch,
    CentOs,
    Cmd,
    Cygwin,
    Debian,
    Docker,
    GitBash,
    Kali,
    Kubuntu,
    Linux,
    LinuxMint,
    NixOs,
    OpenSuse,
    PowerShell7,
    RaspberryPi,
    RedHat,
    Ssh,
    Ubuntu,
    WindowsPowerShell,
}

/// The launch target is more reliable than a user-editable display name. Explicit
/// icons are handled separately so a failed PNG can still use this selection.
pub fn builtin_icon(profile: &Profile) -> Option<BuiltinIcon> {
    use BuiltinIcon::*;
    let name = profile.name.trim().to_ascii_lowercase();
    match &profile.kind {
        ShellKind::Cmd => return Some(Cmd),
        ShellKind::WindowsPowerShell => return Some(WindowsPowerShell),
        ShellKind::Pwsh => return Some(PowerShell7),
        ShellKind::Wsl { distro } => {
            return distro_icon(&distro.to_ascii_lowercase())
                .or_else(|| distro_icon(&name))
                .or(Some(Linux));
        }
        _ => {}
    }
    let path = split_command(&profile.command).0.to_ascii_lowercase();
    let exe = path.rsplit(['\\', '/']).next().unwrap_or_default();
    let exe = exe.strip_suffix(".exe").unwrap_or(exe);
    match exe {
        "ssh" | "ssh2" | "plink" => return Some(Ssh),
        "git-bash" => return Some(GitBash),
        "docker" => return Some(Docker),
        "bash" | "sh" | "mintty" => {
            for part in path.split(['\\', '/']) {
                match part {
                    "git" | "git-for-windows" => return Some(GitBash),
                    "cygwin" | "cygwin64" => return Some(Cygwin),
                    _ => {}
                }
            }
        }
        _ => {}
    }
    // Distribution launchers such as ubuntu2404.exe also work without wsl.exe.
    if let Some(icon) = distro_icon(exe) {
        return Some(icon);
    }
    match name.as_str() {
        "cmd" | "command prompt" => Some(Cmd),
        "windows powershell" | "powershell" => Some(WindowsPowerShell),
        "pwsh" | "powershell core" | "powershell 7" | "powershell7" => Some(PowerShell7),
        "git bash" | "git-bash" | "gitbash" => Some(GitBash),
        "cygwin" => Some(Cygwin),
        "ssh" | "openssh" => Some(Ssh),
        "docker" => Some(Docker),
        "wsl" | "linux" => Some(Linux),
        _ if name.starts_with("ssh ") || name.starts_with("ssh:") => Some(Ssh),
        _ => distro_icon(&name),
    }
}

/// Match distro names with versions, including WT's "WSL: Ubuntu-24.04".
fn distro_icon(name: &str) -> Option<BuiltinIcon> {
    use BuiltinIcon::*;
    let name = name
        .strip_prefix("wsl")
        .unwrap_or(name)
        .trim_start_matches([' ', ':', '-']);
    let mut words = name
        .split(|c: char| !c.is_ascii_alphabetic())
        .filter(|s| !s.is_empty());
    match words.next()? {
        "almalinux" | "alma" => Some(AlmaLinux),
        "alpine" | "alpinelinux" => Some(Alpine),
        "arch" | "archlinux" => Some(Arch),
        "centos" => Some(CentOs),
        "debian" => Some(Debian),
        "kali" => Some(Kali),
        "kubuntu" => Some(Kubuntu),
        "linuxmint" | "mint" => Some(LinuxMint),
        "linux" if words.next() == Some("mint") => Some(LinuxMint),
        "nixos" => Some(NixOs),
        "opensuse" | "suse" | "sles" => Some(OpenSuse),
        "raspbian" | "raspberrypi" | "raspberry" => Some(RaspberryPi),
        "redhat" | "rhel" => Some(RedHat),
        "red" if words.next() == Some("hat") => Some(RedHat),
        "ubuntu" => Some(Ubuntu),
        _ => None,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Appearance {
    pub families: Vec<String>,
    pub size_pt: f32,
    pub pad: (u16, u16),
    pub opacity: f32,
    /// The profile names fonts but none is installed, so only the window's families are used.
    pub fell_back: bool,
}

/// `p`'s appearance over the global config, plus a zoom delta; size clamped 4–72. `installed` says
/// whether a family exists; when none of the profile's does, the window families are used.
pub fn appearance(
    p: Option<&Profile>,
    c: &Config,
    zoom: f32,
    installed: &dyn Fn(&str) -> bool,
) -> Appearance {
    let named = p.and_then(|p| p.font.as_ref());
    let own = named.filter(|f| f.iter().any(|f| installed(f)));
    let mut families: Vec<String> = own.into_iter().flatten().cloned().collect();
    for f in &c.font_family {
        if !families.iter().any(|g| g.eq_ignore_ascii_case(f)) {
            families.push(f.clone());
        }
    }
    Appearance {
        families,
        size_pt: crate::app::clamp_font_size(
            p.and_then(|p| p.font_size).unwrap_or(c.font_size) + zoom,
        ),
        pad: p
            .and_then(|p| p.padding)
            .unwrap_or((c.window_padding_x, c.window_padding_y)),
        opacity: p.and_then(|p| p.opacity).unwrap_or(c.background_opacity),
        fell_back: named.is_some() && own.is_none(),
    }
}
