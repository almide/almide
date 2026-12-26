#[path = "support/git_host.rs"]
mod git_host;

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TARGETS: [&[&str]; 2] = [&[], &["--target", "wasm"]];

fn write(path: &Path, content: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).expect("mkdir");
    std::fs::write(path, content).expect("write");
}

fn scratch(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("almide-two-majors-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    root
}

fn z_repo(root: &Path, versions: &[(&str, &[(&str, &str)])]) -> String {
    let z = root.join("z");
    for (i, (ver, files)) in versions.iter().enumerate() {
        write(&z.join("almide.toml"), &format!("[package]\nname = \"z\"\nversion = \"{ver}\"\n"));
        for (file, text) in *files {
            write(&z.join("src").join(file), text);
        }
        if i == 0 {
            git_host::git(&z, &["init", "-q"]);
        }
        git_host::git(&z, &["add", "-A"]);
        git_host::git(&z, &["commit", "-qm", ver]);
        git_host::git(&z, &["tag", &format!("v{ver}")]);
    }
    git_host::shared().url_of(&z)
}

fn package(root: &Path, name: &str, deps: &str, file: &str, source: &str) {
    write(
        &root.join(name).join("almide.toml"),
        &format!("[package]\nname = \"{name}\"\nversion = \"1.0.0\"\n\n[dependencies]\n{deps}\n[permissions]\nallow = [\"IO.stdout\"]\n"),
    );
    write(&root.join(name).join("src").join(file), source);
}

fn z_at(url: &str, ver: &str) -> String {
    format!("z = {{ git = \"{url}\", tag = \"v{ver}\" }}\n")
}

fn local(root: &Path, name: &str) -> String {
    format!("{name} = {{ path = \"{}\" }}\n", root.join(name).display())
}

fn almide(root: &Path, args: &[&str]) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_almide"));
    cmd.current_dir(root.join("app")).env("HOME", root.join("home")).env("ALMIDE_RUN_PROJECT_DIR", root.join(".run")).args(args);
    git_host::shared().env(&mut cmd).output().expect("spawn almide")
}

fn assert_prints(root: &Path, want: &str) {
    for target in TARGETS {
        let o = almide(root, &[&["run", "src/main.almd"], target].concat());
        assert!(o.status.success(), "{target:?}: {}", String::from_utf8_lossy(&o.stderr));
        assert_eq!(String::from_utf8_lossy(&o.stdout).trim(), want, "{target:?}\n{}", String::from_utf8_lossy(&o.stderr));
    }
}

const ASK: &str = "import z\npub fn ask() -> String = z.who()\n";
const MAIN_XY: &str = "import x\nimport y\neffect fn main() -> Unit = println(x.ask() + \" \" + y.ask())\n";

fn diamond(name: &str, old: &str, new: &str, x_first: bool) -> PathBuf {
    let root = scratch(name);
    let url = z_repo(&root, &[(old, &[("mod.almd", "pub fn who() -> String = \"old\"\n")]), (new, &[("mod.almd", "pub fn who() -> String = \"new\"\n")])]);
    package(&root, "x", &z_at(&url, old), "mod.almd", ASK);
    package(&root, "y", &z_at(&url, new), "mod.almd", ASK);
    let (x, y) = (local(&root, "x"), local(&root, "y"));
    package(&root, "app", &if x_first { x + &y } else { y + &x }, "main.almd", MAIN_XY);
    root
}

#[test]
fn each_dependency_calls_the_major_it_asked_for() {
    for x_first in [true, false] {
        let root = diamond(&format!("one-two-{x_first}"), "1.2.0", "2.0.0", x_first);
        assert_prints(&root, "old new");
        let _ = std::fs::remove_dir_all(&root);
    }
}

#[test]
fn a_minor_before_one_is_a_major() {
    let root = diamond("zero", "0.3.0", "0.4.0", true);
    assert_prints(&root, "old new");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn zero_two_is_not_two() {
    let root = diamond("zero-two", "0.2.0", "2.0.0", true);
    assert_prints(&root, "old new");
    let _ = std::fs::remove_dir_all(&root);
}

const Z1: &str = "import self.fmt\ntype Tag = { text: String }\nlet KIND: String = \"k1\"\npub fn make(s: String) -> Tag = { text: fmt.wrap(s) }\npub fn show(t: Tag) -> String = t.text\n";
const Z2: &str = "import self.fmt\ntype Tag = { text: String, n: Int }\nlet KIND: String = \"k2\"\npub fn make(s: String, n: Int) -> Tag = { text: fmt.wrap(s), n: n }\npub fn show(t: Tag) -> String = t.text + int.to_string(t.n)\n";

#[test]
fn types_constants_and_submodules_stay_with_their_major() {
    let root = scratch("types");
    let url = z_repo(&root, &[
        ("1.0.0", &[("mod.almd", Z1), ("fmt.almd", "pub fn wrap(s: String) -> String = \"<\" + s + \">\"\n")]),
        ("2.0.0", &[("mod.almd", Z2), ("fmt.almd", "pub fn wrap(s: String) -> String = \"[\" + s + \"]\"\n")]),
    ]);
    package(&root, "x", &z_at(&url, "1.0.0"), "mod.almd",
        "import z\nimport z.fmt\npub fn ask() -> String = {\n  let t: z.Tag = z.make(\"x\")\n  z.show(t) + z.KIND + fmt.wrap(\"s\")\n}\n");
    package(&root, "app", &(local(&root, "x") + &z_at(&url, "2.0.0")), "main.almd",
        "import x\nimport z\nimport z.fmt as f\neffect fn main() -> Unit = {\n  let t: z.Tag = z.make(\"a\", 7)\n  println(x.ask() + \" \" + z.show(t) + z.KIND + f.wrap(\"s\"))\n}\n");
    assert_prints(&root, "<x>k1<s> [a]7k2[s]");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_type_the_new_major_changed_does_not_mix() {
    let root = scratch("mix");
    let url = z_repo(&root, &[("1.0.0", &[("mod.almd", Z1), ("fmt.almd", "pub fn wrap(s: String) -> String = s\n")]), ("2.0.0", &[("mod.almd", Z2)])]);
    package(&root, "x", &z_at(&url, "1.0.0"), "mod.almd", "import z\npub fn tag() -> z.Tag = z.make(\"x\")\n");
    package(&root, "app", &(local(&root, "x") + &z_at(&url, "2.0.0")), "main.almd",
        "import x\nimport z\neffect fn main() -> Unit = println(z.show(x.tag()))\n");
    let o = almide(&root, &["check", "src/main.almd"]);
    let err = String::from_utf8_lossy(&o.stderr).to_string() + &String::from_utf8_lossy(&o.stdout);
    assert!(!o.status.success() && err.contains("error["), "a v1 Tag was taken as a v2 Tag: {err}");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn every_form_of_import_gets_the_importers_major() {
    let root = diamond("forms", "1.0.0", "2.0.0", true);
    write(&root.join("x/src/mod.almd"), "import self.inner\nimport z as zed\npub fn ask() -> String = inner.ask() + zed.who()\n");
    write(&root.join("x/src/inner.almd"), "import z.{who}\npub fn ask() -> String = who()\n");
    write(&root.join("y/src/mod.almd"), "import self.inner\npub fn ask() -> String = inner.ask()\n");
    write(&root.join("y/src/inner.almd"), ASK);
    assert_prints(&root, "oldold new");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn an_undeclared_import_two_majors_answer_is_refused() {
    let root = diamond("undeclared", "1.0.0", "2.0.0", true);
    write(&root.join("app/src/main.almd"), "import x\nimport y\nimport z\neffect fn main() -> Unit = println(x.ask() + y.ask() + z.who())\n");
    let o = almide(&root, &["check", "src/main.almd"]);
    let err = String::from_utf8_lossy(&o.stderr).to_string();
    assert!(!o.status.success() && err.contains("2 versions of `z` (z v1.x, z v2.x)"), "{err}");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn two_majors_with_one_native_file_name_are_refused() {
    let root = scratch("native");
    let src = "@extern(rust, \"crate::natval\", \"number\")\nfn number() -> Int = _\nfn who() -> String = int.to_string(number())\n";
    let url = z_repo(&root, &[
        ("1.0.0", &[("mod.almd", src), ("../native/natval.rs", "pub fn number() -> i64 { 1 }\n")]),
        ("2.0.0", &[("../native/natval.rs", "pub fn number() -> i64 { 2 }\n")]),
    ]);
    package(&root, "x", &z_at(&url, "1.0.0"), "mod.almd", ASK);
    package(&root, "y", &z_at(&url, "2.0.0"), "mod.almd", ASK);
    package(&root, "app", &(local(&root, "x") + &local(&root, "y")), "main.almd", MAIN_XY);
    let manifest = root.join("app/almide.toml");
    let granted = std::fs::read_to_string(&manifest).unwrap() + &format!("native = [\"{url}\"]\n\n[permissions.of.x]\nnative = [\"{url}\"]\n\n[permissions.of.y]\nnative = [\"{url}\"]\n");
    std::fs::write(&manifest, granted).unwrap();
    let o = almide(&root, &["run", "src/main.almd"]);
    let err = String::from_utf8_lossy(&o.stderr).to_string();
    assert!(!o.status.success() && err.contains("ship `native/natval.rs`: z v1.x and z v2.x"), "{err}");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_type_the_new_major_left_alone_does_not_mix_either() {
    let root = scratch("same-shape");
    let z = "type Tag = { text: String }\npub fn make(s: String) -> Tag = { text: s }\npub fn show(t: Tag) -> String = t.text\n";
    let url = z_repo(&root, &[("1.0.0", &[("mod.almd", z)]), ("2.0.0", &[("mod.almd", z)])]);
    package(&root, "x", &z_at(&url, "1.0.0"), "mod.almd", "import z\npub fn tag() -> z.Tag = z.make(\"x\")\npub fn ask() -> String = z.show(tag())\n");
    package(&root, "app", &(local(&root, "x") + &z_at(&url, "2.0.0")), "main.almd", "import x\nimport z\neffect fn main() -> Unit = println(x.ask() + z.show(z.make(\"y\")))\n");
    assert_prints(&root, "xy");
    write(&root.join("app/src/main.almd"), "import x\nimport z\neffect fn main() -> Unit = println(z.show(x.tag()))\n");
    let o = almide(&root, &["check", "src/main.almd"]);
    let err = String::from_utf8_lossy(&o.stderr).to_string() + &String::from_utf8_lossy(&o.stdout);
    assert!(!o.status.success() && err.contains("error["), "a v1 Tag was taken as a v2 Tag: {err}");
    let _ = std::fs::remove_dir_all(&root);
}
