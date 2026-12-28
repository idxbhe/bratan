fn main() {
    for name in [
        "chevron-left",
        "chevron-right",
        "chevron-down",
        "chevron-up",
        "bell",
    ] {
        render_icon(name);
    }
    println!("cargo:rerun-if-changed=../../assets/icon/bratan.rc");
    // Icon 1 (app): Explorer and the taskbar pick it from the exe; window.rs loads it for the window class.
    // Icon 2 (badge): the taskbar overlay notify.rs shows when an agent needs attention.
    println!("cargo:rerun-if-changed=../../assets/icon/bratan.ico");
    println!("cargo:rerun-if-changed=../../assets/icon/bratan-badge.ico");
    embed_resource::compile_for("../../assets/icon/bratan.rc", ["bratan"], version_macros())
        .manifest_optional()
        .unwrap();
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
