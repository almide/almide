//! #2345 / #2348: a local binding wins over a module of the same name in the
//! member path, as it already does for a bare identifier.
//!
//! These cells are the WHOLE of the evidence for the rule. No program in the
//! corpus binds a module's name and then calls through it — a scan of 1903
//! `.almd` files across stdlib, spec, tools, examples and research finds zero,
//! confirmed independently by two detectors each proven to fire on the shapes
//! below. So every gate stays green whether the rule is right or wrong, and a
//! green suite says nothing about it. The exposure is in USER code, where
//! `let list = [...]`, `let string = "..."` and `let map = {...}` are exactly
//! what gets written when a variable holds that type.
use std::process::Command;

fn bin() -> String {
    std::env::var("ALMIDE_BIN").unwrap_or_else(|_| env!("CARGO_BIN_EXE_almide").to_string())
}

/// Returns (accepted, json). NOTE the accepted flag comes from a PLAIN check,
/// not from the `--json` run: `check --json` exits 0 even when it emitted
/// errors (#2350), so its status cannot be used as the verdict. Two runs is
/// the price of not asserting on a status that is always success.
fn check(program: &str) -> (bool, String) {
    let directory = tempfile::tempdir().unwrap();
    let source = directory.path().join("shadow.almd");
    std::fs::write(&source, program).unwrap();
    let accepted = Command::new(bin())
        .arg("check")
        .arg(&source)
        .output()
        .unwrap()
        .status
        .success();
    let out = Command::new(bin())
        .args(["check", "--json"])
        .arg(&source)
        .output()
        .unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    (accepted, text)
}

/// The `secondary` arrays of every diagnostic row in a `check --json` run's
/// output — the `diagnostics` array of its one envelope line (#4590). Read
/// structurally, so the assertions below do not depend on key order.
fn secondaries(text: &str) -> Vec<serde_json::Value> {
    text.lines()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .flat_map(|env| env["diagnostics"].as_array().cloned().unwrap_or_default())
        .map(|d| d["secondary"].clone())
        .collect()
}

/// Whether some diagnostic carries a secondary span whose first entry is on `line`.
fn has_secondary_on_line(text: &str, line: u64) -> bool {
    secondaries(text).iter().any(|s| s[0]["line"].as_u64() == Some(line))
}

/// The shape that reached codegen: both readings are well typed at one
/// argument, so nothing objected and rustc got invalid Rust. `almide 0.62.0`
/// answers "No errors found" for both of these.
#[test]
fn a_shadowed_module_call_is_rejected_at_check_time() {
    for program in [
        "fn main() -> Unit = {\n  let list = [3, 1, 2]\n  println(int.to_string(list.len(list)))\n}\n",
        "fn main() -> Unit = {\n  let string = \"hello\"\n  println(string.to_upper(string))\n}\n",
    ] {
        let (ok, text) = check(program);
        assert!(!ok, "must not check clean:\n{program}\n{text}");
        assert!(
            text.contains("E004"),
            "expected the arity error, got:\n{text}"
        );
    }
}

/// #4254: the PIPE spelling of the same call. `xs |> list.len` is the call
/// `list.len(xs)`, and with a local `list` that call goes through the local —
/// the lowering already read it so, but the pipe's own module resolution ran
/// ahead of the local and `check` passed a program both legs then refused
/// (rustc E0061 natively, E082 on wasm). The pipe now takes the written call's
/// route, so check refuses with the same arity error and the shadow hint.
#[test]
fn a_shadowed_module_pipe_is_rejected_at_check_time() {
    for program in [
        "effect fn main() -> Unit = {\n  let list = [3, 1, 2]\n  println(\"${list |> list.len}\")\n}\n",
        "effect fn main() -> Unit = {\n  let list = [3, 1, 2]\n  let ys = list |> list.map((x) => x + 1)\n  println(\"${ys}\")\n}\n",
        "effect fn main() -> Unit = {\n  let string = \"hello\"\n  println(string |> string.to_upper)\n}\n",
    ] {
        let (ok, text) = check(program);
        assert!(!ok, "must not check clean:\n{program}\n{text}");
        assert!(text.contains("E004"), "expected the written call's arity error, got:\n{text}");
        assert!(text.contains("local binding"), "the hint must say the receiver is the local:\n{text}");
    }
}

/// The negative control of the pipe cell: without a local, the same pipes are
/// module calls and check clean.
#[test]
fn an_unshadowed_module_pipe_still_checks() {
    let (ok, text) = check(
        "effect fn main() -> Unit = {\n  let xs = [3, 1, 2]\n  println(\"${xs |> list.len} ${xs |> list.map((x) => x + 1) |> list.len}\")\n}\n",
    );
    assert!(ok, "{text}");
}

/// The receiver is the local, so the count the author reads is off by one.
/// Without this note the message asks them to recount arguments they counted
/// correctly (#2349) — the mistake is at the binding, usually lines above.
#[test]
fn the_arity_error_explains_the_receiver_and_points_at_the_binding() {
    let (_, text) = check(
        "fn main() -> Unit = {\n  let list = [3, 1, 2]\n  println(int.to_string(list.len(list)))\n}\n",
    );
    // The format has no `note` field — the explanation rides in `hint`, and
    // the binding site is a `secondary` span (the shape E006 uses for
    // "declared as effect fn here").
    assert!(
        text.contains("local binding"),
        "the hint must say the receiver is the local:\n{text}"
    );
    assert!(
        text.contains("shadow"),
        "the hint or the secondary label must name the shadowed module:\n{text}"
    );
    assert!(
        has_secondary_on_line(&text, 2),
        "a secondary span must point at the binding on line 2:\n{text}"
    );
}

/// An explicitly imported module loses to a local of the same name, and the
/// import is then genuinely dead — E060 says so. E006 must NOT fire: the call
/// is the local's field, not the stdlib effect fn (#2345).
#[test]
fn an_explicit_import_loses_to_a_local_of_the_same_name() {
    let (_, text) = check(
        "import process\n\nfn main() -> Unit = {\n  let process = { exit: (c: Int) => c }\n  let _ = process.exit(200)\n  println(\"ok\")\n}\n",
    );
    assert!(
        !text.contains("E006"),
        "the module must not win over the local:\n{text}"
    );
    assert!(
        text.contains("E060"),
        "the now-dead import should be surfaced:\n{text}"
    );
}

/// An AUTO-imported module already loses to a local today — this is the cell
/// that makes the old behaviour self-inconsistent rather than a chosen rule,
/// and it must not change. Note there is no import statement here, so nothing
/// surfaces the shadow: for `list`/`string`/`map`/`set` the shadow is silent,
/// and that silent case is the common one.
#[test]
fn an_auto_imported_module_still_loses_to_a_local() {
    let directory = tempfile::tempdir().unwrap();
    let source = directory.path().join("auto.almd");
    std::fs::write(
        &source,
        "fn main() -> Unit = {\n  let string = { name: \"x\" }\n  println(string.name)\n}\n",
    )
    .unwrap();
    let out = Command::new(bin()).arg("run").arg(&source).output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "x");
}

/// The escape cells: the local's type does not satisfy the module fn's first
/// parameter, so these never reached codegen even before the fix. They still
/// must be rejected, and they are now rejected as what they are — a method on
/// the local — rather than as a module call that no longer happens.
#[test]
fn a_shadowing_binding_of_the_wrong_type_is_still_rejected() {
    let (ok, text) = check(
        "fn main() -> Unit = {\n  let map = { a: 1 }\n  println(int.to_string(map.get(map, \"a\") ?? 0))\n}\n",
    );
    assert!(!ok, "must be rejected:\n{text}");
    assert!(text.contains("E002"), "expected undefined method:\n{text}");

    let (ok, text) = check(
        "fn main() -> Unit = {\n  let set = [1, 2]\n  println(int.to_string(set.len(set)))\n}\n",
    );
    assert!(!ok, "must be rejected:\n{text}");
    assert!(text.contains("E004"), "expected the arity error:\n{text}");
}

/// The two shapes real downstream packages are actually built from, neither of
/// which occurs anywhere in this repo — an EXPLICITLY IMPORTED stdlib module
/// (`path` is stdlib but not auto-imported) and a USER module. Found by the
/// downstream session scanning 4,172 `.almd` files of real code; both answer
/// `No errors found` on 0.62.0 and then emit invalid Rust, the second as
/// `label(store, store.clone())` with the qualifier dropped entirely.
#[test]
fn an_imported_stdlib_module_and_a_user_module_are_both_covered() {
    let (accepted, text) = check(
        "import path\n\nfn main() -> Unit = {\n  let path = \"a/b/c.txt\"\n  println(path.basename(path))\n}\n",
    );
    assert!(!accepted, "an imported stdlib module must lose to the local:\n{text}");
    assert!(text.contains("E002"), "expected undefined method:\n{text}");

    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(
        root.join("almide.toml"),
        "[package]\nname = \"pkg\"\nversion = \"0.1.0\"\nedition = \"2026\"\n\n[permissions]\nallow = [\"IO.stdout\"]\n",
    )
    .unwrap();
    std::fs::write(
        root.join("src/store.almd"),
        "fn label(a: String, b: String) -> String = a + \":\" + b\n",
    )
    .unwrap();
    let main = root.join("src/main.almd");
    std::fs::write(
        &main,
        "import self.store\n\nfn main() -> Unit = {\n  let store = \"x\"\n  println(store.label(store))\n}\n",
    )
    .unwrap();
    let out = Command::new(bin()).arg("check").arg(&main).output().unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        !out.status.success(),
        "a user module must lose to a local of its name:\n{text}"
    );
}

/// A PARAMETER named after a module is a local binding too, and it is the
/// shape with no `let` to point at — the secondary span is omitted rather
/// than guessed. The downstream scan covers six binding forms (`let`/`var`,
/// tuple destructuring, `for`, fn param, lambda param, match binder); this is
/// the one the earlier matrix missed.
#[test]
fn a_parameter_named_after_a_module_is_a_local_too() {
    let (accepted, text) = check(
        "fn count(list: List[Int]) -> Int = list.len(list)\nfn main() -> Unit = println(int.to_string(count([1, 2, 3])))\n",
    );
    assert!(!accepted, "a param shadows the module too:\n{text}");
    assert!(text.contains("E004"), "expected the arity error:\n{text}");
    assert!(
        text.contains("local binding"),
        "the hint must still explain the receiver:\n{text}"
    );
    assert!(
        secondaries(&text).iter().any(|s| s.as_array().is_some_and(|a| a.is_empty())),
        "a param has no `let` to point at, so no secondary span is emitted:\n{text}"
    );
}

/// The control the whole change rests on: an UNSHADOWED module call is
/// untouched. If this ever fails, the guard is firing on module calls rather
/// than on shadowed ones.
#[test]
fn an_unshadowed_module_call_is_unaffected() {
    for program in [
        "import process\n\neffect fn main() -> Unit = process.exit(3)\n",
        "fn main() -> Unit = println(int.to_string(list.len([1, 2, 3])))\n",
        "fn main() -> Unit = println(string.to_upper(\"hello\"))\n",
    ] {
        let (ok, text) = check(program);
        assert!(ok, "an unshadowed module call must stay clean:\n{program}\n{text}");
    }
}

/// #2366: when the shadow lands on E002 instead of E004, the explanation must
/// come too. Which of the two fires turns on whether the local's type happens
/// to carry a method of that name — invisible from the source — so without
/// this the same mistake is explained or not by accident.
///
/// The old hint was worse than silence: `Almide doesn't use method-call
/// syntax. Write `string.<fn>(x)`` instructed the author to write the shape
/// they had already written, on a module that is not the one they meant.
#[test]
fn an_e002_under_a_shadow_names_the_shadow_and_not_the_receiver_type() {
    let (accepted, text) = check(
        "import path\n\nfn main() -> Unit = {\n  let path = \"a/b/c.txt\"\n  println(path.basename(path))\n}\n",
    );
    assert!(!accepted, "must be rejected:\n{text}");
    assert!(text.contains("E002"), "still the undefined-method code:\n{text}");
    assert!(
        text.contains("your local binding"),
        "the hint must name the shadow rather than the receiver's type:\n{text}"
    );
    assert!(
        !text.contains("Almide doesn't use method-call syntax"),
        "the generic hint tells the author to write what they already wrote:\n{text}"
    );
    assert!(
        has_secondary_on_line(&text, 4),
        "a secondary span must point at the binding on line 4:\n{text}"
    );
}

/// The control the fix rests on: an unshadowed receiver keeps the generic
/// method-syntax hint AND its rewrite. Over-correcting into "never suggest
/// `module.fn(x)`" would break the common case to fix the rare one.
#[test]
fn an_unshadowed_typo_keeps_the_method_syntax_hint_and_its_rewrite() {
    let (accepted, text) = check(
        "fn main() -> Unit = {\n  let s = \"hi\"\n  println(s.to_uppercase())\n}\n",
    );
    assert!(!accepted, "must be rejected:\n{text}");
    assert!(
        text.contains("Almide doesn't use method-call syntax"),
        "an unshadowed typo keeps the generic hint:\n{text}"
    );
    assert!(
        text.contains("string.to_upper"),
        "and keeps the near-match rewrite:\n{text}"
    );
    assert!(
        !text.contains("your local binding"),
        "nothing is shadowed here, so the shadow note must not appear:\n{text}"
    );
}
