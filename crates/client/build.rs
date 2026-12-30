fn main() {
    build_handoff_proxy();
    for name in [
        "chevron-left",
        "chevron-right",
        "chevron-down",
        "chevron-up",
        "bell",
        "layers",
        "folder",
        "bot",
    ] {
        render_icon(name);
    }
    println!("cargo:rerun-if-changed=../../assets/icon/bratan.rc");
    println!("cargo:rerun-if-changed=../../assets/icon/bratan.manifest");
    println!("cargo:rustc-link-arg-bin=bratan=/MANIFEST:EMBED");
    println!(
        "cargo:rustc-link-arg-bin=bratan=/MANIFESTINPUT:{}",
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/icon/bratan.manifest")
            .display()
    );
    // Icon 1 (app): Explorer and the taskbar pick it from the exe; window.rs loads it for the window class.
    // Icon 2 (badge): the taskbar overlay notify.rs shows when an agent needs attention.
    println!("cargo:rerun-if-changed=../../assets/icon/bratan.ico");
    println!("cargo:rerun-if-changed=../../assets/icon/bratan-badge.ico");
    embed_resource::compile_for("../../assets/icon/bratan.rc", ["bratan"], version_macros())
        .manifest_optional()
        .unwrap();
}

// Use the same Windows SDK and compiler environment as the rest of the
// build. MIDL emits the NDR descriptions for system_handle parameters.
fn build_handoff_proxy() {
    let input = "ITerminalHandoff3.idl";
    println!("cargo:rerun-if-changed={input}");
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    let compiler = cc::Build::new().get_compiler();
    let path = compiler
        .get_envs()
        .find(|(k, _)| k.eq_ignore_ascii_case("PATH"))
        .map(|(_, v)| v.to_owned())
        .unwrap_or_else(|| std::env::var_os("PATH").unwrap());
    let midl = std::env::split_paths(&path)
        .map(|dir| dir.join("midl.exe"))
        .find(|p| p.is_file())
        .expect("Install the Windows SDK with MIDL");
    let status = std::process::Command::new(midl)
        .envs(compiler.get_envs())
        .args([
            "/nologo", "/env", "x64", "/target", "NT100", "/robust", "/out",
        ])
        .arg(&out)
        .arg(input)
        .status()
        .expect("run MIDL");
    assert!(status.success(), "generate the terminal handoff proxy");
    cc::Build::new()
        .include(&out)
        .warnings(false)
        .define("ENTRY_PREFIX", "Bratan")
        .file(out.join("ITerminalHandoff3_i.c"))
        .file(out.join("ITerminalHandoff3_p.c"))
        .file(out.join("dlldata.c"))
        .compile("bratan_handoff");
    println!("cargo:rustc-link-lib=rpcrt4");
    println!("cargo:rustc-link-lib=ole32");
    println!("cargo:rustc-link-lib=windowsapp");
    println!("cargo:rustc-link-lib=oleaut32");
    println!("cargo:rustc-link-lib=uuid");
}

// Rasterize the shared SVGs once, at double size for high-DPI screens. The client tints
// the alpha masks with the active theme using its existing chrome texture path.
fn render_icon(name: &str) {
    use resvg::{tiny_skia, usvg};

    let path = format!("../../assets/icons/{name}.svg");
    println!("cargo:rerun-if-changed={path}");
    let svg = std::fs::read(path).unwrap();
    let tree = usvg::Tree::from_data(&svg, &usvg::Options::default()).unwrap();
    let mut image = tiny_skia::Pixmap::new(48, 48).unwrap();
    let scale = 48.0 / tree.size().width().max(tree.size().height());
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut image.as_mut(),
    );
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    image.save_png(out.join(format!("{name}.png"))).unwrap();
}

/// The version block in bratan.rc, from Cargo.toml: `0,5,2,0` and `"0.5.2"`.
fn version_macros() -> [String; 2] {
    let v = std::env::var("CARGO_PKG_VERSION").unwrap();
    let num: Vec<&str> = v.split(['.', '-']).take(3).collect();
    [
        format!("BRATAN_VERSION_NUM={},0", num.join(",")),
        format!("BRATAN_VERSION_STR=\"{v}\""),
    ]
}
