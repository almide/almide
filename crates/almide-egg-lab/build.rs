#[path = "buildscript/in_checkout.rs"]
mod in_checkout;

#[path = "buildscript/egg_rules.rs"]
mod egg_rules;

fn main() {
    let manifest_dir = in_checkout::manifest_dir();
    let Some(workspace_root) = in_checkout::checkout_root(&manifest_dir) else {
        println!("cargo:rerun-if-changed=build.rs");
        return;
    };
    egg_rules::generate(&workspace_root, &manifest_dir.join("src/generated"));
}
