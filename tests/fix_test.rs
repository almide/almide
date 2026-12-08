//! `almide fix` — MVP coverage. Auto-import + manual-fix reporting.
//!
//! The feature will grow as more `try:` snippets become mechanically
//! applicable; these tests guard the current contract so Phase 3-1
//! iterations don't silently regress the import-fix path.

use std::process::Command;

fn almide() -> &'static str {
    env!("CARGO_BIN_EXE_almide")
}

fn write_tmp(name: &str, body: &str) -> String {
    let path = format!("{}/{}", std::env::temp_dir().display(), name);
    std::fs::write(&path, body).unwrap();
    path
}

/// Isolated `almide run` project dir. Parallel `cargo test --all` calls
/// race inside the shared `/tmp/almide-run/src/main.rs` otherwise.
fn run_cmd() -> (Command, tempfile::TempDir) {
    let td = tempfile::TempDir::new().expect("tempdir");
    // The run dir override must be closed to other writers (#4842); the
    // tempdir follows the umask.
    #[cfg(unix)]
    std::fs::set_permissions(td.path(), std::os::unix::fs::PermissionsExt::from_mode(0o700)).expect("chmod 0700");
    let mut cmd = Command::new(almide());
    cmd.env("ALMIDE_RUN_PROJECT_DIR", td.path());
    (cmd, td)
}

#[test]
fn fix_adds_missing_json_import() {
    let path = write_tmp("fix_adds_import.almd", r#"
effect fn main() -> Unit = {
    let v = json.stringify(json.from_int(42))
    println(v)
}
"#);
    let out = Command::new(almide()).args(["fix", &path]).output().unwrap();
    assert!(out.status.success(), "stderr:\n{}", String::from_utf8_lossy(&out.stderr));
    let after = std::fs::read_to_string(&path).unwrap();
    assert!(after.contains("import json"), "import not added:\n{}", after);
}

#[test]
fn fix_dry_run_does_not_write() {
    let src = r#"
effect fn main() -> Unit = {
    let v = json.stringify(json.from_int(1))
    println(v)
}
"#;
    let path = write_tmp("fix_dry_run.almd", src);
    let out = Command::new(almide()).args(["fix", &path, "--dry-run"]).output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("would apply"), "stdout:\n{}", stdout);
    assert!(stdout.contains("Added `import json`"), "stdout:\n{}", stdout);
    let after = std::fs::read_to_string(&path).unwrap();
    assert_eq!(after, src, "file was modified on --dry-run");
}

#[test]
fn fix_reports_non_auto_fixable_diagnostics() {
    // fn body ends with a `let` binding (E001 Unit-leak) — not auto-applicable
    // by this MVP, but the try: snippet should be flagged as needing manual work.
    let path = write_tmp("fix_reports.almd", r#"
fn clamp(x: Int) -> Int = {
    let abs_x = int.abs(x)
}
"#);
    let out = Command::new(almide()).args(["fix", &path]).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("manual application"), "manual notice missing:\n{}", stderr);
    assert!(stderr.contains("[E001]"), "code missing:\n{}", stderr);
}

#[test]
fn fix_json_output_shape_is_stable() {
    // dojo harness contract: --json emits a fixed-schema object that the
    // retry loop can parse. Changing field names / types here is a
    // breaking change — bump `schema_version` and notify downstream.
    let src = r#"
effect fn main() -> Unit = {
    let v = json.from_int(42)
    let pos = int.gt(5, 0)
    println(json.stringify(v))
}
"#;
    let path = write_tmp("fix_json_shape.almd", src);
    let out = Command::new(almide())
        .args(["fix", &path, "--json", "--dry-run"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let v: serde_json::Value = serde_json::from_slice::<serde_json::Value>(&out.stdout).expect("valid json")["result"].clone();
    assert_eq!(v["schema_version"], 1);
    assert!(v["file"].is_string());
    assert!(v["imports_added"].is_array());
    assert!(v["letin_removed"].is_number());
    assert!(v["operator_rewrites"].is_number());
    assert!(v["return_removed"].is_number());
    assert!(v["manual_pending"].is_array());
    assert!(v["changed"].is_boolean());
    assert!(v["dry_run"].is_boolean());
    assert_eq!(v["imports_added"][0], "json");
    assert_eq!(v["operator_rewrites"], 1);
    assert_eq!(v["changed"], true);
    assert_eq!(v["dry_run"], true);
    // #1312 (additive, no schema bump): the structured-suggestion view.
    assert!(v["applied"].is_array(), "missing `applied` array");
    assert!(v["suggestions"].is_array(), "missing `suggestions` array");
}

// ---- #1312: the diagnostic-driven engine ----

#[test]
fn fix_applies_a_machine_applicable_fixit_it_was_never_taught() {
    // `items.length` is not in any rewrite table in `fix.rs` — E013 states
    // the span and the replacement, and the engine applies it because the
    // diagnostic tagged it machine-applicable. This is the whole point of
    // the migration: a fix the fixer never had to learn.
    let src = "fn count(items: List[Int]) -> Int = items.length\n";
    let path = write_tmp("fix_engine_e013.almd", src);
    let out = Command::new(almide())
        .args(["fix", &path, "--json", "--dry-run"])
        .output()
        .unwrap();
    let v: serde_json::Value = serde_json::from_slice::<serde_json::Value>(&out.stdout).expect("valid json")["result"].clone();
    let applied = v["applied"].as_array().expect("applied array");
    assert_eq!(applied.len(), 1, "expected exactly one applied fix-it: {}", v);
    assert_eq!(applied[0]["code"], "E013");
    assert_eq!(applied[0]["applicability"], "machine-applicable");
    assert_eq!(applied[0]["replacement"], "list.len(items)");

    // And it really lands.
    let out = Command::new(almide()).args(["fix", &path]).output().unwrap();
    assert!(out.status.success(), "stderr:\n{}", String::from_utf8_lossy(&out.stderr));
    let after = std::fs::read_to_string(&path).unwrap();
    assert!(after.contains("list.len(items)"), "fix not applied:\n{}", after);
}

#[test]
fn fix_never_applies_a_suggestion_that_decides_for_the_author() {
    // A "did you mean?" rename is span-exact and would compile — and is
    // exactly the fix an unattended fixer must NOT make, because the edit
    // distance picked the name, not the author. It is reported as a
    // suggestion and the file is left alone.
    let src = "fn f(s: String) -> Int = string.lenn(s)\n";
    let path = write_tmp("fix_engine_suggestion.almd", src);
    let out = Command::new(almide())
        .args(["fix", &path, "--json", "--dry-run"])
        .output()
        .unwrap();
    let v: serde_json::Value = serde_json::from_slice::<serde_json::Value>(&out.stdout).expect("valid json")["result"].clone();
    assert_eq!(v["applied"].as_array().map(|a| a.len()), Some(0),
        "a maybe-incorrect fix was applied unattended: {}", v);
    let suggestions = v["suggestions"].as_array().expect("suggestions array");
    assert!(!suggestions.is_empty(), "the rename should be offered as a suggestion: {}", v);
    assert!(suggestions.iter().all(|s| s["applicability"] != "machine-applicable"),
        "suggestions must not be machine-applicable: {}", v);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), src, "file changed");
}

#[test]
fn fix_is_idempotent() {
    // Two runs, one result: the second pass must find nothing left to do.
    // A fixer that keeps rewriting its own output is a fixer that will
    // eventually rewrite something it shouldn't.
    let src = r#"
fn main() -> Unit = {
  var s = 0
  for i in 0 .. 4 { s = s + i }
  for j in 1 ..= 3 { s = s + j }
  println(int.to_string(s))
}
"#;
    let path = write_tmp("fix_idempotent.almd", src);
    let first = Command::new(almide()).args(["fix", &path]).output().unwrap();
    assert!(first.status.success(), "stderr:\n{}", String::from_utf8_lossy(&first.stderr));
    let after_first = std::fs::read_to_string(&path).unwrap();
    assert!(after_first.contains("0 ..< 4") && after_first.contains("1 ... 3"),
        "ranges not migrated:\n{}", after_first);

    let second = Command::new(almide())
        .args(["fix", &path, "--json"])
        .output()
        .unwrap();
    let v: serde_json::Value = serde_json::from_slice::<serde_json::Value>(&second.stdout).expect("valid json")["result"].clone();
    assert_eq!(v["changed"], false, "second run changed the file again: {}", v);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), after_first);
}

#[test]
fn fix_removes_return_keyword_iteratively() {
    // dojo / LLM habit: writes `return expr` from Go/Rust/JS. Parser only
    // surfaces the first `return` per file, so fix must iterate to sweep
    // multiple occurrences in one invocation.
    let src = r#"
fn is_positive(n: Int) -> Bool =
    if n > 0 then
        return true
    else
        return false

effect fn main() -> Unit = {
    println(if is_positive(5) then "yes" else "no")
}
"#;
    let path = write_tmp("fix_return.almd", src);
    let out = Command::new(almide()).args(["fix", &path]).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("Removed 2 `return`"),
        "expected 2 returns removed:\n{}", stderr);

    let after = std::fs::read_to_string(&path).unwrap();
    assert!(!after.contains("return "), "`return` not fully removed:\n{}", after);

    let (mut cmd, _td) = run_cmd();
    let run = cmd.args(["run", &path]).output().unwrap();
    assert!(run.status.success());
    let stdout = String::from_utf8_lossy(&run.stdout);
    assert!(stdout.contains("yes"), "expected 'yes', got:\n{}", stdout);
}

#[test]
fn fix_json_reports_manual_pending_with_diag_details() {
    let src = r#"
fn clamp(x: Int) -> Int = {
    let abs_x = int.abs(x)
}
"#;
    let path = write_tmp("fix_json_manual.almd", src);
    let out = Command::new(almide()).args(["fix", &path, "--json"]).output().unwrap();
    let v: serde_json::Value = serde_json::from_slice::<serde_json::Value>(&out.stdout).expect("valid json")["result"].clone();
    let manual = &v["manual_pending"];
    assert!(manual.is_array() && !manual.as_array().unwrap().is_empty());
    let d = &manual[0];
    assert_eq!(d["code"], "E001");
    assert!(d["line"].is_number());
    assert!(d["message"].as_str().unwrap().contains("type mismatch"));
    // `changed` is false because nothing was auto-applied.
    assert_eq!(v["changed"], false);
}

#[test]
fn fix_no_op_on_clean_file() {
    let path = write_tmp("fix_noop.almd", r#"
fn add(a: Int, b: Int) -> Int = a + b
"#);
    let out = Command::new(almide()).args(["fix", &path]).output().unwrap();
    assert!(out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    // no auto-fixes, no manual pointers
    assert!(!stderr.contains("Added `import"));
    assert!(!stderr.contains("manual application"));
}

#[test]
fn fix_exit_code_signals_manual_pending() {
    // Harness contract: exit 0 when the file is clean after auto-fixes,
    // exit 1 when manual work remains. Dry-run never exits dirty.
    let clean = write_tmp("fix_exit_clean.almd", "fn add(a: Int, b: Int) -> Int = a + b\n");
    let out = Command::new(almide()).args(["fix", &clean]).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "clean file should exit 0");

    // This file has an E001 Unit-leak that `almide fix` doesn't auto-apply.
    let dirty = write_tmp("fix_exit_dirty.almd", "fn f() -> Int = { let x = 1 }\n");
    let out = Command::new(almide()).args(["fix", &dirty]).output().unwrap();
    assert_eq!(out.status.code(), Some(1), "manual-pending file should exit 1");

    // Dry-run on dirty stays at 0.
    let out = Command::new(almide()).args(["fix", &dirty, "--dry-run"]).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "--dry-run never exits dirty");
}

#[test]
fn fix_rewrites_let_in_to_newline_chain() {
    // dojo 70b sum-digits pattern: OCaml-style `let x = expr\n  in <body>`.
    // After `almide fix`, the `in` keyword is gone and the body parses
    // as a newline-chained continuation.
    let src = r#"
fn sum_digits(n: Int) -> Int =
  let abs_n = int.abs(n)
  in if abs_n == 0 then 0
     else (abs_n % 10) + sum_digits(abs_n / 10)

effect fn main() -> Unit = {
  println(int.to_string(sum_digits(12345)))
}
"#;
    let path = write_tmp("fix_letin.almd", src);
    let out = Command::new(almide()).args(["fix", &path]).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("Removed") && stderr.contains("in` keyword"),
        "stderr:\n{}", stderr);

    let after = std::fs::read_to_string(&path).unwrap();
    assert!(!after.contains(" in if "), "`in` not removed:\n{}", after);
    assert!(after.contains("let abs_n = int.abs(n)"), "body lost:\n{}", after);
    assert!(after.contains("else (abs_n % 10) + sum_digits"), "tail lost:\n{}", after);

    // File must now type-check and run.
    let check = Command::new(almide()).args(["check", &path]).output().unwrap();
    assert!(check.status.success(),
        "check failed after fix:\n{}", String::from_utf8_lossy(&check.stderr));
    let (mut cmd, _td) = run_cmd();
    let run = cmd.args(["run", &path]).output().unwrap();
    assert!(run.status.success());
    let stdout = String::from_utf8_lossy(&run.stdout);
    assert!(stdout.contains("15"), "expected sum_digits(12345)=15, got:\n{}", stdout);
}

#[test]
fn fix_rewrites_comparison_calls_to_operators() {
    // dojo result-pipeline pattern: LLM writes `int.gt(n, 0)` expecting a
    // function-style comparison. Auto-rewrite to `n > 0` — same for lt /
    // gte / lte / eq / neq on int, float, string, bool.
    let src = r#"
fn is_positive(n: Int) -> Bool = int.gt(n, 0)
fn close_enough(a: Float, b: Float) -> Bool = float.lt(a, b)
fn is_even(n: Int) -> Bool = int.eq(n % 2, 0)
fn not_equal(a: Int, b: Int) -> Bool = int.neq(a, b)

effect fn main() -> Unit = {
    println(if is_positive(5) then "pos" else "neg")
    println(if is_even(4) then "even" else "odd")
}
"#;
    let path = write_tmp("fix_operator.almd", src);
    let out = Command::new(almide()).args(["fix", &path]).output().unwrap();
    assert!(out.status.success(),
        "fix failed:\n{}", String::from_utf8_lossy(&out.stderr));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("Rewrote 4 comparison"),
        "expected 4 rewrites:\n{}", stderr);

    let after = std::fs::read_to_string(&path).unwrap();
    assert!(after.contains("n > 0"), "gt not rewritten:\n{}", after);
    assert!(after.contains("a < b"), "lt not rewritten:\n{}", after);
    assert!(after.contains("n % 2 == 0"), "eq not rewritten:\n{}", after);
    assert!(after.contains("a != b"), "neq not rewritten:\n{}", after);
    assert!(!after.contains("int.gt"), "int.gt residue:\n{}", after);

    // File must now run.
    let (mut cmd, _td) = run_cmd();
    let run = cmd.args(["run", &path]).output().unwrap();
    assert!(run.status.success());
    let stdout = String::from_utf8_lossy(&run.stdout);
    assert!(stdout.contains("pos") && stdout.contains("even"),
        "run output unexpected:\n{}", stdout);
}

#[test]
fn fix_leaves_real_2arg_calls_alone() {
    // Sanity: don't rewrite calls that look like 2-arg fns but are NOT on
    // a known comparison-fn / module pair. A 2-arg list fn should be
    // untouched.
    let src = r#"
fn head_or_default(xs: List[Int], d: Int) -> Int = list.get(xs, 0) ?? d
"#;
    let path = write_tmp("fix_no_rewrite.almd", src);
    let out = Command::new(almide()).args(["fix", &path]).output().unwrap();
    assert!(out.status.success());
    let after = std::fs::read_to_string(&path).unwrap();
    assert!(after.contains("list.get(xs, 0) ?? d"), "unrelated fn clipped:\n{}", after);
}

#[test]
fn fix_does_not_touch_into_keyword_lookalike() {
    // Sanity: the `in` word-boundary check must not clip `into`, `in_foo`,
    // etc. This file has no let-in error but does have `into` as part of
    // an identifier; the fix should leave it untouched.
    let src = r#"
fn translate_into(n: Int) -> Int = n + 1

effect fn main() -> Unit = {
  let into = translate_into(5)
  println(int.to_string(into))
}
"#;
    let path = write_tmp("fix_into.almd", src);
    let out = Command::new(almide()).args(["fix", &path]).output().unwrap();
    assert!(out.status.success());
    let after = std::fs::read_to_string(&path).unwrap();
    assert!(after.contains("translate_into"), "`into` was clipped:\n{}", after);
}

// ---- the retired json.*/value.* aliases are GONE (see #1078) ----

#[test]
fn retired_aliases_no_longer_resolve() {
    // The E040 deprecation window closed (#1078): the aliases, the table, the
    // warning, and the `almide fix` rewrite were dropped together. Calling one
    // is now an ordinary undefined-function ERROR, not a warning — and the
    // survivor spelling still checks clean.
    let path = write_tmp("retired_alias_gone.almd", r#"import json

fn main() -> Unit = {
  let v = json.null()
  println(json.stringify(v))
}
"#);
    let out = Command::new(almide()).args(["check", &path]).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "retired alias json.null still resolves:\n{}", stderr);
    assert!(stderr.contains("E002"), "expected undefined-function E002:\n{}", stderr);
    assert!(!stderr.contains("E040"), "E040 is retired; nothing may emit it:\n{}", stderr);

    let survivor = write_tmp("retired_alias_survivor.almd", r#"import json

fn main() -> Unit = {
  let v = value.null()
  println(json.stringify(v))
}
"#);
    let out = Command::new(almide()).args(["check", &survivor]).output().unwrap();
    assert!(out.status.success(), "survivor spelling broke:\n{}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn fix_never_formats_a_parse_error_file_from_the_recovered_ast() {
    // #1077: parser recovery DROPS broken regions; formatting that AST and
    // writing it back deletes the user's code. AST-level fixes must wait
    // for a clean parse — the broken decl survives verbatim.
    let src = r#"import json

fn helper(x: Int) -> Int = x + )broken(

fn main() -> Unit = {
  println(json.stringify(json.null()))
}
"#;
    let path = write_tmp("fix_parse_error_no_loss.almd", src);
    let _ = Command::new(almide()).args(["fix", &path]).output().unwrap();
    let after = std::fs::read_to_string(&path).unwrap();
    assert!(after.contains(")broken("), "broken region deleted:\n{}", after);
    assert!(after.contains("fn helper"), "helper decl deleted:\n{}", after);
    // the deprecated call is intentionally NOT migrated while the parse is broken
    assert!(after.contains("json.null()"), "AST rewrite ran on a broken parse:\n{}", after);
}

/// #1263 guard: a string literal reprints its own SOURCE text, and an
/// interpolated string's cached text spans its `${…}` holes. A rewrite that
/// lands inside a hole must still reach the file — measured: without
/// `strip_literal_raw`, `fix` reported "Rewrote 1 comparison" and wrote back
/// `int.gt(a, b)` unchanged.
#[test]
fn fix_rewrite_inside_an_interpolation_hole_reaches_the_file() {
    let src = r#"
fn main() -> Unit = {
  let a = 3
  let b = 4
  println("cmp=${int.gt(a, b)}")
}
"#;
    let path = write_tmp("fix_interp_hole.almd", src);
    let out = Command::new(almide()).args(["fix", &path]).output().unwrap();
    assert!(out.status.success(), "fix failed:\n{}", String::from_utf8_lossy(&out.stderr));
    let after = std::fs::read_to_string(&path).unwrap();
    assert!(after.contains("${a > b}"), "hole not rewritten:\n{}", after);
    assert!(!after.contains("int.gt"), "int.gt residue inside the hole:\n{}", after);
}

#[test]
fn fix_rewrites_eager_unwrap_or_to_the_operator() {
    // ADR-0005 D4: both call shapes of the deprecated eager fallback become
    // `a ?? d` — the direct call and the pipe stage, option and result alike.
    let path = write_tmp("fix_unwrap_or.almd", r#"
fn f(x: Int) -> Int? = some(x)

fn main() -> Unit = {
  let a = option.unwrap_or(f(1), 0)
  let b = f(2) |> option.unwrap_or(9)
  let c = [1, 2] |> list.get(0) |> option.unwrap_or(7)
  let r: Result[Int, String] = ok(3)
  println("${a} ${b} ${c} ${result.unwrap_or(r, 0)}")
}
"#);
    let out = Command::new(almide()).args(["fix", &path]).output().unwrap();
    assert!(out.status.success(), "stderr:\n{}", String::from_utf8_lossy(&out.stderr));
    let after = std::fs::read_to_string(&path).unwrap();
    assert!(!after.contains("unwrap_or("), "eager call left behind:\n{after}");
    assert!(after.contains("let a = f(1) ?? 0"), "{after}");
    assert!(after.contains("let b = f(2) ?? 9"), "{after}");
    // The pipe binds looser than `??`'s left operand (#4319).
    assert!(after.contains("([1, 2] |> list.get(0)) ?? 7"), "{after}");
    assert!(after.contains("${r ?? 0}"), "{after}");
    let run = Command::new(almide()).args(["run", &path]).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&run.stdout).trim(), "1 2 1 3");
    let check = Command::new(almide()).args(["check", &path]).output().unwrap();
    let diag = String::from_utf8_lossy(&check.stderr);
    assert!(!diag.contains("E052"), "the rewritten file must not warn: {diag}");
}

#[test]
fn fix_parenthesizes_the_operator_where_the_call_was_a_primary() {
    // `??` is infix: as the object of `.0` or the left side of another `??`
    // the rewritten node needs the grouping the call form never did.
    let path = write_tmp("fix_unwrap_or_paren.almd", r#"
fn main() -> Unit = {
  let o2: (String, Int)? = some(("a", 1))
  let o3: Option[Option[String]] = some(none)
  println(option.unwrap_or(o2, ("", 0)).0)
  println(option.unwrap_or(o3, none) ?? "d")
}
"#);
    let out = Command::new(almide()).args(["fix", &path]).output().unwrap();
    assert!(out.status.success(), "stderr:\n{}", String::from_utf8_lossy(&out.stderr));
    let after = std::fs::read_to_string(&path).unwrap();
    assert!(after.contains("println((o2 ?? (\"\", 0)).0)"), "{after}");
    assert!(after.contains("println((o3 ?? none) ?? \"d\")"), "{after}");
    let run = Command::new(almide()).args(["run", &path]).output().unwrap();
    assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
    assert_eq!(String::from_utf8_lossy(&run.stdout).trim(), "a\nd");
}

/// #4319: a call argument lands next to an operator, and the call itself
/// may sit where only a tighter form re-parses. An operand that binds looser
/// than its slot is grouped — on either side of `??`, on either side of a
/// comparison, and under a prefix `not` — and the rewritten program computes
/// what the original did. Before the fix `option.unwrap_or(i, 0 - 1)` became
/// `i ?? 0 - 1`, i.e. `(i ?? 0) - 1`: every found index off by one.
#[test]
fn fix_groups_an_operand_that_binds_looser_than_its_operator() {
    let src = r#"
fn close_of(raw: String) -> Int = option.unwrap_or(string.index_of(raw, "]"), 0 - 1)
fn pick(flag: Bool, a: Int?, b: Int?) -> Int = option.unwrap_or(if flag then a else b, 2 + 3)
fn first_or(xs: List[Int], d: Int) -> Int = option.unwrap_or(xs |> list.get(0), d * 2 - 1)

fn main() -> Unit = {
  let c1 = close_of("abc")
  let c2 = close_of("a]")
  let c3 = close_of("ab]")
  let p1 = pick(true, none, some(1))
  let p2 = pick(false, none, some(1))
  let p3 = pick(true, some(4), none)
  let f1 = first_or([], 3)
  let f2 = first_or([9], 3)
  println("${c1} ${c2} ${c3} ${p1} ${p2} ${p3} ${f1} ${f2}")
}
"#;
    let expected = "-1 1 2 5 1 4 5 9";
    let path = write_tmp("fix_4319_unwrap_or_grouping.almd", src);
    let (mut cmd, _td) = run_cmd();
    let before = cmd.args(["run", &path]).output().unwrap();
    assert!(before.status.success(), "{}", String::from_utf8_lossy(&before.stderr));
    assert_eq!(String::from_utf8_lossy(&before.stdout).trim(), expected);

    let out = Command::new(almide()).args(["fix", &path]).output().unwrap();
    assert!(out.status.success(), "stderr:\n{}", String::from_utf8_lossy(&out.stderr));
    let after = std::fs::read_to_string(&path).unwrap();
    assert!(!after.contains("unwrap_or("), "eager call left behind:\n{after}");
    assert!(after.contains(r#"string.index_of(raw, "]") ?? (0 - 1)"#), "{after}");
    assert!(after.contains("?? (2 + 3)") && after.contains("(if flag"), "{after}");
    assert!(after.contains("(xs |> list.get(0)) ?? (d * 2 - 1)"), "{after}");
    let (mut cmd, _td) = run_cmd();
    let run = cmd.args(["run", &path]).output().unwrap();
    assert!(run.status.success(), "{after}\n{}", String::from_utf8_lossy(&run.stderr));
    assert_eq!(String::from_utf8_lossy(&run.stdout).trim(), expected, "the rewrite changed a value:\n{after}");
}

/// #4319, the sibling rewrite: `bool.eq(a or b, c)` is `(a or b) == c`, not
/// `a or b == c` (= `a or (b == c)`), and `not int.gt(x, y)` is `not (x > y)`.
#[test]
fn fix_groups_comparison_operands_and_the_comparison_itself() {
    let src = r#"
fn either_matches(a: Bool, b: Bool, c: Bool) -> Bool = bool.eq(a or b, c)
fn matches_either(a: Bool, b: Bool, c: Bool) -> Bool = bool.eq(c, a or b)
fn not_greater(x: Int, y: Int) -> Bool = not int.gt(x, y)

fn main() -> Unit = {
  println("${either_matches(true, false, false)} ${matches_either(false, true, false)} ${not_greater(1, 2)} ${not_greater(3, 2)}")
}
"#;
    let path = write_tmp("fix_4319_comparison_grouping.almd", src);
    let out = Command::new(almide()).args(["fix", &path]).output().unwrap();
    assert!(out.status.success(), "stderr:\n{}", String::from_utf8_lossy(&out.stderr));
    let after = std::fs::read_to_string(&path).unwrap();
    assert!(after.contains("(a or b) == c"), "{after}");
    assert!(after.contains("c == (a or b)"), "{after}");
    assert!(after.contains("not (x > y)"), "{after}");
    let (mut cmd, _td) = run_cmd();
    let run = cmd.args(["run", &path]).output().unwrap();
    assert!(run.status.success(), "{after}\n{}", String::from_utf8_lossy(&run.stderr));
    assert_eq!(String::from_utf8_lossy(&run.stdout).trim(), "false false true false", "{after}");
}

/// #3063: E041 on `x = f()`, `s.f = f()` and `xs[i] = f()` each carries the
/// `!` fix-it at an exact position. Like every E041 it is a SUGGESTION, not
/// machine-applicable (#1312: `!` is one of several legal consumptions, so
/// `almide fix` does not choose for the author). Applying the three
/// suggestions, as an IDE or model harness does, gives a file that checks
/// clean. Before #3063 the field and index forms had no diagnostic at all,
/// and the var form had no positioned fix.
#[test]
fn every_assignment_target_offers_the_positioned_bang_fix() {
    let src = r#"type Acc = { total: Int }

effect fn get() -> Int = 42

effect fn main() -> Unit = {
  var x = 0
  x = get()
  var acc = Acc { total: 0 }
  acc.total = get()
  var xs = [0, 0]
  xs[0] = get()
  println("${x} ${acc.total} ${xs}")
}
"#;
    let path = write_tmp("fix_e041_assign_targets.almd", src);
    let out = Command::new(almide()).args(["fix", &path, "--json", "--dry-run"]).output().unwrap();
    let v: serde_json::Value = serde_json::from_slice::<serde_json::Value>(&out.stdout).expect("valid json")["result"].clone();
    let sugg: Vec<_> = v["suggestions"].as_array().expect("suggestions array")
        .iter().filter(|a| a["code"] == "E041").cloned().collect();
    assert_eq!(sugg.len(), 3, "one positioned E041 fix per assignment target: {v}");
    assert!(sugg.iter().all(|a| a["replacement"] == "!" && a["col"] == a["end_col"]), "{v}");
    assert!(v["applied"].as_array().expect("applied").is_empty(), "E041 is never auto-applied (#1312): {v}");

    // Apply the suggestions (1-based line/col insertion points).
    let mut lines: Vec<String> = src.lines().map(str::to_string).collect();
    for a in &sugg {
        let (line, col) = (a["line"].as_u64().unwrap() as usize, a["col"].as_u64().unwrap() as usize);
        lines[line - 1].insert(col - 1, '!');
    }
    let fixed = lines.join("\n") + "\n";
    for line in ["x = get()!", "acc.total = get()!", "xs[0] = get()!"] {
        assert!(fixed.contains(line), "`{line}` not produced:\n{fixed}");
    }
    let fixed_path = write_tmp("fix_e041_assign_targets_fixed.almd", &fixed);
    let check = Command::new(almide()).args(["check", &fixed_path]).output().unwrap();
    assert!(check.status.success(), "the fixed file must check clean:\n{}\n{fixed}", String::from_utf8_lossy(&check.stderr));
}

/// #3085: every deprecated stdlib synonym is rewritten by `almide fix` in all
/// three call spellings — the direct call, the pipe stage and the method form
/// — including for a Tier-1 module used without an import (`matrix`). Before
/// this, the fix engine (which canonicalizes with no stdlib modules
/// registered) saw no `@deprecated` marker on any stdlib fn, so even #1735's
/// `string.length` rewrite never applied.
#[test]
fn fix_rewrites_every_deprecated_stdlib_synonym_in_every_call_form() {
    let path = write_tmp("fix_stdlib_synonyms_3085.almd", r#"fn main() -> Unit = {
  let xs = [1, 2, 3]
  println(int.to_string(list.length(xs)))
  println(int.to_string(xs |> list.length))
  println(int.to_string(xs.length()))
  println(int.to_string(string.length("abc")))
  let m = matrix.from_lists([[1.0, 2.0]])
  println(float.to_string(matrix.row_dot(m, 0, [1.0, 1.0])))
  println(int.to_string(matrix.cols(matrix.concat_cols_many([m, m]))))
}
"#);
    let out = Command::new(almide()).args(["fix", &path]).output().unwrap();
    assert!(out.status.success(), "stderr:\n{}", String::from_utf8_lossy(&out.stderr));
    let after = std::fs::read_to_string(&path).unwrap();
    assert_eq!(after, r#"fn main() -> Unit = {
  let xs = [1, 2, 3]
  println(int.to_string(list.len(xs)))
  println(int.to_string(xs |> list.len))
  println(int.to_string(xs.len()))
  println(int.to_string(string.len("abc")))
  let m = matrix.from_lists([[1.0, 2.0]])
  println(float.to_string(matrix.dot_row(m, 0, [1.0, 1.0])))
  println(int.to_string(matrix.cols(matrix.concat_cols([m, m]))))
}
"#);
    let check = Command::new(almide()).args(["check", &path]).output().unwrap();
    let stderr = String::from_utf8_lossy(&check.stderr);
    assert!(check.status.success() && !stderr.contains("E052"), "still warns after fix:\n{stderr}");
}

/// A project `app` depending by path on a package `deplib` whose
/// `src/common.almd` is `common_src`. Returns the app dir.
fn dep_project(name: &str, common_src: &str, main: &str) -> std::path::PathBuf {
    let root = std::env::temp_dir().join(format!("almide-fix-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (dep, app) = (root.join("dep"), root.join("app"));
    std::fs::create_dir_all(dep.join("src")).unwrap();
    std::fs::create_dir_all(&app).unwrap();
    std::fs::write(dep.join("almide.toml"), "[package]\nname = \"deplib\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = [\"IO.stdout\"]\n").unwrap();
    std::fs::write(dep.join("src").join("common.almd"), common_src).unwrap();
    std::fs::write(
        app.join("almide.toml"),
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\ndeplib = { path = \"../dep\" }\n\n[permissions]\nallow = [\"IO.stdout\"]\n",
    )
    .unwrap();
    std::fs::write(app.join("main.almd"), main).unwrap();
    app
}

/// #4318: a selective import of a package submodule whose names are called
/// bare is USED. E060 must not fire on it, and `almide fix` must not delete
/// it — before the fix both lines went, and every bare call became E002.
/// The plain `import deplib.common` beside it is unused and may go; the
/// selective one alone must keep the program checking and running.
#[test]
fn fix_keeps_a_selective_import_whose_names_are_called() {
    let common = "fn items() -> Int = 1\nfn sep() -> Int = 2\n";
    for (label, main) in [
        (
            "pair",
            "import deplib.common\nimport deplib.common.{ items, sep }\n\neffect fn main() -> Unit = println(\"${items() + sep()}\")\n",
        ),
        (
            "selective-only",
            "import deplib.common.{ items, sep }\n\neffect fn main() -> Unit = println(\"${items() + sep()}\")\n",
        ),
    ] {
        let app = dep_project(&format!("4318-{label}"), common, main);
        let check = Command::new(almide()).args(["check", "main.almd"]).current_dir(&app).output().unwrap();
        let check_text = format!("{}{}", String::from_utf8_lossy(&check.stdout), String::from_utf8_lossy(&check.stderr));
        assert!(check.status.success(), "{label}: before fix:\n{check_text}");
        // With the selective import alone, nothing is unused.
        if label != "pair" {
            assert!(!check_text.contains("E060"), "{label}: E060 on a used selective import:\n{check_text}");
        }

        let fix = Command::new(almide()).args(["fix", "main.almd"]).current_dir(&app).output().unwrap();
        let after = std::fs::read_to_string(app.join("main.almd")).unwrap();
        assert!(fix.status.success(), "{label}: fix failed:\n{}\n{after}", String::from_utf8_lossy(&fix.stderr));
        assert!(after.contains("import deplib.common.{"), "{label}: the used selective import was deleted:\n{after}");
        let recheck = Command::new(almide()).args(["check", "main.almd"]).current_dir(&app).output().unwrap();
        let recheck_text = String::from_utf8_lossy(&recheck.stderr);
        assert!(recheck.status.success() && !recheck_text.contains("E002"), "{label}: fixed file does not check:\n{recheck_text}\n{after}");
        assert!(!recheck_text.contains("E060"), "{label}: an import is still reported unused after fix:\n{recheck_text}\n{after}");
        let run = Command::new(almide())
            .args(["run", "main.almd"])
            .current_dir(&app)
            .env("ALMIDE_RUN_PROJECT_DIR", app.join("run"))
            .output()
            .unwrap();
        assert_eq!(String::from_utf8_lossy(&run.stdout).trim(), "3", "{label}:\n{}\n{after}", String::from_utf8_lossy(&run.stderr));
    }
}

/// Every character E101 refuses raw, spelled as an escape, in plain and
/// interpolated literals — the payload the #4320 property below carries
/// through each fix shape.
const HIDDEN_ESCAPES: &str = r#"\x1b[2m|\u{7f}|\u{85}|\u{200b}|\u{202e}|\u{2028}|\u{e0041}|\r|\t|\\|\${x}|\x1b[0m"#;

/// Every string literal's decoded value, sorted, via the compiler's own
/// lexer + parser. A recovered parse (the E031 shape before its fix) still
/// decodes every literal; whether the text parses CLEANLY is asserted by
/// the caller on the fixed side.
fn literal_values(src: &str) -> Vec<String> {
    use almide::ast::{ExprKind, StringPart};
    let mut parser = almide::parser::Parser::new(almide::lexer::Lexer::tokenize(src));
    let mut program = parser.parse().expect("parses");
    let mut out = Vec::new();
    almide::ast::visit_exprs_mut(&mut program, &mut |e: &mut almide::ast::Expr| match &e.kind {
        ExprKind::String { value, .. } => out.push(value.clone()),
        ExprKind::InterpolatedString { parts, .. } => {
            for p in parts {
                if let StringPart::Lit { value } = p {
                    out.push(value.clone());
                }
            }
        }
        _ => {}
    });
    out.sort();
    out
}

/// #4320, as a property over the fix shapes: whichever fix `almide fix`
/// applies — an engine fix-it (E060 import removal, E031 range migration) or
/// an AST re-render (`option.unwrap_or` → `??`, `int.gt` → `>`) — the
/// output (1) holds no raw character E101 refuses, (2) re-checks clean, and
/// (3) decodes every string literal to the bytes it decoded to before. The
/// re-render case is the one that wrote a raw ESC: it dropped every
/// literal's spelling and printed the decoded value back verbatim.
#[test]
fn fix_output_rechecks_clean_and_preserves_string_literal_bytes() {
    let payload = HIDDEN_ESCAPES;
    let shapes: &[(&str, &str)] = &[
        ("unused-import", "import json\n\neffect fn main() -> Unit = {\n  let x = 1\n  println(\"PAY\")\n  println(\"PAY ${x} PAY\")\n}\n"),
        ("range", "effect fn main() -> Unit = {\n  var s = 0\n  for i in 0 .. 3 { s = s + i }\n  let x = s\n  println(\"PAY\")\n  println(\"PAY ${x} PAY\")\n}\n"),
        ("unwrap-or", "effect fn main() -> Unit = {\n  let x = option.unwrap_or(some(1), 2)\n  println(\"PAY\")\n  println(\"PAY ${option.unwrap_or(some(x), 3)} PAY\")\n}\n"),
        ("comparison", "effect fn main() -> Unit = {\n  let x = if int.gt(2, 1) then 1 else 0\n  println(\"PAY\")\n  println(\"PAY ${x} PAY\")\n}\n"),
    ];
    for (label, shape) in shapes {
        let src = shape.replace("PAY", payload);
        let path = write_tmp(&format!("fix_4320_{label}.almd"), &src);
        let out = Command::new(almide()).args(["fix", &path]).output().unwrap();
        let after = std::fs::read_to_string(&path).unwrap();
        assert!(out.status.success(), "{label}: {}\n{after}", String::from_utf8_lossy(&out.stderr));
        assert_ne!(after, src, "{label}: the shape no longer triggers a fix — the property is not exercised");
        assert!(
            !after.chars().any(almide::lexer::is_hidden_source_char),
            "{label}: a raw hidden character was written:\n{}",
            after.escape_debug()
        );
        let check = Command::new(almide()).args(["check", &path]).output().unwrap();
        let check_err = String::from_utf8_lossy(&check.stderr);
        assert!(check.status.success() && !check_err.contains("error["), "{label}: fixed file does not re-check:\n{check_err}\n{after}");
        assert_eq!(literal_values(&src), literal_values(&after), "{label}: a literal changed bytes:\n{after}");
    }
}

/// #4320, the reported shape end to end: the rewritten file runs and prints
/// the same bytes as the original, and a plain literal keeps its spelling.
#[test]
fn fix_keeps_escaped_control_characters_escaped() {
    let src = "import json\n\neffect fn main() -> Unit = {\n  let d = \"x\"\n  println(\"\\x1b[1mbold\\x1b[0m\")\n  println(\"\\x1b[2m  sub: ${option.unwrap_or(some(d), \"y\")}\\x1b[0m\")\n}\n";
    let path = write_tmp("fix_4320_escape_spelling.almd", src);
    let (mut cmd, _td) = run_cmd();
    let before = cmd.args(["run", &path]).output().unwrap();
    assert!(before.status.success(), "{}", String::from_utf8_lossy(&before.stderr));

    let out = Command::new(almide()).args(["fix", &path]).output().unwrap();
    let after = std::fs::read_to_string(&path).unwrap();
    assert!(out.status.success(), "{}\n{after}", String::from_utf8_lossy(&out.stderr));
    assert!(!after.contains("unwrap_or(") && !after.contains("import json"), "fixes not applied:\n{after}");
    assert!(after.contains(r#"println("\x1b[1mbold\x1b[0m")"#), "plain literal lost its spelling:\n{after}");
    assert!(!after.contains('\u{1b}'), "raw ESC written:\n{}", after.escape_debug());

    let (mut cmd, _td) = run_cmd();
    let run = cmd.args(["run", &path]).output().unwrap();
    assert!(run.status.success(), "{}\n{after}", String::from_utf8_lossy(&run.stderr));
    assert_eq!(run.stdout, before.stdout, "the fixed program prints different bytes:\n{after}");
}

/// The #4589 layout: a package `app` with a path dependency `dep`, and a self
/// import read only through `<alias>.<top-level let>`. Returns the repo root
/// (the directory ABOVE both packages).
fn self_alias_project(label: &str, main: &str) -> std::path::PathBuf {
    let root = std::env::temp_dir().join(format!("almide-fix-4589-{label}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let write = |rel: &str, body: &str| {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, body).unwrap();
    };
    write("dep/almide.toml", "[package]\nname = \"dep\"\nversion = \"0.1.0\"\n");
    write("dep/src/mod.almd", "pub fn twice(n: Int) -> Int = n * 2\n");
    write(
        "app/almide.toml",
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\ndep = { path = \"../dep\" }\n\n[permissions]\nallow = [\"IO.stdout\"]\n",
    );
    write("app/src/table.almd", "pub let CODES = \"0123\"\n");
    write("app/src/other.almd", "pub let NAME = \"other\"\n");
    write("app/src/main.almd", main);
    root
}

/// #4589: run from OUTSIDE the package directory, the path dependency does
/// not resolve, the program is checked without its modules, and the E060
/// fix-it used to delete `import self.table as t` although `t.CODES` is read.
/// Checked without its modules, no import may be judged unused: the fix
/// leaves the import, and the file still checks from the package directory.
#[test]
fn fix_from_outside_the_package_keeps_a_used_self_alias_import() {
    let main = "import dep\nimport self.table as t\n\neffect fn main() -> Unit = {\n  println(\"${dep.twice(string.len(t.CODES))}\")\n}\n";
    let root = self_alias_project("outside", main);
    let fix = Command::new(almide()).args(["fix", "app/src/main.almd"]).current_dir(&root).output().unwrap();
    let after = std::fs::read_to_string(root.join("app/src/main.almd")).unwrap();
    assert!(
        after.contains("import self.table as t"),
        "the used self import was deleted:\n{}\n{after}",
        String::from_utf8_lossy(&fix.stdout)
    );
    let check = Command::new(almide()).args(["check", "src/main.almd"]).current_dir(root.join("app")).output().unwrap();
    let text = format!("{}{}", String::from_utf8_lossy(&check.stdout), String::from_utf8_lossy(&check.stderr));
    assert!(check.status.success(), "the file no longer checks from its package:\n{text}\n{after}");
    assert!(!text.contains("E060"), "a used import is reported unused from its package:\n{text}");
}

/// The control for the test above: inside the package directory the imports
/// resolve, and a self import nothing reads is still unused — reported and
/// removed by `almide fix` — while the one read through `t.CODES` stays.
#[test]
fn fix_inside_the_package_still_removes_an_unused_self_import() {
    let main = "import dep\nimport self.table as t\nimport self.other as unread\n\neffect fn main() -> Unit = {\n  println(\"${dep.twice(string.len(t.CODES))}\")\n}\n";
    let root = self_alias_project("inside", main);
    let app = root.join("app");
    let fix = Command::new(almide()).args(["fix", "src/main.almd"]).current_dir(&app).output().unwrap();
    let after = std::fs::read_to_string(app.join("src/main.almd")).unwrap();
    assert!(fix.status.success(), "fix failed:\n{}\n{after}", String::from_utf8_lossy(&fix.stderr));
    assert!(after.contains("import self.table as t\n"), "the used self import was deleted:\n{after}");
    assert!(!after.contains("as unread"), "the unused self import was kept:\n{after}");
    let check = Command::new(almide()).args(["check", "src/main.almd"]).current_dir(&app).output().unwrap();
    assert!(check.status.success(), "fixed file does not check:\n{}\n{after}", String::from_utf8_lossy(&check.stderr));
}

/// #4608: the E060 fix-it deletes each unused import's whole line, newline
/// included, so the fixed file is what `almide fmt` writes. Two adjacent
/// unused imports used to leave two empty lines behind, and `fmt --check`
/// failed straight after `fix`. The negative half: a kept import's blank
/// line, the author's, survives the fix.
#[test]
fn fix_deletes_the_lines_of_adjacent_unused_imports() {
    let td = tempfile::TempDir::new().expect("tempdir");
    let path = td.path().join("main.almd");
    let program = "import json\nimport regex\nimport url\n\nfn main() -> Unit = println(json.stringify(value.int(1)))\n";
    std::fs::write(&path, program).unwrap();
    let fix = Command::new(almide()).args(["fix", "main.almd"]).current_dir(td.path()).output().unwrap();
    let after = std::fs::read_to_string(&path).unwrap();
    assert!(fix.status.success(), "fix failed:\n{}\n{after}", String::from_utf8_lossy(&fix.stderr));
    assert_eq!(after, "import json\n\nfn main() -> Unit = println(json.stringify(value.int(1)))\n");
    let fmt = Command::new(almide()).args(["fmt", "--check", "main.almd"]).current_dir(td.path()).output().unwrap();
    assert!(fmt.status.success(), "fmt --check fails after fix:\n{}{}\n{after}", String::from_utf8_lossy(&fmt.stdout), String::from_utf8_lossy(&fmt.stderr));

    let kept = "import json\n\nimport regex\nfn main() -> Unit = println(json.stringify(value.int(1)))\n";
    std::fs::write(&path, kept).unwrap();
    let fix = Command::new(almide()).args(["fix", "main.almd"]).current_dir(td.path()).output().unwrap();
    let after = std::fs::read_to_string(&path).unwrap();
    assert!(fix.status.success(), "fix failed:\n{}\n{after}", String::from_utf8_lossy(&fix.stderr));
    assert_eq!(after, "import json\n\nfn main() -> Unit = println(json.stringify(value.int(1)))\n", "the kept import's blank line went");

    // Every import unused: the blank line that separated the block from the
    // code would start the file, which `almide fmt` never writes.
    let none_used = "import json\nimport regex\n\nfn main() -> Unit = println(\"hi\")\n";
    std::fs::write(&path, none_used).unwrap();
    let fix = Command::new(almide()).args(["fix", "main.almd"]).current_dir(td.path()).output().unwrap();
    let after = std::fs::read_to_string(&path).unwrap();
    assert!(fix.status.success(), "fix failed:\n{}\n{after}", String::from_utf8_lossy(&fix.stderr));
    assert_eq!(after, "fn main() -> Unit = println(\"hi\")\n");
    let fmt = Command::new(almide()).args(["fmt", "--check", "main.almd"]).current_dir(td.path()).output().unwrap();
    assert!(fmt.status.success(), "fmt --check fails after fix:\n{}{}\n{after}", String::from_utf8_lossy(&fmt.stdout), String::from_utf8_lossy(&fmt.stderr));
}

#[test]
fn fix_keeps_every_comment_when_a_rewrite_would_reprint_the_file() {
    let src = "fn g(x: Int) -> Int =\n  // why the body is x\n  // and a second line\n  x\n\nfn k(x: Option[Int]) -> Int = x |> option.unwrap_or(0)\n\nfn s(a: Int?, b: Int?) -> Int = a ?? 0 - b ?? 0\n";
    let path = write_tmp("fix_keeps_comments.almd", src);
    let out = Command::new(almide()).args(["fix", &path]).output().unwrap();
    let after = std::fs::read_to_string(&path).unwrap();
    for comment in ["// why the body is x", "// and a second line"] {
        assert!(after.contains(comment), "fix dropped `{comment}`:\n{after}\nstderr:\n{}", String::from_utf8_lossy(&out.stderr));
    }
    assert!(after.contains("(a ?? 0) - (b ?? 0)"), "the dialect-16 regrouping was not applied:\n{after}");
}
