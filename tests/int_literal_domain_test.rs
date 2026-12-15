use std::process::Command;

fn almide() -> &'static str {
    env!("CARGO_BIN_EXE_almide")
}

fn check(dir: &std::path::Path, source: &str) -> String {
    let file = dir.join("lit.almd");
    std::fs::write(&file, source).expect("write fixture");
    let out = Command::new(almide())
        .arg("check")
        .arg(&file)
        .output()
        .expect("run almide check");
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

fn body(binding: &str) -> String {
    format!("fn main() -> Unit = {{\n  {binding}\n  println(\"done\")\n}}\n")
}

const REJECTED: &[(&str, &str)] = &[
    ("let a: Int = 9223372036854775808", "would silently fold to 0"),
    ("let a: Int8 = 128", "would silently fold to 0"),
    ("let a: UInt8 = 256", "would silently fold to 0"),
    ("let a: UInt32 = 4294967296", "would silently fold to 0"),
    ("let a: UInt64 = 99999999999999999999999", "would silently fold to 0"),
    (
        "let a: Int = 99999999999999999999999999999999999999999999",
        "would silently fold to 0",
    ),
    (
        "let a: UInt64 = -99999999999999999999999999999999999999999999",
        "has no negative values at all",
    ),
    ("let a: UInt64 = -5", "has no negative values at all"),
    ("let a: UInt8 = -1", "has no negative values at all"),
    ("let a: UInt16 = -32768", "has no negative values at all"),
    ("let a: UInt32 = -1", "has no negative values at all"),
    ("let a: UInt8 = -200", "has no negative values at all"),
    ("let a: UInt64 = 18446744073709551616", "would silently fold to 0 here"),
    ("let a: Int8 = -(300)", "would silently fold to 0"),
    ("let a: Int8 = --300", "would silently fold to 0"),
    ("let a: Int8 = -(-300)", "would silently fold to 0"),
    ("let a: Int = --9223372036854775808", "would silently fold to 0"),
    ("let a: UInt8 = ---5", "has no negative values at all"),
];

const ACCEPTED: &[&str] = &[
    "let a: UInt8 = 255",
    "let a: UInt16 = 65535",
    "let a: UInt32 = 4294967295",
    "let a: UInt64 = 9223372036854775807",
    "let a: UInt64 = 9223372036854775808",
    "let a: UInt64 = 18446744073709551615",
    "let a: UInt64 = 0x8000000000000000",
    "let a: UInt8 = -0",
    "let a: UInt32 = -0",
    "let a: UInt64 = -0",
    "let a: Int8 = -128",
    "let a: Int16 = -32768",
    "let a: Int32 = -2147483648",
    "let a: Int64 = -9223372036854775808",
    "let a: Int = -9223372036854775808",
    "let a: Int8 = 127",
    "let a: Int = 9223372036854775807",
    "let a: UInt64 = 0x7FFFFFFFFFFFFFFF",
    "let a: UInt8 = 0xFF",
    "let a: UInt64 = 9_223_372_036_854_775_807",
    "let a: UInt64 = 0x7FFF_FFFF_FFFF_FFFF",
    "let a: Int = 1_000",
    "let a: Int8 = -(128)",
    "let a: Int8 = --127",
    "let a: Int8 = ---128",
    "let a: UInt8 = --5",
    "let a: Int = --9223372036854775807",
];

const MUST_NOT_SILENTLY_COMPILE: &[&str] = &[
    "let a: Int = 99999999999999999999999999999999999999999999",
    "let a: Int = 0x",
];

#[test]
fn each_deviation_gets_its_own_hint() {
    let dir = tempfile::tempdir().expect("tempdir");
    for (binding, expected_hint) in REJECTED {
        let out = check(dir.path(), &body(binding));
        assert!(
            out.contains("E024"),
            "`{binding}` must be E024, got:\n{out}"
        );
        assert!(
            out.contains(expected_hint),
            "`{binding}` must be hinted as `{expected_hint}`, got:\n{out}"
        );
    }
}

#[test]
fn the_hint_quotes_the_literal_as_written() {
    let dir = tempfile::tempdir().expect("tempdir");
    let out = check(dir.path(), &body("let a: UInt64 = -5"));
    assert!(
        out.contains("integer literal '-5' is out of range"),
        "negated literal must be quoted with its sign, got:\n{out}"
    );
}

#[test]
fn nothing_folds_to_zero_in_silence() {
    let dir = tempfile::tempdir().expect("tempdir");
    for binding in MUST_NOT_SILENTLY_COMPILE {
        let out = check(dir.path(), &body(binding));
        assert!(
            out.contains("error["),
            "`{binding}` must be rejected, not folded to 0 in silence, got:\n{out}"
        );
    }
}

#[test]
fn representable_boundaries_still_compile() {
    let dir = tempfile::tempdir().expect("tempdir");
    for binding in ACCEPTED {
        let out = check(dir.path(), &body(binding));
        assert!(
            !out.contains("E024"),
            "`{binding}` is representable and must not be E024, got:\n{out}"
        );
    }
}

#[test]
fn the_sign_is_the_net_of_the_whole_chain() {
    let dir = tempfile::tempdir().expect("tempdir");
    let out = check(dir.path(), &body("let a: Int = -9223372036854775808"));
    assert!(
        !out.contains("E024"),
        "one minus reaches i64::MIN and must be accepted, got:\n{out}"
    );
    let out = check(dir.path(), &body("let a: Int = --9223372036854775808"));
    assert!(
        out.contains("E024"),
        "two minuses are +2^63, which no signed type holds, got:\n{out}"
    );
    assert!(
        out.contains("integer literal '9223372036854775808' is out of range"),
        "the net-positive value must be quoted without a sign, got:\n{out}"
    );
}

#[test]
fn radix_forms_are_classified_the_same() {
    let dir = tempfile::tempdir().expect("tempdir");
    let out = check(dir.path(), &body("let a: UInt64 = 0x10000000000000000"));
    assert!(
        out.contains("E024") && out.contains("would silently fold to 0 here"),
        "hex one past the declared domain must be the magnitude deviation, got:\n{out}"
    );
    let out = check(dir.path(), &body("let a: UInt8 = -0x1"));
    assert!(
        out.contains("E024") && out.contains("has no negative values at all"),
        "negated hex in an unsigned context must be the sign deviation, got:\n{out}"
    );
    let out = check(dir.path(), &body("let a: UInt8 = 0x100"));
    assert!(
        out.contains("E024") && out.contains("would silently fold to 0"),
        "hex past the width must be the magnitude deviation, got:\n{out}"
    );
}

#[test]
fn float32_range_is_checked_and_precision_is_not() {
    let dir = tempfile::tempdir().expect("tempdir");
    let out = check(dir.path(), &body("let p: Float32 = 1e100"));
    assert!(
        out.contains("E024") && out.contains("out of range for Float32"),
        "an out-of-f32-range Float32 literal must be E024, got:\n{out}"
    );
    let out = check(dir.path(), &body("let p: Float32 = -1e100"));
    assert!(
        out.contains("E024") && out.contains("out of range for Float32"),
        "the negated form must face the same range check, got:\n{out}"
    );
    let out = check(dir.path(), &body("let p: Float32 = 123456789.12345679"));
    assert!(
        !out.contains("E024"),
        "an in-range excess-precision literal narrows and stays accepted, got:\n{out}"
    );
    let out = check(dir.path(), &body("let p: Float = 1e100"));
    assert!(
        !out.contains("E024"),
        "a plain Float context has no f32 bound, got:\n{out}"
    );
}

#[test]
fn ctor_payloads_are_range_checked() {
    let dir = tempfile::tempdir().expect("tempdir");
    let src = "type Event = | Click(Int32, Int) | Quit\n\n\
               fn main() -> Unit = {\n  let c = Click(4294967295, 9)\n  println(\"${c}\")\n}\n";
    let out = check(dir.path(), src);
    assert!(
        out.contains("E024") && out.contains("out of range for Int32"),
        "an out-of-i32-range ctor payload literal must be E024, got:\n{out}"
    );
    let src_ok = "type Event = | Click(Int32, Int) | Quit\n\n\
                  fn main() -> Unit = {\n  let c = Click(2147483647, 9)\n  println(\"${c}\")\n}\n";
    let out = check(dir.path(), src_ok);
    assert!(
        !out.contains("E024"),
        "an in-range ctor payload literal stays accepted, got:\n{out}"
    );
}

#[test]
fn declaration_and_assignment_positions_are_range_checked() {
    const POSITIONS: &[(&str, &str)] = &[
        ("top let", "let K: {T} = {v}\n\nfn main() -> Unit = println(\"x\")\n"),
        ("top var", "var K: {T} = {v}\n\nfn main() -> Unit = println(\"x\")\n"),
        ("record field default", "type D = { n: Int, f: {T} = {v} }\n\nfn main() -> Unit = println(\"${D { n: 1 }.n}\")\n"),
        ("variant field default", "type C = | P { f: {T} = {v} } | E\n\nfn main() -> Unit = println(\"x\")\n"),
        ("param default", "fn g(x: {T} = {v}) -> Int = 0\n\nfn main() -> Unit = println(\"${g()}\")\n"),
        ("local assign", "fn main() -> Unit = {\n  var a: {T} = 0\n  a = {v}\n  println(\"x\")\n}\n"),
        ("module var assign", "var K: {T} = 0\n\nfn main() -> Unit = {\n  K = {v}\n  println(\"x\")\n}\n"),
        ("field assign", "type R = { f: {T} }\n\nfn main() -> Unit = {\n  var r = R { f: 0 }\n  r.f = {v}\n  println(\"x\")\n}\n"),
        ("element assign", "fn main() -> Unit = {\n  var xs: List[{T}] = [0]\n  xs[0] = {v}\n  println(\"x\")\n}\n"),
        ("map value assign", "fn main() -> Unit = {\n  var m: Map[String, {T}] = [:]\n  m[\"k\"] = {v}\n  println(\"x\")\n}\n"),
        ("map key assign", "fn main() -> Unit = {\n  var m: Map[{T}, Int] = [:]\n  m[{v}] = 1\n  println(\"x\")\n}\n"),
    ];
    const WIDTHS: &[(&str, &str, &str)] = &[
        ("Int8", "-128", "128"),
        ("UInt8", "255", "256"),
        ("Int16", "-32768", "-32769"),
        ("UInt16", "65535", "65536"),
        ("Int32", "2147483647", "2147483648"),
        ("UInt32", "4294967295", "-1"),
        ("UInt64", "18446744073709551615", "-1"),
    ];
    let dir = tempfile::tempdir().expect("tempdir");
    let mut wrong = Vec::new();
    for (pos, tmpl) in POSITIONS {
        for (ty, fits, past) in WIDTHS {
            let src = |v: &str| tmpl.replace("{T}", ty).replace("{v}", v);
            let ok = check(dir.path(), &src(fits));
            if ok.contains("error[") {
                wrong.push(format!("{pos} / {ty}: {fits} must be ACCEPTED, got:\n{ok}"));
            }
            let bad = check(dir.path(), &src(past));
            if !(bad.contains("E024") && bad.contains(&format!("out of range for {ty}"))) {
                wrong.push(format!("{pos} / {ty}: {past} must be E024 for {ty}, got:\n{bad}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{} cell(s) wrong:\n{}", wrong.len(), wrong.join("\n"));
}
