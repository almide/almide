//! #5161: a field read on a value whose type is still open guesses the record
//! from the field name only among the records the file being checked can see.
//! A user module's `local type` record is no candidate outside its file, and a
//! public record of a module the file does not import is none either. Before,
//! both captured an anonymous record through one shared field name and the
//! program did not compile. The bundled-module half of the issue is pinned by
//! `spec/lang/record_field_guess_scope_test.almd`.

use std::path::{Path, PathBuf};
use std::process::Command;

fn almide() -> &'static str {
    env!("CARGO_BIN_EXE_almide")
}

fn scratch(name: &str) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join("record_field_guess_scope")
        .join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("src")).unwrap();
    d
}

fn run(dir: &Path, args: &[&str]) -> (bool, String) {
    let o = Command::new(almide())
        .current_dir(dir)
        .args(args)
        .output()
        .expect("almide runs");
    (
        o.status.success(),
        format!(
            "{}{}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        ),
    )
}

/// `hidden` declares a `local type` and a public type; `mid` imports it. The
/// entry imports `hidden` (its local record is still foreign there), and
/// `other` imports only `mid` (so `hidden.Pub` is a type it cannot spell).
fn project(name: &str) -> PathBuf {
    let d = scratch(name);
    std::fs::write(
        d.join("almide.toml"),
        "[package]\nname = \"guess\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = [\"IO.stdout\"]\n",
    )
    .unwrap();
    std::fs::write(
        d.join("src/hidden.almd"),
        "local type Entry = { zq: Int, depth: Int }\n\ntype Pub = { wq: Int, depth: Int }\n\n\
         fn make(n: Int) -> String = {\n  let e: Entry = { zq: n, depth: 0 }\n  int.to_string(e.zq)\n}\n\n\
         fn pubmake(n: Int) -> Pub = { wq: n, depth: 1 }\n",
    )
    .unwrap();
    std::fs::write(
        d.join("src/mid.almd"),
        "import self.hidden\n\nfn show(n: Int) -> String = hidden.make(n) + int.to_string(hidden.pubmake(n).wq)\n",
    )
    .unwrap();
    std::fs::write(
        d.join("src/main.almd"),
        "import self.mid\nimport self.hidden\n\n\
         fn local_field() -> String = { k: \"a\", zq: \"z\" } |> (r) => r.k + r.zq\n\n\
         effect fn main() -> Unit = println(mid.show(1) + hidden.make(2) + local_field())\n",
    )
    .unwrap();
    std::fs::write(
        d.join("src/other.almd"),
        "import self.mid\n\nfn f() -> String = mid.show(1)\n\n\
         fn unimported_field() -> String = { k: \"a\", wq: \"w\" } |> (r) => r.k + r.wq\n\n\
         test \"a public record of a module this file does not import is not guessed\" {\n  assert_eq(unimported_field(), \"aw\")\n}\n",
    )
    .unwrap();
    d
}

#[test]
fn a_local_record_of_an_imported_user_module_is_not_guessed() {
    let d = project("local_imported");
    let (ok, out) = run(&d, &["check", "src/main.almd"]);
    assert!(
        ok,
        "`{{ k, zq }}` must stay an anonymous record beside `hidden`'s `local type Entry`:\n{out}"
    );
    let (ok, out) = run(&d, &["run", "src/main.almd"]);
    assert!(ok && out.contains("112az"), "native run:\n{out}");
    let (ok, out) = run(&d, &["run", "src/main.almd", "--target", "wasm"]);
    assert!(ok && out.contains("112az"), "wasm run:\n{out}");
}

#[test]
fn a_public_record_of_a_module_not_imported_is_not_guessed() {
    let d = project("public_unimported");
    for target in ["rust", "wasm"] {
        let (ok, out) = run(&d, &["test", "src/other.almd", "--target", target]);
        assert!(ok, "`{{ k, wq }}` must stay an anonymous record where `hidden` is not imported ({target}):\n{out}");
    }
}
