use std::path::Path;
use std::process::{Command, Output};

const SECRET: &str = "secret-routes";

fn project(root: &Path, allow: &str) {
    std::fs::create_dir_all(root.join("proj/src")).unwrap();
    std::fs::create_dir_all(root.join("elsewhere")).unwrap();
    std::fs::write(
        root.join("proj/almide.toml"),
        format!("[package]\nname = \"routes\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = [{allow}]\nfs = {{ read = [\"*\"] }}\n"),
    )
    .unwrap();
    std::fs::write(root.join("proj/s.txt"), SECRET).unwrap();
    std::fs::write(root.join("elsewhere/s.txt"), SECRET).unwrap();
    std::fs::write(root.join("proj/src/helper.almd"), "import fs\neffect fn read() -> String = fs.read_text(\"s.txt\")!\n").unwrap();
    std::fs::write(root.join("proj/src/main.almd"), "import helper\neffect fn main() -> Unit = println(helper.read()!)\n").unwrap();
    std::fs::write(
        root.join("proj/src/reads_test.almd"),
        "import fs\ntest \"reads\" {\n  assert_eq(fs.read_text(\"s.txt\") ?? \"none\", \"none\")\n}\n",
    )
    .unwrap();
}

fn almide(dir: &Path, args: &[&str]) -> Output {
    let bin = std::env::var("ALMIDE_CONTROL_BIN").unwrap_or_else(|_| env!("CARGO_BIN_EXE_almide").to_string());
    Command::new(bin).args(args).current_dir(dir).output().expect("almide runs")
}

fn text(o: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
}

fn routes(root: &Path) -> Vec<(std::path::PathBuf, Vec<&'static str>)> {
    let proj = root.join("proj");
    let elsewhere = root.join("elsewhere");
    vec![
        (elsewhere.clone(), vec!["check", "../proj/src/main.almd"]),
        (elsewhere.clone(), vec!["run", "../proj/src/main.almd"]),
        (elsewhere.clone(), vec!["run", "../proj/src/main.almd", "--target", "wasm"]),
        (elsewhere, vec!["../proj/src/main.almd", "--target", "rust"]),
        (proj.clone(), vec!["check", "src/main.almd"]),
        (proj.clone(), vec!["check", "src/main.almd", "--json"]),
        (proj.clone(), vec!["check", "src/main.almd", "--effects"]),
        (proj.clone(), vec!["test", "src/reads_test.almd"]),
        (proj, vec!["test", "src/reads_test.almd", "--target", "wasm"]),
    ]
}

#[test]
fn every_route_applies_the_entry_files_permissions() {
    let td = tempfile::TempDir::new().unwrap();
    project(td.path(), "\"IO\", \"Abort\"");
    for (dir, args) in routes(td.path()) {
        let o = almide(&dir, &args);
        let t = text(&o);
        assert!(!o.status.success(), "`almide {}` accepted a file read under allow = [\"IO\", \"Abort\"]:\n{t}", args.join(" "));
        assert!(t.contains("FS.read is not in [permissions].allow"), "`almide {}` did not name FS.read:\n{t}", args.join(" "));
        assert!(!t.contains(SECRET), "`almide {}` read the file:\n{t}", args.join(" "));
    }
}

#[test]
fn granting_fs_admits_every_route() {
    let td = tempfile::TempDir::new().unwrap();
    project(td.path(), "\"FS.read\", \"IO.stdout\"");
    for (dir, args) in routes(td.path()) {
        let o = almide(&dir, &args);
        let t = text(&o);
        assert!(!t.contains("is not in [permissions].allow"), "`almide {}` refused a granted read:\n{t}", args.join(" "));
        if args[0] == "test" {
            assert!(t.contains(SECRET), "`almide {}` did not run the read:\n{t}", args.join(" "));
        } else {
            assert!(o.status.success(), "`almide {}`:\n{t}", args.join(" "));
        }
    }
}

#[test]
fn a_manifest_that_does_not_parse_refuses_every_route() {
    let cases = [
        ("hyphen", "[package]\nname = \"my-app\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = [\"IO\"]\n"),
        ("native", "[package]\nname = \"p\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = [\"IO\"]\nnative = \"x\"\n"),
        ("dup", "[package]\nname = \"p\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = [\"IO\"]\nallow = [\"IO\"]\n"),
    ];
    for (tag, manifest) in cases {
        let td = tempfile::TempDir::new().unwrap();
        let p = td.path().join("p");
        std::fs::create_dir_all(p.join("src")).unwrap();
        std::fs::write(p.join("almide.toml"), manifest).unwrap();
        std::fs::write(p.join("s.txt"), SECRET).unwrap();
        std::fs::write(p.join("src/main.almd"), "import fs\neffect fn main() -> Unit = println(fs.read_text(\"p/s.txt\")!)\n").unwrap();
        for args in [vec!["check", "p/src/main.almd"], vec!["run", "p/src/main.almd"], vec!["run", "p/src/main.almd", "--target", "wasm"]] {
            let o = almide(td.path(), &args);
            let t = text(&o);
            assert_eq!(o.status.code(), Some(1), "[{tag}] `almide {}` ignored a manifest that does not parse:\n{t}", args.join(" "));
            assert!(t.contains("almide.toml"), "[{tag}] `almide {}` did not name the manifest:\n{t}", args.join(" "));
            assert!(!t.contains(SECRET), "[{tag}] `almide {}` read the file:\n{t}", args.join(" "));
        }
    }
}

#[test]
fn a_place_holding_control_characters_is_escaped_and_its_hint_is_toml() {
    let td = tempfile::TempDir::new().unwrap();
    std::fs::create_dir_all(td.path().join("src")).unwrap();
    let manifest = |read: &str| {
        let text = format!(
            "[package]\nname = \"p\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = [\"FS.read\", \"IO.stdout\"]\nfs = {{ read = [{read}] }}\n"
        );
        std::fs::write(td.path().join("almide.toml"), text).unwrap();
    };
    manifest("\"./data\"");
    std::fs::write(
        td.path().join("src/main.almd"),
        "import fs\n\neffect fn main() -> Unit = println(fs.read_text(\"../a\\nforged\\u{1b}[31m\") ?? \"none\")\n",
    )
    .unwrap();
    let refused = almide(td.path(), &["check", "src/main.almd"]);
    let t = text(&refused);
    assert!(!refused.status.success(), "{t}");
    assert!(!t.contains('\u{1b}'), "{t:?}");
    assert!(t.contains(r"`../a\nforged\u{1b}[31m` is not in [permissions] fs.read"), "{t}");
    assert!(t.contains("note: almide.toml refuses an entry that holds a control or bidi character"), "{t}");
    let hint = t.lines().find(|l| l.trim_start().starts_with("fs = {")).unwrap_or_else(|| panic!("no hint:\n{t}"));
    let table: toml::Table = toml::from_str(hint.trim()).unwrap_or_else(|e| panic!("{e}: {hint}"));
    let read: Vec<&str> = table["fs"]["read"].as_array().unwrap().iter().filter_map(|v| v.as_str()).collect();
    assert_eq!(read, ["./data", "../a\nforged\u{1b}[31m"]);
    manifest("\"./data\", \"..\"");
    let covered = almide(td.path(), &["check", "src/main.almd"]);
    assert!(covered.status.success(), "{}", text(&covered));
}
