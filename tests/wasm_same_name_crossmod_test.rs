use std::path::Path;
use std::process::Command;

fn almide_bin() -> String {
    if let Ok(bin) = std::env::var("ALMIDE_BIN") {
        return bin;
    }
    let release = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/release/almide");
    if release.exists() {
        return release.to_str().unwrap().to_string();
    }
    let debug = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/debug/almide");
    if debug.exists() {
        return debug.to_str().unwrap().to_string();
    }
    "almide".to_string()
}

fn tools_available() -> bool {
    if Command::new(almide_bin()).arg("--version").output().is_err() {
        return false;
    }
    Command::new("wasmtime").arg("--version").output().is_ok()
}

const MOD_ALMD: &str = r#"fn route(a: Int, b: Int) -> Int = a + b
fn route_line(x: Int) -> Int = route(x, 100)
"#;

const BRIDGE_ALMD: &str = r#"import self as m
import float
import int
@export(wasm, "route")
fn route() -> Float = float.from(m.route_line(5))
effect fn main() -> Unit = {
  let _ = route()
  ()
}
"#;

#[test]
fn same_bare_fn_name_across_main_and_module_resolves_locally() {
    if !tools_available() {
        eprintln!("skipping: almide or wasmtime unavailable");
        return;
    }
    let dir = std::env::temp_dir().join(format!("almide-692-gate-{}", std::process::id()));
    let src = dir.join("src");
    std::fs::create_dir_all(&src).expect("mk temp dirs");
    std::fs::write(
        dir.join("almide.toml"),
        "[package]\nname = \"i692\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    std::fs::write(src.join("mod.almd"), MOD_ALMD).unwrap();
    std::fs::write(src.join("bridge.almd"), BRIDGE_ALMD).unwrap();
    let wasm = dir.join("bridge.wasm");

    let build = Command::new(almide_bin())
        .current_dir(&dir)
        .args([
            "build",
            "src/bridge.almd",
            "--target",
            "wasm",
            "-o",
            wasm.to_str().unwrap(),
        ])
        .output()
        .expect("spawn almide build");
    assert!(
        build.status.success(),
        "wasm build failed on a check-green same-bare-name package (#692 class):\n{}",
        String::from_utf8_lossy(&build.stderr)
    );

    let run = Command::new("wasmtime")
        .args(["--invoke", "route", wasm.to_str().unwrap()])
        .output()
        .expect("spawn wasmtime");
    assert!(
        run.status.success(),
        "invoking export trapped:\n{}",
        String::from_utf8_lossy(&run.stderr)
    );
    let out = String::from_utf8_lossy(&run.stdout);
    assert!(
        out.trim().ends_with("105"),
        "expected 105 from the module-local route(5, 100), got: {out}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}
