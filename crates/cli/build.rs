fn main() {
    println!("cargo:rerun-if-changed=../../assets/icon/bratan.rc");
    // Same icon resources as the client, including the compatibility alias.
    println!("cargo:rerun-if-changed=../../assets/icon/bratan.ico");
    println!("cargo:rerun-if-changed=../../assets/icon/bratan-badge.ico");
    embed_resource::compile_for(
        "../../assets/icon/bratan.rc",
        ["bratan-cli", "wr"],
        version_macros(),
    )
    .manifest_optional()
    .unwrap();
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
