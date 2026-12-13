#[path = "buildscript/in_checkout.rs"]
mod in_checkout;

fn main() {
    let manifest_dir = in_checkout::manifest_dir();
    let Some(root) = in_checkout::checkout_root(&manifest_dir) else {
        println!("cargo:rerun-if-changed=build.rs");
        return;
    };
    copy_in(&root.join("proofs/dialect-epochs.toml"), &manifest_dir.join("src/generated/dialect-epochs.toml"));
    copy_in(&root.join("runtime/rs/src/regex.rs"), &manifest_dir.join("src/generated/regex_rt.rs"));
}

fn copy_in(src: &std::path::Path, out: &std::path::Path) {
    println!("cargo:rerun-if-changed={}", src.display());
    let text = std::fs::read_to_string(src).unwrap_or_else(|e| panic!("{} is readable in a checkout: {e}", src.display()));
    if std::fs::read_to_string(out).ok().as_deref() != Some(text.as_str()) {
        std::fs::write(out, text).unwrap_or_else(|e| panic!("{} is writable: {e}", out.display()));
    }
}
