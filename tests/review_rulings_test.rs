use std::path::{Path, PathBuf};
use std::process::Command;

const PACKAGE: &str = "[package]\nname = \"rulings\"\nversion = \"0.1.0\"\n";

fn project(tag: &str, manifest: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("almide-rulings-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).expect("mkdir");
    std::fs::write(dir.join("almide.toml"), format!("{PACKAGE}{manifest}")).expect("write manifest");
    for (path, text) in files {
        let p = dir.join(path);
        std::fs::create_dir_all(p.parent().expect("a parent")).expect("mkdir");
        std::fs::write(p, text).expect("write file");
    }
    dir
}

fn almide(dir: &Path, args: &[&str]) -> (bool, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_almide"))
        .args(args)
        .current_dir(dir)
        .env("ALMIDE_RUN_PROJECT_DIR", dir.join(".run"))
        .env_remove("ALMIDE_ENFORCE_PERMISSIONS")
        .output()
        .expect("spawn almide");
    (out.status.success(), format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)))
}

fn manifest(dir: &Path) -> String {
    std::fs::read_to_string(dir.join("almide.toml")).expect("read manifest")
}

const PRINTS: &str = "effect fn main() -> Unit = println(\"hi\")\n";

#[test]
fn a_parent_name_is_refused_even_when_every_leaf_is_reached_and_the_command_writes_the_leaves() {
    let every_io = "import io\n\neffect fn main() -> Unit = {\n  println(\"out\")\n  eprintln(\"err\")\n  let _ = io.read_line()\n}\n";
    for (tag, src, leaves) in [("io-one", PRINTS, vec!["IO.stdout"]), ("io-all", every_io, vec!["IO.stdin", "IO.stdout", "IO.stderr"])] {
        let dir = project(tag, "\n[permissions]\nallow = [\"IO\"]\n", &[("src/main.almd", src)]);
        let (ok, text) = almide(&dir, &["check", "src/main.almd"]);
        assert!(!ok, "{tag}: allow = [\"IO\"] was admitted:\n{text}");
        assert!(text.contains("`IO` in [permissions].allow names a group"), "{tag}: the refusal does not name the group:\n{text}");
        let (ok, text) = almide(&dir, &["grant", "src/main.almd"]);
        assert!(ok, "{tag}: grant failed:\n{text}");
        let written = manifest(&dir);
        assert!(!written.contains("\"IO\""), "{tag}: the command kept the parent:\n{written}");
        for leaf in &leaves {
            assert!(written.contains(&format!("\"{leaf}\"")), "{tag}: the command did not write {leaf}:\n{written}");
        }
        let (ok, text) = almide(&dir, &["check", "src/main.almd"]);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(ok, "{tag}: the table the command wrote is refused:\n{text}");
    }
}

#[test]
fn a_parent_name_in_the_test_table_is_refused_on_the_test_run() {
    let test = "test \"prints\" {\n  println(\"hi\")\n  assert_eq(1, 1)\n}\n";
    let dir = project("io-test", "\n[permissions]\nallow = []\n\n[permissions.test]\nallow = [\"IO\"]\n", &[("src/p_test.almd", test)]);
    let (ok, text) = almide(&dir, &["test", "src/p_test.almd"]);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(!ok, "[permissions.test] allow = [\"IO\"] was admitted:\n{text}");
    assert!(text.contains("`IO` in [permissions.test].allow names a group"), "{text}");
}

#[test]
fn every_parent_spelling_is_refused() {
    for (parent, src) in [
        ("FS", "import fs\n\neffect fn main() -> Unit = println(fs.read_text(\"a.txt\") ?? \"none\")\n"),
        ("Env", "import env\n\neffect fn main() -> Unit = println(env.get(\"HOME\") ?? \"none\")\n"),
        ("Net", "import http\n\neffect fn main() -> Unit = println(http.get(\"http://127.0.0.1:9/\") ?? \"none\")\n"),
    ] {
        let dir = project(&format!("parent-{parent}"), &format!("\n[permissions]\nallow = [\"IO.stdout\", \"{parent}\"]\nfs = [\"*\"]\nenv = [\"*\"]\nnet = [\"*\"]\n"), &[("src/main.almd", src)]);
        let (ok, text) = almide(&dir, &["check", "src/main.almd"]);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(!ok, "allow = [\"{parent}\"] was admitted:\n{text}");
        assert!(text.contains(&format!("`{parent}` in [permissions].allow names a group")), "{parent}:\n{text}");
    }
}

#[test]
fn the_command_hands_a_place_that_covers_everything_to_a_person() {
    let root = "import fs\n\neffect fn main() -> Unit = println(int.to_string(list.len(fs.list_dir(\"/\") ?? [])))\n";
    let climbs = "import fs\n\neffect fn main() -> Unit = println(int.to_string(list.len(fs.list_dir(\"../../../../../../../../../../../../../../../..\") ?? [])))\n";
    for (tag, src, named) in [("root", root, "/"), ("climb", climbs, "../../../../../../../../../../../../../../../..")] {
        let dir = project(&format!("every-{tag}"), "\n[permissions]\nallow = []\n", &[("src/main.almd", src)]);
        let (_, text) = almide(&dir, &["grant", "src/main.almd"]);
        let written = manifest(&dir);
        assert!(text.contains("is yours to finish") && text.contains("covers every place"), "{tag}: the command did not hand it over:\n{text}");
        assert!(!written.contains(&format!("\"{named}\"")), "{tag}: the command wrote a place that covers everything:\n{written}");
        let (ok, text) = almide(&dir, &["check", "src/main.almd"]);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(!ok, "{tag}: the program ran with a list the command finished by itself:\n{text}");
    }
}

#[test]
fn a_narrower_place_is_still_written_by_the_command() {
    let src = "import fs\n\neffect fn main() -> Unit = println(fs.read_text(\"data/a.txt\") ?? \"none\")\n";
    let dir = project("narrow", "\n[permissions]\nallow = []\n", &[("src/main.almd", src)]);
    let (ok, text) = almide(&dir, &["grant", "src/main.almd"]);
    let written = manifest(&dir);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(ok, "{text}");
    assert!(written.contains("\"data/a.txt\""), "the command did not write the narrow place:\n{written}");
}

const MAPS_A_READER: &str = "import fs\n\neffect fn main() -> Unit = {\n  let names = [\"data/a.txt\", \"sec\" + \"ret.txt\"]\n  let got = names |> list.map(fs.read_text)\n  println(got |> list.map((r) => match r {\n    ok(t) => t,\n    err(_) => \"refused\",\n  }) |> list.join(\",\"))\n}\n";

#[test]
fn a_place_taking_fn_passed_as_a_value_is_judged_at_each_call() {
    for target in ["native", "wasm"] {
        let dir = project(
            &format!("value-{target}"),
            "\n[permissions]\nallow = [\"FS.read\", \"IO.stdout\"]\nfs = { read = [\"data\"] }\n",
            &[("src/main.almd", MAPS_A_READER), ("data/a.txt", "A"), ("secret.txt", "LEAK")],
        );
        let args: &[&str] = if target == "wasm" { &["run", "src/main.almd", "--target", "wasm"] } else { &["run", "src/main.almd"] };
        let (ok, text) = almide(&dir, args);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(ok, "{target}: the program was refused where the list can judge each call:\n{text}");
        assert!(text.contains("A,refused"), "{target}: the read outside the list was not refused:\n{text}");
        assert!(!text.contains("LEAK"), "{target}: a read outside the list returned the file:\n{text}");
    }
}

const ABORTS: &str ="import testing\n\ntest \"aborts\" {\n  testing.assert_aborts(\"boom\", () => panic(\"boom\"))\n}\n";

#[test]
fn an_abort_site_asks_for_no_proc_on_either_lane() {
    for lane in ["native", "wasm"] {
        let dir = project(&format!("aborts-{lane}"), "\n[permissions]\nallow = []\n", &[("src/a_test.almd", ABORTS)]);
        let (ok, text) = almide(&dir, &["test", "src/a_test.almd", "--target", lane]);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(ok, "{lane}: a test with an abort site was refused under a table with no Proc:\n{text}");
        assert!(!text.contains("Proc is not in"), "{lane}: {text}");
    }
}

#[test]
fn what_the_abort_site_itself_starts_is_still_charged() {
    let starts = "import process\nimport testing\n\ntest \"aborts\" {\n  testing.assert_aborts(\"boom\", () => {\n    let _ = process.exec(\"true\", [])\n    panic(\"boom\")\n  })\n}\n";
    let dir = project("aborts-starts", "\n[permissions]\nallow = []\n", &[("src/a_test.almd", starts)]);
    let (ok, text) = almide(&dir, &["check", "src/a_test.almd"]);
    let (test_ok, test_text) = almide(&dir, &["test", "src/a_test.almd"]);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(!test_ok, "a process started inside the abort site ran with no Proc granted:\n{test_text}");
    assert!(test_text.contains("Proc"), "the refusal does not name Proc:\n{test_text}");
    let _ = (ok, text);
}
