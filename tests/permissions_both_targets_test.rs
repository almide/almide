use std::path::Path;
use std::process::{Command, Output};

const READS_A_FILE: &str = "import fs\n\n\
    effect fn make() -> (String) -> String = (p) => fs.read_text(p) ?? \"\"\n\n\
    fn use_it(f: (String) -> String) -> String = f(\"notes.txt\")\n\n\
    effect fn main() -> Unit = {\n  let f = make()!\n  println(use_it(f))\n}\n";

fn project(dir: &Path, allow: &str) {
    std::fs::write(
        dir.join("almide.toml"),
        format!("[package]\nname = \"permtargets\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = [{allow}]\nfs = {{ read = [\"notes.txt\"] }}\n"),
    )
    .unwrap();
    std::fs::write(dir.join("main.almd"), READS_A_FILE).unwrap();
    std::fs::write(dir.join("notes.txt"), "noted").unwrap();
}

fn almide(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_almide")).args(args).current_dir(dir).output().expect("almide runs")
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).to_string()
}

fn violations(o: &Output) -> Vec<String> {
    stderr(o)
        .lines()
        .filter(|l| l.contains("capability violation") || l.contains("is not in [permissions].allow"))
        .map(str::to_string)
        .collect()
}

#[test]
fn a_disallowed_effect_is_refused_by_the_native_and_the_wasm_build_alike() {
    let td = tempfile::TempDir::new().unwrap();
    project(td.path(), "\"IO.stdout\"");
    let native = almide(td.path(), &["build", "main.almd", "-o", "app"]);
    let wasm = almide(td.path(), &["build", "main.almd", "--target", "wasm", "-o", "app.wasm"]);
    for (route, o) in [("build", &native), ("build --target wasm", &wasm)] {
        assert!(!o.status.success(), "`almide {route}` built a program that reads a file under allow = [\"IO.stdout\"]:\n{}", stderr(o));
        assert!(
            stderr(o).contains("error: capability violation") && stderr(o).contains("FS.read is not in [permissions].allow") && stderr(o).contains("path: main → "),
            "`almide {route}` should name the capability and the path from main:\n{}",
            stderr(o)
        );
    }
    assert!(!td.path().join("app.wasm").exists(), "the refused wasm build still wrote its module");
    assert_eq!(violations(&native), violations(&wasm), "the two targets must report the same violations");

    let run = almide(td.path(), &["run", "main.almd", "--target", "wasm"]);
    assert!(!run.status.success(), "`run --target wasm` ran the read:\n{}", stderr(&run));
    assert!(!String::from_utf8_lossy(&run.stdout).contains("noted"), "`run --target wasm` printed the file");
    assert_eq!(violations(&native), violations(&run));
}

#[test]
fn an_allowed_effect_builds_on_both_targets() {
    let td = tempfile::TempDir::new().unwrap();
    project(td.path(), "\"FS.read\", \"IO.stdout\"");
    let native = almide(td.path(), &["build", "main.almd", "-o", "app"]);
    assert!(native.status.success(), "native build refused an allowed program:\n{}", stderr(&native));
    let wasm = almide(td.path(), &["build", "main.almd", "--target", "wasm", "-o", "app.wasm"]);
    assert!(wasm.status.success(), "wasm build refused an allowed program:\n{}", stderr(&wasm));
    assert!(td.path().join("app.wasm").exists(), "the wasm build wrote no module");
}

#[test]
fn a_timeout_is_a_use_of_time_on_both_targets() {
    let td = tempfile::TempDir::new().unwrap();
    std::fs::write(td.path().join("main.almd"), "effect fn main() -> Unit = println(\"${fan.timeout(duration.s(60)) { 40 + 2 } ?? -1}\")\n").unwrap();
    let manifest = |allow: &str| {
        let text = format!("[package]\nname = \"timed\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = [{allow}]\n");
        std::fs::write(td.path().join("almide.toml"), text).unwrap();
    };
    for route in [&["run", "main.almd"][..], &["run", "main.almd", "--target", "wasm"]] {
        manifest("\"IO.stdout\"");
        let refused = almide(td.path(), route);
        assert!(!refused.status.success(), "{route:?}");
        assert!(stderr(&refused).contains("Time is not in [permissions].allow") && stderr(&refused).contains("path: main → fan.timeout"), "{route:?}\n{}", stderr(&refused));
        manifest("\"IO.stdout\", \"Time\"");
        let ran = almide(td.path(), route);
        assert_eq!(String::from_utf8_lossy(&ran.stdout), "42\n", "{route:?}\n{}", stderr(&ran));
    }
}
