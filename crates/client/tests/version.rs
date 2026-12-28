#![cfg(windows)]
//! The exe carries its version: the installer's "Apps & features" entry and crash reports read it.
#[test]
fn exe_reports_the_crate_version() {
    let exe = env!("CARGO_BIN_EXE_bratan");
    let out = std::process::Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-Command",
            &format!("$v = (Get-Item '{exe}').VersionInfo; $v.ProductName; $v.ProductVersion"),
        ])
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .collect::<Vec<_>>(),
        ["Bratan", env!("CARGO_PKG_VERSION")]
    );
}
