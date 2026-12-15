#[path = "buildscript/in_checkout.rs"]
mod in_checkout;

#[path = "buildscript/runtime_registry.rs"]
mod runtime_registry;

#[path = "buildscript/matrix_desugar.rs"]
mod matrix_desugar;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let manifest_dir = in_checkout::manifest_dir();
    let Some(workspace_root) = in_checkout::checkout_root(&manifest_dir) else {
        println!("cargo:rerun-if-changed=build.rs");
        return Ok(());
    };
    let out_dir = manifest_dir.join("src/generated");
    std::fs::create_dir_all(&out_dir)?;

    runtime_registry::generate(&workspace_root, &out_dir)?;
    matrix_desugar::generate(&workspace_root, &out_dir);
    Ok(())
}
