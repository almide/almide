//! The two check-time rules of a key-value store (ADR-0040, C-469, C-470):
//! E123, a store is named by a literal of a fixed shape where it is called;
//! E124, an overwrite of a key whose read the function kept is refused.
//!
//! Each `novel_*` test hands the checker names no list in the compiler can
//! hold (`tests/support/novel.rs`): the rules read declarations and shapes,
//! never a known name. They are the decision-site ledger's c2 evidence and
//! the tests the negative controls turn red.

#[path = "support/novel.rs"]
mod novel;

use std::path::PathBuf;
use std::process::{Command, Output};

fn program(tag: &str, source: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("almide-kv-rules-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("mkdir");
    let file = dir.join("main.almd");
    std::fs::write(&file, source).expect("write");
    file
}

fn check(tag: &str, source: &str) -> Output {
    let file = program(tag, source);
    Command::new(env!("CARGO_BIN_EXE_almide")).args(["check", file.to_str().expect("utf-8 path")]).output().expect("spawn almide")
}

fn text(o: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
}

fn refused(tag: &str, source: &str, code: &str) {
    let out = check(tag, source);
    assert!(!out.status.success(), "{tag}: the program was admitted:\n{source}\n{}", text(&out));
    assert!(text(&out).contains(code), "{tag}: refused, but not with {code}:\n{}", text(&out));
}

fn admitted(tag: &str, source: &str) {
    let out = check(tag, source);
    assert!(out.status.success(), "{tag}: the program was refused:\n{source}\n{}", text(&out));
}

/// A program over a store named `name` whose `main` runs the statement
/// `read` and then `after`.
fn read_then(name: &str, read: &str, after: &str) -> String {
    format!("import kv\n\nlet s = kv.store(\"{name}\")\n\neffect fn main() -> Unit = {{\n  {read}\n  {after}\n}}\n")
}

#[test]
fn novel_a_store_name_that_is_not_a_literal_of_the_shape_is_refused() {
    let fresh = novel::ident("store");
    // A fresh literal of the shape is a store.
    admitted("literal", &format!("import kv\n\nlet s = kv.store(\"{fresh}\")\n\neffect fn main() -> Unit = {{\n  println(\"${{kv.get(s, \"k\")!}}\")\n}}\n"));
    // The same text through a name is computed: refused, whatever it holds.
    let var = novel::ident("name");
    refused(
        "computed",
        &format!("import kv\n\neffect fn main() -> Unit = {{\n  let {var} = \"{fresh}\"\n  let s = kv.store({var})\n  println(\"${{kv.get(s, \"k\")!}}\")\n}}\n"),
        "E123",
    );
    // A fresh literal outside the shape, for each of the four constructors.
    for (ctor, tail) in [("store", ""), ("secrets", ""), ("store_with_limits", ", kv.limits()"), ("secrets_with_limits", ", kv.limits()")] {
        for bad in [format!("{fresh}/x"), format!("{fresh} x"), String::new(), "x".repeat(65)] {
            refused(
                &format!("shape-{ctor}"),
                &format!("import kv\n\nlet s = kv.{ctor}(\"{bad}\"{tail})\n\neffect fn main() -> Unit = {{\n  println(\"x\")\n}}\n"),
                "E123",
            );
        }
    }
    // Named as a value: the call that would name the store is nowhere.
    refused(
        "value",
        &format!("import kv\n\neffect fn main() -> Unit = {{\n  let made = [\"{fresh}\"] |> list.map(kv.store)\n  println(\"${{list.len(made)}}\")\n}}\n"),
        "E123",
    );
}

#[test]
fn novel_an_overwrite_of_a_key_whose_read_was_kept_is_refused() {
    let name = novel::ident("store");
    let key = novel::ident("key");
    let other = novel::ident("other");
    let var = novel::ident("kept");
    // Bound to a name, then overwritten.
    refused(
        "bound",
        &read_then(&name, &format!("let {var} = kv.get(s, \"{key}\")! ?? \"\""), &format!("kv.set(s, \"{key}\", {var} + \"x\")!")),
        "E124",
    );
    // Bound to a name, then deleted: the value is not even used by the write.
    refused("delete", &read_then(&name, &format!("let {var} = kv.get(s, \"{key}\")!"), &format!("kv.delete(s, \"{key}\")!\n  println(\"${{{var}}}\")")), "E124");
    // An argument of the write.
    refused("inside", &read_then(&name, "println(\"start\")", &format!("kv.set(s, \"{key}\", (kv.get(s, \"{key}\")! ?? \"\") + \"x\")!")), "E124");
    // In a condition.
    refused(
        "condition",
        &read_then(&name, "println(\"start\")", &format!("if kv.get(s, \"{key}\")! == none then {{\n    kv.set(s, \"{key}\", \"1\")!\n  }} else {{\n    ()\n  }}")),
        "E124",
    );
    // Method style and piped, read as the same calls.
    refused("method", &read_then(&name, &format!("let {var} = s.get(\"{key}\")! ?? \"\""), &format!("s.set(\"{key}\", {var} + \"x\")!")), "E124");
    refused(
        "piped",
        &read_then(&name, &format!("let {var} = (s |> kv.get(\"{key}\"))! ?? \"\""), &format!("(s |> kv.set(\"{key}\", {var} + \"x\"))!")),
        "E124",
    );

    // Not kept: the read only goes out.
    admitted("shown", &read_then(&name, &format!("println(\"${{kv.get(s, \"{key}\")!}}\")"), &format!("kv.set(s, \"{key}\", \"x\")!")));
    // Another key.
    admitted("other-key", &read_then(&name, &format!("let {var} = kv.get(s, \"{key}\")! ?? \"\""), &format!("kv.set(s, \"{other}\", {var})!")));
    // The functions that read for themselves.
    admitted(
        "update",
        &read_then(&name, &format!("let {var} = kv.get(s, \"{key}\")! ?? \"\""), &format!("let _ = kv.update(s, \"{key}\", (cur) => some((cur ?? \"\") + {var}))!")),
    );
    admitted("take", &read_then(&name, &format!("let {var} = kv.get(s, \"{key}\")!"), &format!("let _ = kv.take(s, \"{key}\")!\n  println(\"${{{var}}}\")")));
    // Two arms of one match are two paths.
    admitted(
        "arms",
        &format!(
            "import kv\n\nlet s = kv.store(\"{name}\")\n\neffect fn handle(m: String) -> String = match m {{\n  \"GET\" => kv.get(s, \"{key}\")! ?? \"\",\n  _ => {{\n    kv.set(s, \"{key}\", m)!\n    \"stored\"\n  }},\n}}\n\neffect fn main() -> Unit = {{\n  println(handle(\"GET\")!)\n}}\n"
        ),
    );
}

/// `@caller_package` is the stdlib's alone: a package cannot have the
/// compiler write its caller into a call (E085).
#[test]
fn a_package_cannot_declare_a_caller_scoped_fn() {
    let f = novel::ident("who");
    refused(
        "caller-package",
        &format!("@caller_package(\"__mine\")\nfn {f}(x: Int) -> String = \"?\"\n\nfn __mine(owner: String, x: Int) -> String = owner\n\neffect fn main() -> Unit = {{\n  println({f}(1))\n}}\n"),
        "E085",
    );
}
