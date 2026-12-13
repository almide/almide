//! ADR-0046 D1: an attribute whose every reader consults the standard
//! library's own sources (`almide::check::STDLIB_ONLY_ATTRS`) is refused
//! outside the stdlib with E085, never silently ignored. Before this, a
//! package that wrote `@place_judge(p)` read as if `p` were judged, and
//! nothing judged it.
//!
//! Each attribute is written on a fn of a project module: checked as the
//! project's own source it is E085 naming that attribute; checked under
//! `--stdlib-authority`, the grant a harness uses to build a modified copy of
//! a stdlib source, the same module is accepted. The last test keeps the list
//! honest: every name in it is one the stdlib declares.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use almide::check::STDLIB_ONLY_ATTRS;

/// The arguments the stdlib writes for `attr`, in the shape it writes them
/// (a parameter name, a string, or nothing).
fn args_of(attr: &str) -> &'static str {
    match attr {
        "ordered" | "memory_unsafe" | "halts" | "appends" | "fs_shm_dir" => "",
        "category" => "(\"FS.read\")",
        "value_op" => "(\"parse\")",
        "specializes" | "implements" => "(\"marked.f\")",
        "script_capable" | "media_table" => "(\"text/html\")",
        "header_write" => "(p, owned = \"names\")",
        "rewrite" => "(name=\"r\", from=\"marked.f(?a)\", to=\"marked.g(?a)\")",
        "fs_path" | "key_read" | "key_overwrite" | "placed_by" => "(p, q)",
        _ => "(p)",
    }
}

fn write(path: PathBuf, body: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).expect("mkdir");
    std::fs::write(path, body).expect("write");
}

/// A project whose module `marked` declares `@<attr>` on `marked_fn`, and
/// whose `main` calls it.
fn project(attr: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("almide-stdlib-only-{attr}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    write(root.join("almide.toml"), "[package]\nname = \"app\"\nversion = \"0.1.0\"\n");
    write(
        root.join("src/marked.almd"),
        &format!("@{attr}{}\nfn marked_fn(p: String, q: String) -> Int = string.len(p) + string.len(q)\n", args_of(attr)),
    );
    write(
        root.join("src/main.almd"),
        "import marked\n\nfn main() -> Unit = println(int.to_string(marked.marked_fn(\"a\", \"bc\")))\n",
    );
    root
}

fn check(root: &Path, authority: bool) -> Output {
    let mut c = Command::new(env!("CARGO_BIN_EXE_almide"));
    c.current_dir(root).env("ALMIDE_RUN_PROJECT_DIR", root.join(".run")).env_remove("RUSTFLAGS");
    if authority {
        c.arg("--stdlib-authority").arg(root.join("src"));
    }
    c.args(["check", "src/main.almd"]).output().expect("spawn almide")
}

fn text(o: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
}

#[test]
fn every_stdlib_only_attribute_is_refused_in_a_project_module() {
    let mut accepted = Vec::new();
    for attr in STDLIB_ONLY_ATTRS {
        let root = project(attr);
        let o = check(&root, false);
        let t = text(&o);
        let expected = format!("error[E085]: @{attr} on fn 'marked_fn' outside the stdlib");
        if o.status.success() || !t.contains(&expected) || !t.contains("read only from the standard library's own declarations") {
            accepted.push(format!("@{attr} (exit {:?}):\n{t}", o.status.code()));
        }
        let _ = std::fs::remove_dir_all(&root);
    }
    assert!(accepted.is_empty(), "stdlib-only attributes not refused outside the stdlib:\n{}", accepted.join("\n"));
}

#[test]
fn every_stdlib_only_attribute_is_accepted_under_stdlib_authority() {
    let mut refused = Vec::new();
    for attr in STDLIB_ONLY_ATTRS {
        let root = project(attr);
        let o = check(&root, true);
        if !o.status.success() {
            refused.push(format!("@{attr} (exit {:?}):\n{}", o.status.code(), text(&o)));
        }
        let _ = std::fs::remove_dir_all(&root);
    }
    assert!(refused.is_empty(), "stdlib-only attributes refused in a stdlib source:\n{}", refused.join("\n"));
}

/// A name in the list that no stdlib source declares would refuse a word for
/// nothing; one the stdlib declares is a word only it is read for.
#[test]
fn every_stdlib_only_attribute_is_declared_by_the_stdlib() {
    let mut text = String::new();
    for entry in std::fs::read_dir("stdlib").expect("read stdlib/") {
        let path = entry.expect("dir entry").path();
        if path.extension().is_some_and(|x| x == "almd") {
            text.push_str(&std::fs::read_to_string(&path).expect("read stdlib source"));
            text.push('\n');
        }
    }
    let undeclared: Vec<&&str> = STDLIB_ONLY_ATTRS
        .iter()
        .filter(|a| !text.lines().any(|l| {
            let l = l.trim_start();
            l.strip_prefix('@').and_then(|r| r.strip_prefix(**a)).is_some_and(|r| r.is_empty() || r.starts_with('('))
        }))
        .collect();
    assert!(undeclared.is_empty(), "named stdlib-only but declared by no stdlib source: {undeclared:?}");
}
