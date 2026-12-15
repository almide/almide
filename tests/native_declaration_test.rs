use std::path::Path;
use std::process::Command;

use almide::check::{NATIVE_DECLARATION_ATTRS, STDLIB_ONLY_ATTRS};

fn almide() -> &'static str {
    env!("CARGO_BIN_EXE_almide")
}

fn project(dir: &Path, permissions: &str, main: &str) {
    let toml = format!("[package]\nname = \"decl\"\nversion = \"0.1.0\"\n{permissions}");
    std::fs::write(dir.join("almide.toml"), toml).unwrap();
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(dir.join("src/main.almd"), main).unwrap();
}

fn check(permissions: &str, main: &str, extra: &[&str]) -> (bool, String) {
    let dir = tempfile::tempdir().unwrap();
    project(dir.path(), permissions, main);
    let out = Command::new(almide())
        .current_dir(dir.path())
        .env_remove("RUSTFLAGS")
        .arg("check")
        .arg("src/main.almd")
        .args(extra)
        .output()
        .expect("run almide");
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    (out.status.success(), text)
}

fn native(binding: &str, decl: &str) -> String {
    format!(
        "{decl}\n@extern({binding}, \"crate::host\", \"host_call\")\nfn host_call(p: String, n: Int) -> Int\n\n\
         fn main() -> Unit = println(int.to_string(host_call(\"a\", 1)))\n"
    )
}

fn well_formed(attr: &str) -> String {
    match attr {
        "category" => "@category(\"Time\")".to_string(),
        "net_host" => "@net_host(p, n)".to_string(),
        "signals_process" => "@signals_process".to_string(),
        "place_judge" => "@place_judge(fs_path)".to_string(),
        other => format!("@{other}(p)"),
    }
}

#[test]
fn a_kind_outside_the_closed_set_is_e125() {
    let (ok, text) = check("", &native("rs", "@category(\"Disk\")"), &[]);
    assert!(!ok, "{text}");
    assert!(text.contains("error[E129]: @category on fn 'host_call' names `Disk`, which is not a capability kind"), "{text}");
    assert!(text.contains("FS.read") && text.contains("System"), "the hint lists the closed set:\n{text}");
    assert!(!text.contains("E085") && !text.contains("E130"), "{text}");
}

#[test]
fn a_place_mark_naming_no_parameter_is_e125() {
    let (ok, text) = check("", &native("rs", "@fs_path(nope)"), &[]);
    assert!(!ok, "{text}");
    assert!(text.contains("error[E129]: @fs_path on fn 'host_call' names `nope`, which is not a parameter of the fn"), "{text}");
    let (ok, text) = check("", &native("rs", "@env_name(n)"), &[]);
    assert!(!ok && text.contains("error[E129]: @env_name on fn 'host_call' names `n`, which is not a String parameter"), "{text}");
    let (ok, text) = check("", &native("rs", "@net_url"), &[]);
    assert!(!ok && text.contains("error[E129]: @net_url on fn 'host_call' names no parameter"), "{text}");
}

#[test]
fn every_declaration_word_on_a_native_fn_is_inert_with_e126() {
    let mut wrong = Vec::new();
    for attr in NATIVE_DECLARATION_ATTRS {
        for binding in ["rs", "rust", "c"] {
            let (ok, text) = check("", &native(binding, &well_formed(attr)), &[]);
            let expected = "warning[E130]: declaration on 'host_call' is not in effect yet";
            if !ok || !text.contains(expected) || text.contains("E085") || text.contains("E129") {
                wrong.push(format!("@{attr} on @extern({binding}) (passed {ok}):\n{text}"));
            }
        }
    }
    assert!(wrong.is_empty(), "declaration words on a native fn:\n{}", wrong.join("\n"));
}

#[test]
fn an_inert_declaration_leaves_the_native_charge_unchanged() {
    let main = native("rs", "@category(\"Time\")");
    let (ok, text) = check("\n[permissions]\nallow = [\"Time\", \"IO.stdout\"]\n", &main, &[]);
    assert!(!ok && text.contains("the native code of this package is not in [permissions].native"), "{text}");
    let (ok, text) = check("\n[permissions]\nallow = [\"IO.stdout\"]\nnative = [\".\"]\n", &main, &[]);
    assert!(ok && text.contains("E130"), "{text}");
    let (_, text) = check("\n[permissions]\nallow = []\nnative = [\".\"]\n", &main, &["--effects"]);
    assert!(text.contains("host_call  → {} + the native code of this package"), "{text}");
    assert!(!text.contains("host_call  → {Time}"), "{text}");
}

#[test]
fn a_declaration_word_on_a_fn_that_is_not_native_is_still_e085() {
    let main = "@category(\"Time\")\nfn plain(p: String) -> Int = string.len(p)\n\nfn main() -> Unit = println(int.to_string(plain(\"a\")))\n";
    let (ok, text) = check("", main, &[]);
    assert!(!ok && text.contains("error[E085]: @category on fn 'plain' outside the stdlib"), "{text}");
    let main = "@category(\"Time\")\n@extern(wasm, \"env\", \"host_call\")\nfn host_call(p: Int) -> Int\n\nfn main() -> Unit = println(int.to_string(host_call(1)))\n";
    let (ok, text) = check("", main, &[]);
    assert!(!ok && text.contains("error[E085]: @category on fn 'host_call' outside the stdlib"), "{text}");
}

#[test]
fn another_stdlib_only_word_on_a_native_fn_is_still_e085() {
    let (ok, text) = check("", &native("rs", "@memory_unsafe"), &[]);
    assert!(!ok && text.contains("error[E085]: @memory_unsafe on fn 'host_call' outside the stdlib"), "{text}");
    let (ok, text) = check("", &native("rs", "@category(\"Time\")\n@ordered"), &[]);
    assert!(!ok && text.contains("error[E085]: @ordered on fn 'host_call' outside the stdlib"), "{text}");
}

#[test]
fn the_stdlib_declarations_are_not_judged_here() {
    let main = "import fs\n\neffect fn main() -> Unit = println(fs.read_text(\"a.txt\")!)\n";
    let (_, text) = check("", main, &[]);
    assert!(!text.contains("E129") && !text.contains("E130"), "{text}");
    let dir = tempfile::tempdir().unwrap();
    project(dir.path(), "", &native("rs", "@category(\"Disk\")"));
    let out = Command::new(almide())
        .current_dir(dir.path())
        .env_remove("RUSTFLAGS")
        .arg("--stdlib-authority")
        .arg(dir.path().join("src"))
        .args(["check", "src/main.almd"])
        .output()
        .expect("run almide");
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(!text.contains("E129") && !text.contains("E130") && !text.contains("E085"), "{text}");
}

#[test]
fn every_declaration_word_is_refused_off_a_native_fn() {
    let missing: Vec<&&str> = NATIVE_DECLARATION_ATTRS.iter().filter(|a| !STDLIB_ONLY_ATTRS.contains(a)).collect();
    assert!(missing.is_empty(), "opened on native fns but not refused elsewhere: {missing:?}");
}
