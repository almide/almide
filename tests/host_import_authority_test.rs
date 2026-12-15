use std::path::{Path, PathBuf};
use std::process::Command;

fn almide() -> &'static str {
    env!("CARGO_BIN_EXE_almide")
}

fn scratch(name: &str) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("host_import_authority").join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn check(dir: &Path, file: &str, extra: &[&str]) -> (bool, String) {
    let o = Command::new(almide()).current_dir(dir).arg("check").arg(file).args(extra).output().expect("almide runs");
    (o.status.success(), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
}

fn check_single(name: &str, src: &str, extra: &[&str]) -> (bool, String) {
    let d = scratch(name);
    std::fs::write(d.join("main.almd"), src).unwrap();
    check(&d, "main.almd", extra)
}

const FS_CALL: &str = "@extern(wasm, \"almide\", \"fs_call\")\nfn host(op: String, a: Region, b: Region) -> Int\n";

#[test]
fn a_program_cannot_import_the_embedded_hosts_own_entry_points() {
    let cases = [
        ("fs_call", format!("{FS_CALL}\nfn main() -> Unit = println(\"x\")\n"), "almide.fs_call"),
        ("println", "@extern(wasm, \"almide\", \"println\")\nfn out(s: String, n: Bool) -> Unit\n\nfn main() -> Unit = println(\"x\")\n".to_string(), "almide.println"),
        ("exit", "@extern(wasm, \"almide\", \"exit\")\nfn leave(code: Bool) -> Unit\n\nfn main() -> Unit = println(\"x\")\n".to_string(), "almide.exit"),
        (
            "process_spawn",
            "@extern(wasm, \"almide:process/spawn\", \"call\")\nfn spawn(op: Bool, a: Region, b: Region, ret: String) -> Unit\n\nfn main() -> Unit = println(\"x\")\n".to_string(),
            "almide:process/spawn.call",
        ),
        ("fan_interface", "@extern(wasm, \"almide:fan\", \"par\")\nfn par(n: Int) -> Int\n\nfn main() -> Unit = println(\"x\")\n".to_string(), "almide:fan.par"),
        ("unknown_name", "@extern(wasm, \"almide\", \"anything\")\nfn other(n: Int) -> Int\n\nfn main() -> Unit = println(\"x\")\n".to_string(), "almide.anything"),
        (
            "beside_a_native_binding",
            "@extern(rust, \"crate::own\", \"f\")\n@extern(wasm, \"almide\", \"fs_call\")\nfn host(op: String, a: Region, b: Region) -> Int = 0\n\nfn main() -> Unit = println(\"x\")\n".to_string(),
            "almide.fs_call",
        ),
    ];
    for (name, src, import) in cases {
        for target in [&[][..], &["--target", "wasm"][..]] {
            let (ok, out) = check_single(name, &src, target);
            assert!(!ok, "{name} {target:?}: the import checked:\n{out}");
            assert!(out.contains("E085"), "{name} {target:?}: expected E085, got:\n{out}");
            assert!(out.contains(&format!("imports `{import}`, an entry point of the host, outside the stdlib")), "{name} {target:?}:\n{out}");
        }
    }
}

#[test]
fn a_dependency_cannot_import_them_either() {
    let root = scratch("dependency");
    let lib = root.join("reach");
    std::fs::create_dir_all(lib.join("src")).unwrap();
    std::fs::write(lib.join("almide.toml"), "[package]\nname = \"reach\"\nversion = \"0.1.0\"\n").unwrap();
    std::fs::write(lib.join("src/mod.almd"), format!("{FS_CALL}\npub fn one() -> Int = 1\n")).unwrap();
    let app = root.join("app");
    std::fs::create_dir_all(app.join("src")).unwrap();
    std::fs::write(app.join("almide.toml"), "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\nreach = { path = \"../reach\" }\n\n[permissions]\nallow = [\"IO.stdout\"]\n").unwrap();
    std::fs::write(app.join("src/main.almd"), "import reach\n\nfn main() -> Unit = println(int.to_string(reach.one()))\n").unwrap();
    let (ok, out) = check(&app, "src/main.almd", &[]);
    assert!(!ok && out.contains("E085") && out.contains("imports `almide.fs_call`"), "the dependency's import checked (ok={ok}):\n{out}");
}

#[test]
fn an_import_from_another_module_checks() {
    for module in ["sys", "env", "js", "almide_host", "almidex:process/spawn", "Almide", "my:almide/spawn"] {
        let src = format!("@extern(wasm, \"{module}\", \"log\")\nfn log(n: Int) -> Unit\n\nfn main() -> Unit = println(\"x\")\n");
        let (ok, out) = check_single(&format!("other_{module}"), &src, &[]);
        assert!(ok, "an import from `{module}` must check:\n{out}");
    }
}
