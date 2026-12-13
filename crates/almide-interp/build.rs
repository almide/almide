#[path = "buildscript/in_checkout.rs"]
mod in_checkout;

fn main() {
    let manifest_dir = in_checkout::manifest_dir();
    let Some(root) = in_checkout::checkout_root(&manifest_dir) else {
        println!("cargo:rerun-if-changed=build.rs");
        return;
    };
    let src = root.join("runtime/rs/src");
    let dest = manifest_dir.join("src/generated/libm");
    let mut files: Vec<std::path::PathBuf> = std::fs::read_dir(&src)
        .unwrap_or_else(|e| panic!("read {}: {e}", src.display()))
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            name.starts_with("libm") && name.ends_with(".rs")
        })
        .collect();
    files.sort();
    assert!(
        files.iter().any(|p| p.ends_with("libm.rs")),
        "{} has no libm.rs — the interp's transcendental floor moved; point build.rs at it",
        src.display()
    );
    for path in &files {
        println!("cargo:rerun-if-changed={}", path.display());
        let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
        in_checkout::write_if_changed(&dest.join(path.file_name().expect("file name")), &text);
    }
}
