use std::process::Command;

fn almide() -> &'static str {
    env!("CARGO_BIN_EXE_almide")
}

fn check(file: &str) -> (bool, String) {
    let out = Command::new(almide())
        .args(["check", file])
        .output()
        .expect("run almide check");
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    (out.status.success(), combined)
}

fn write_tmp(name: &str, body: &str) -> String {
    let path = format!("{}/{}", std::env::temp_dir().display(), name);
    std::fs::write(&path, body).unwrap();
    path
}

#[test]
fn e002_stdlib_alias_emits_try_snippet() {
    let p = write_tmp("try_e002_alias.almd", r#"
fn main() -> String = {
    string.to_uppercase("hi")
}
"#);
    let (ok, out) = check(&p);
    assert!(!ok);
    assert!(out.contains("error[E002]"), "out:\n{}", out);
    assert!(out.contains("try:"), "missing try: section\n{}", out);
    assert!(out.contains("string.to_upper"), "try: body missing\n{}", out);
}

#[test]
fn e002_fuzzy_match_emits_try_snippet() {
    let p = write_tmp("try_e002_fuzzy.almd", r#"
fn main() -> List[Int] = {
    let xs = [1, 2, 3]
    list.maps(xs, (x) => x + 1)
}
"#);
    let (ok, out) = check(&p);
    assert!(!ok);
    assert!(out.contains("error[E002]"), "out:\n{}", out);
    assert!(out.contains("try:"), "missing try:\n{}", out);
    assert!(out.contains("list.map"), "try: body missing\n{}", out);
}

#[test]
fn e002_method_call_emits_try_snippet() {
    let p = write_tmp("try_e002_method.almd", r#"
fn main() -> String = {
    let s = "hi"
    s.to_uppercase()
}
"#);
    let (ok, out) = check(&p);
    assert!(!ok);
    assert!(out.contains("error[E002]"), "out:\n{}", out);
    assert!(out.contains("try:"), "missing try:\n{}", out);
    assert!(out.contains("string.to_upper(x)"), "try: body missing\n{}", out);
}

#[test]
fn e003_undefined_module_emits_import_snippet() {
    let p = write_tmp("try_e003_import.almd", r#"
fn main() -> String = {
    json.to_string([1, 2, 3])
}
"#);
    let (ok, out) = check(&p);
    assert!(!ok);
    assert!(out.contains("error[E003]"), "out:\n{}", out);
    assert!(out.contains("try:"), "missing try:\n{}", out);
    assert!(out.contains("import json"), "try: body missing\n{}", out);
}

#[test]
fn let_in_across_newline_triggers_letin_diagnostic() {
    let p = write_tmp("try_letin_newline.almd", r#"
fn sum_digits(n: Int) -> Int =
  let abs_n = int.abs(n)
  in if abs_n == 0 then 0
     else (abs_n % 10) + sum_digits(abs_n / 10)
"#);
    let (ok, out) = check(&p);
    assert!(!ok);
    assert!(out.contains("`let ... in <expr>` is OCaml/Haskell syntax"),
        "let-in detection didn't fire across newline:\n{}", out);
    assert!(out.contains("try: delete the highlighted text (machine-applicable"),
        "missing machine-applicable deletion fix-it:\n{}", out);
    assert!(!out.contains("error[E001]"),
        "the E049 fix-it already repairs the body; an E001 on it is a cascade:\n{}", out);
    assert!(out.contains("1 error(s) found"), "{}", out);
}

#[test]
fn e009_let_reassign_emits_var_snippet() {
    let p = write_tmp("try_e009.almd", r#"
effect fn main() -> Unit = {
    let counter = 0
    counter = counter + 1
    println(int.to_string(counter))
}
"#);
    let (ok, out) = check(&p);
    assert!(!ok);
    assert!(out.contains("error[E009]"), "out:\n{}", out);
    assert!(out.contains("try:"), "missing try:\n{}", out);
    assert!(out.contains("var counter ="), "try: body missing\n{}", out);
}

#[test]
fn e001_fn_body_trailing_let_emits_specialized_snippet() {
    let p = write_tmp("try_e001_fn_trailing_let.almd", r#"
fn sum_digits(n: Int) -> Int = {
    let abs_n = int.abs(n)
}
"#);
    let (ok, out) = check(&p);
    assert!(!ok);
    assert!(out.contains("error[E001]"), "out:\n{}", out);
    assert!(out.contains("type mismatch in fn 'sum_digits'"), "out:\n{}", out);
    assert!(out.contains("try:"), "missing try:\n{}", out);
    assert!(out.contains("let abs_n = ..."), "not specialized:\n{}", out);
    assert!(out.contains("abs_n                         // <-- add this line"),
        "missing concrete tail:\n{}", out);
    assert!(out.contains("returns Int"), "type missing:\n{}", out);
}

#[test]
fn e001_if_arm_assign_specializes_with_var_name() {
    let p = write_tmp("try_e001_if_arm.almd", r#"
fn clamp(x: Int, lo: Int, hi: Int) -> Int = {
    var val = x
    if val < lo then { val = lo } else val
}
"#);
    let (ok, out) = check(&p);
    assert!(!ok);
    assert!(out.contains("error[E001]"), "out:\n{}", out);
    assert!(out.contains("in if branches"), "if-branches context missing:\n{}", out);
    assert!(out.contains("the then-arm is `val = ...`"),
        "then-arm attribution missing:\n{}", out);
    assert!(out.contains("let new_val = if cond then <new-value-for-val> else val"),
        "specialized rebinding snippet missing:\n{}", out);
}

#[test]
fn e001_fn_body_non_let_uses_generic_fallback() {
    let p = write_tmp("try_e001_fn_generic.almd", r#"
fn returns_int() -> Int = {
    println("side effect")
}
"#);
    let (ok, out) = check(&p);
    assert!(!ok);
    assert!(out.contains("error[E001]"), "out:\n{}", out);
    assert!(out.contains("try:"), "missing try:\n{}", out);
    assert!(out.contains("fn body ends with a statement"), "generic body missing:\n{}", out);
    assert!(out.contains("evaluates to Int"), "type missing:\n{}", out);
}

#[test]
fn e004_arg_count_emits_sig_placeholder() {
    let p = write_tmp("try_e004.almd", r#"
fn greet(xs: List[String]) -> String = {
    list.join(xs)
}
"#);
    let (ok, out) = check(&p);
    assert!(!ok);
    assert!(out.contains("error[E004]"), "out:\n{}", out);
    assert!(out.contains("try:"), "missing try:\n{}", out);
    assert!(out.contains("<xs: List["), "first placeholder missing\n{}", out);
    assert!(out.contains("<sep: "), "second placeholder missing\n{}", out);
}

#[test]
fn int_sqrt_hallucination_emits_conversion_snippet() {
    let p = write_tmp("try_int_sqrt.almd", r#"
fn is_prime(n: Int) -> Bool = {
    let limit = int.sqrt(n)
    true
}
"#);
    let (ok, out) = check(&p);
    assert!(!ok);
    assert!(out.contains("error[E002]"), "out:\n{}", out);
    assert!(out.contains("math.sqrt(float.from(n))"), "conversion snippet missing:\n{}", out);
    assert!(out.contains("int.from_saturating(root_f)"), "convert-back snippet missing:\n{}", out);
}

#[test]
fn int_comparison_fn_hallucination_emits_operator_snippet() {
    let p = write_tmp("try_int_gt.almd", r#"
fn positive(n: Int) -> Bool =
    int.gt(n, 0)
"#);
    let (ok, out) = check(&p);
    assert!(!ok);
    assert!(out.contains("error[E002]"), "out:\n{}", out);
    assert!(out.contains("a > b"), "operator hint missing:\n{}", out);
    assert!(out.contains("int.gt(a, b)   →  a > b"), "mapping table missing:\n{}", out);
}

#[test]
fn e002_freetext_alias_suppresses_try_snippet() {
    let p = write_tmp("try_e002_freetext.almd", r#"
fn main() -> Bool = {
    string.all("hello", (c) => c == "l")
}
"#);
    let (ok, out) = check(&p);
    assert!(!ok);
    assert!(out.contains("error[E002]"), "out:\n{}", out);
    assert!(out.contains("Did you mean `string.to_list + list.all`"), "hint missing\n{}", out);
    assert!(!out.contains("try:"), "try: must be suppressed for free-text alias\n{}", out);
}

#[test]
fn list_rest_pattern_hints_at_two_dot_spelling() {
    let p = write_tmp("try_rest_pattern_dotdotdot.almd", r#"
fn sum(xs: List[Int]) -> Int =
    match xs {
        [] => 0,
        [head, ...tail] => head + sum(tail),
    }
"#);
    let (_, out) = check(&p);
    assert!(out.contains("TWO dots"), "two-dot hint missing:\n{}", out);
    assert!(out.contains("[h, ..t]"), "supported spelling missing:\n{}", out);

    let ok_p = write_tmp("try_rest_pattern_dotdot.almd", r#"
fn sum(xs: List[Int]) -> Int =
    match xs {
        [] => 0,
        [head, ..tail] => head + sum(tail),
    }

fn main() -> Unit = println(int.to_string(sum([1, 2, 3])))
"#);
    let (ok, out) = check(&ok_p);
    assert!(ok, "two-dot rest must check clean:\n{}", out);
}

#[test]
fn cons_pattern_hints_at_idiomatic_recursion() {
    let p = write_tmp("try_cons_pattern.almd", r#"
fn sum(xs: List[Int]) -> Int =
    match xs {
        [] => 0,
        head :: tail => head + sum(tail),
    }
"#);
    let (_, out) = check(&p);
    assert!(out.contains("cons pattern") && out.contains("Haskell/OCaml/Elm"),
        "cons-pattern attribution missing:\n{}", out);
    assert!(out.contains("list.first") && out.contains("list.drop"),
        "idiomatic fix hint missing:\n{}", out);
}

#[test]
fn while_do_done_emits_recursion_and_while_alternatives() {
    let p = write_tmp("try_whiledo.almd", r#"
fn run(n: Int) -> Int =
  while n > 0 do
    n = n - 1
  done
"#);
    let (_, out) = check(&p);
    assert!(out.contains("Pascal/Ruby syntax"),
        "while-do detection missing:\n{}", out);
    assert!(out.contains("var i = 0"), "while-var form missing:\n{}", out);
    assert!(out.contains("recursion"), "recursion form missing:\n{}", out);
    assert!(out.contains("fn loop"), "recursion scaffold missing:\n{}", out);
}

#[test]
fn misplaced_test_keyword_emits_harness_hint() {
    let p = write_tmp("try_test_cascade.almd", r#"
type MyList = {
    head: Int,
    tail: Int
}

fn make() -> MyList = MyList { head: 1, tail: 2

test "mine" {
    make()
}
"#);
    let (ok, out) = check(&p);
    assert!(!ok);
    assert!(out.contains("top-level form"),
        "test-cascade hint missing:\n{}", out);
    assert!(out.contains("harness-submitted code"),
        "harness hint missing:\n{}", out);
}
