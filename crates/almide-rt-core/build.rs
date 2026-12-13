#[path = "buildscript/in_checkout.rs"]
mod in_checkout;

const SHARED: &[&str] = &["err_text.rs", "fs_read_bounded.rs"];

fn main() {
    let manifest_dir = in_checkout::manifest_dir();
    let Some(root) = in_checkout::checkout_root(&manifest_dir) else {
        println!("cargo:rerun-if-changed=build.rs");
        return;
    };
    let src = root.join("crates/almide-base/src");
    let dest = manifest_dir.join("src/generated");
    for name in SHARED {
        let path = src.join(name);
        println!("cargo:rerun-if-changed={}", path.display());
        let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
        in_checkout::write_if_changed(&dest.join(name), &text);
    }
}
