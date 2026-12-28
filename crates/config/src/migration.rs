//! First use of Bratan's config. Profiles live in the config and its includes,
//! which can have arbitrary names relative to the including file.
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::Path;

/// Run before loading or editing the default config, including from the CLI.
pub fn settings() -> io::Result<()> {
    let Some(base) = std::env::var_os("APPDATA") else {
        return Ok(());
    };
    let old = Path::new(&base).join("wraith");
    let new = Path::new(&base).join("bratan");
    if !old.is_dir() || linked(&old)? {
        return Ok(());
    }
    fs::create_dir_all(&new)?;
    if linked(&new)? {
        return Ok(());
    }
    // Multiple windows and the CLI may start together. A completed marker also
    // prevents intentionally deleted settings from reappearing on the next run.
    let mut marker = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(new.join(".wraith-settings"))?;
    marker.lock()?;
    if marker.metadata()?.len() == 0 {
        copy_tree(&old, &new, true)?;
        marker.write_all(b"1")?;
    }
    Ok(())
}

/// Window placement is shared by elevated and normal windows.
pub fn window_state() -> io::Result<()> {
    if let Some(base) = std::env::var_os("LOCALAPPDATA") {
        let old = Path::new(&base).join("wraith");
        let new = Path::new(&base).join("bratan");
        let state = old.join("window-state");
        if state.is_file() && !linked(&old)? && !linked(&state)? {
            fs::create_dir_all(&new)?;
            if !linked(&new)? {
                copy_missing(&state, &new.join("window-state"))?;
            }
        }
    }
    Ok(())
}

fn linked(path: &Path) -> io::Result<bool> {
    let meta = fs::symlink_metadata(path)?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // FILE_ATTRIBUTE_REPARSE_POINT covers directory junctions as well as symlinks.
        Ok(meta.file_attributes() & 0x400 != 0)
    }
    #[cfg(not(windows))]
    Ok(meta.is_symlink())
}

fn copy_tree(old: &Path, new: &Path, root: bool) -> io::Result<()> {
    for entry in fs::read_dir(old)? {
        let entry = entry?;
        let name = entry.file_name();
        // APPDATA and LOCALAPPDATA can point to the same folder. Session files
        // belong to the server and must never be imported as settings.
        if root
            && matches!(
                name.to_string_lossy().to_ascii_lowercase().as_str(),
                "admin"
                    | "layout.json"
                    | "layout.json.tmp"
                    | "layout.json.bad"
                    | "scrollback"
                    | "window-state"
                    | "logs"
                    | "shell-integration"
                    | ".wraith-settings"
            )
        {
            continue;
        }
        let from = entry.path();
        let to = new.join(name);
        if linked(&from)? || (to.try_exists()? && linked(&to)?) {
            continue;
        }
        let kind = entry.file_type()?;
        if kind.is_dir() {
            if to.try_exists()? && !to.is_dir() {
                continue;
            }
            fs::create_dir_all(&to)?;
            copy_tree(&from, &to, false)?;
        } else if kind.is_file() && !to.try_exists()? {
            copy_missing(&from, &to)?;
        }
    }
    Ok(())
}

fn copy_missing(from: &Path, to: &Path) -> io::Result<()> {
    let mut src = File::open(from)?;
    let mut dst = match File::create_new(to) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => return Ok(()),
        Err(e) => return Err(e),
    };
    if let Err(e) = io::copy(&mut src, &mut dst) {
        drop(dst);
        let _ = fs::remove_file(to);
        return Err(e);
    }
    Ok(())
}
