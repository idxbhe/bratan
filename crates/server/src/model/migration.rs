//! Import a saved session only after the new server has claimed its own pipe.
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::Path;

use super::Model;
use crate::session::layout_path_in;

impl Model {
    pub(crate) fn import_wraith(local: &Path, elevated: bool) -> io::Result<()> {
        let layout = layout_path_in(local, elevated);
        // Pane IDs are local to one layout. Never merge two sets of snapshots.
        if layout.try_exists()? {
            return Ok(());
        }
        let mut old = local.join("wraith");
        if elevated {
            old.push("admin");
        }
        let source = old.join("layout.json");
        if !source.is_file() {
            return Ok(());
        }
        let mut model = Self::from_json(&fs::read_to_string(source)?)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        let dir = layout.parent().unwrap();
        let history = dir.join("scrollback");
        if history.try_exists()? && fs::read_dir(&history)?.next().is_some() {
            return Ok(());
        }
        fs::create_dir_all(dir)?;
        let mut created = Vec::new();
        let result = (|| {
            let mut scripts_ready = false;
            for pane in &mut model.panes {
                if let Some(command) = rebind_scripts(&pane.cmdline) {
                    if !scripts_ready {
                        crate::shell::ensure_scripts_in(&local.join("bratan/shell-integration"))?;
                        scripts_ready = true;
                    }
                    pane.cmdline = command;
                }
                let name = format!("{}.snap", pane.id);
                let from = old.join("scrollback").join(&name);
                if from.try_exists()? {
                    fs::create_dir_all(&history)?;
                    let to = history.join(name);
                    let mut out = File::create_new(&to)?;
                    created.push(to);
                    io::copy(&mut File::open(from)?, &mut out)?;
                }
            }
            // Publish the layout last. A failed import leaves the originals intact.
            let mut out = File::create_new(&layout)?;
            created.push(layout.clone());
            out.write_all(model.to_json().as_bytes())
        })();
        if result.is_err() {
            for path in created {
                let _ = fs::remove_file(path);
            }
        }
        result
    }
}

/// Only change the versioned integration paths produced by profile::spawn_command.
/// The user's working directory, profile names and custom commands stay literal.
fn rebind_scripts(command: &str) -> Option<String> {
    use std::sync::LazyLock;
    static PATH: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"([\\/])wraith[\\/]shell-integration[\\/]v[\d.]+[\\/](integration\.ps1|integration\.bash|zsh)").unwrap()
    });
    if !(command.contains(" -NoExit -Command \". '") || command.contains(" --rcfile "))
        || !PATH.is_match(command)
    {
        return None;
    }
    let replacement = concat!(
        "${1}bratan${1}shell-integration${1}v",
        env!("CARGO_PKG_VERSION"),
        "${1}${2}"
    );
    Some(
        PATH.replace_all(command, replacement)
            .replace("WRAITH_ORIG_ZDOTDIR=", "BRATAN_ORIG_ZDOTDIR="),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn integration_paths_follow_the_current_build() {
        let version = env!("CARGO_PKG_VERSION");
        let pwsh = r#"pwsh -NoExit -Command ". 'C:\Local\wraith\shell-integration\v0.4.0\integration.ps1'""#;
        assert_eq!(
            rebind_scripts(pwsh).unwrap(),
            pwsh.replace("wraith", "bratan").replace("0.4.0", version)
        );
        let bash = r#"bash --rcfile "C:/Local/wraith/shell-integration/v0.4.0/integration.bash""#;
        assert_eq!(
            rebind_scripts(bash).unwrap(),
            bash.replace("wraith", "bratan").replace("0.4.0", version)
        );
        let wsl = "wsl -e sh -c \"exec bash --rcfile '/mnt/c/wraith/shell-integration/v1.0.0/integration.bash'; WRAITH_ORIG_ZDOTDIR=$HOME ZDOTDIR='/mnt/c/wraith/shell-integration/v1.0.0/zsh'\"";
        assert_eq!(
            rebind_scripts(wsl).unwrap(),
            wsl.replace("wraith", "bratan")
                .replace("WRAITH", "BRATAN")
                .replace("1.0.0", version)
        );
        assert!(
            rebind_scripts(r"cmd /k echo C:\wraith\shell-integration\v1\integration.ps1").is_none()
        );
    }

    #[test]
    fn normal_and_elevated_sessions_are_independent_and_only_import_once() {
        let root = std::env::temp_dir().join(format!("bratan-migrate-{}", std::process::id()));
        let old = root.join("wraith");
        fs::create_dir_all(old.join("admin")).unwrap();
        let json = Model::new().to_json();
        for dir in [old.clone(), old.join("admin")] {
            fs::write(dir.join("layout.json"), &json).unwrap();
        }
        let normal = layout_path_in(&root, false);
        let admin = layout_path_in(&root, true);
        Model::import_wraith(&root, false).unwrap();
        assert_eq!(fs::read_to_string(&normal).unwrap(), json);
        assert!(!admin.exists());
        fs::write(&normal, b"current").unwrap();
        Model::import_wraith(&root, true).unwrap();
        Model::import_wraith(&root, false).unwrap();
        assert_eq!(fs::read_to_string(&normal).unwrap(), "current");
        assert_eq!(fs::read_to_string(admin).unwrap(), json);
        assert_eq!(fs::read_to_string(old.join("layout.json")).unwrap(), json);
        fs::remove_dir_all(root).unwrap();
    }
}
