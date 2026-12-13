use std::process::{Command, Output};

fn almide(source: &str, args: &[&str]) -> Output {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("main.almd"), source).unwrap();
    let bin = std::env::var("ALMIDE_BIN").unwrap_or_else(|_| format!("{}/target/release/almide", env!("CARGO_MANIFEST_DIR")));
    Command::new(bin).arg(args[0]).arg("main.almd").args(&args[1..]).current_dir(dir.path()).output().unwrap()
}

fn text(out: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

fn refuses(decls: &str, expected: &[(&str, &str)]) {
    let source = format!("{decls}\neffect fn main() -> Unit = ()\n");
    for target in ["native", "wasm"] {
        let out = almide(&source, &["check", "--target", target]);
        let shown = text(&out);
        assert!(!out.status.success(), "{target}: {shown}");
        let found: Vec<&str> = shown.lines().filter(|l| l.starts_with("error[")).collect();
        assert_eq!(found.len(), expected.len(), "{target}: {shown}");
        for (code, part) in expected {
            assert!(found.iter().any(|l| l.starts_with(&format!("error[{code}]")) && l.contains(part)), "want {code} {part}: {shown}");
        }
    }
}

fn prints(source: &str, expected: &str) {
    for target in ["rust", "wasm"] {
        let out = almide(source, &["run", "--target", target]);
        assert!(out.status.success(), "{target}: {}", text(&out));
        assert_eq!(String::from_utf8_lossy(&out.stdout), expected, "{target}");
    }
}

#[test]
fn every_pairing_of_a_scalar_and_a_literal_of_another_type() {
    let literals = [("1", "Int"), ("-1", "Int"), ("1.0", "Float"), ("1.5", "Float"), ("\"a\"", "String"), ("true", "Bool")];
    let values = [("Int", "Int"), ("Int8", "Int"), ("UInt64", "Int"), ("Float", "Float"), ("Float32", "Float"), ("String", "String"), ("Bool", "Bool")];
    for (value, kind) in values {
        for (literal, of) in literals {
            let decl = format!("fn f(n: {value}) -> Int = match n {{\n  {literal} => 1,\n  _ => 0,\n}}\n");
            if of != kind {
                refuses(&decl, &[("E001", &format!("the value is {value} but the literal {literal} is {of}"))]);
            } else if !(value == "UInt64" && literal == "-1") {
                let out = almide(&format!("{decl}\neffect fn main() -> Unit = ()\n"), &["check"]);
                assert!(out.status.success(), "{value} {literal}: {}", text(&out));
            }
        }
    }
}

#[test]
fn the_hint_spells_the_float() {
    let out = text(&almide("fn f(n: Float) -> Int = match n {\n  -2 => 1,\n  _ => 0,\n}\n\neffect fn main() -> Unit = ()\n", &["check"]));
    assert!(out.contains("Write `-2.0`") && out.contains("main.almd:2:"), "{out}");
}

#[test]
fn nested_in_every_shape() {
    refuses(
        r#"type V = | A(Float) | B { x: String, y: Bool } | N

type R = { f: Float, s: String }

type Box[T] = { v: T }

fn tuple(n: (Float, Int)) -> Int = match n {
  (1, k) => k,
  _ => 0,
}

fn variant(n: V) -> Int = match n {
  A(2) => 1,
  B { x: 3, y: 0 } => 2,
  _ => 0,
}

fn option(n: Float?) -> Int = match n {
  some(4) => 1,
  _ => 0,
}

fn result(n: Result[Float, String]) -> Int = match n {
  ok(5) => 1,
  err(6) => 2,
  _ => 0,
}

fn record(r: R) -> Int = match r {
  R { f: 7, s: true } => 1,
  _ => 0,
}

fn list(l: List[Float]) -> Int = match l {
  [8, 2.0, ..] => 1,
  _ => 0,
}

fn generic(b: Box[Float]) -> Int = match b {
  Box { v: 9 } => 1,
  _ => 0,
}

fn deep(n: ((Float, String?), Int)?) -> Int = match n {
  some(((1.0, some(10)), 11)) => 1,
  _ => 0,
}
"#,
        &[
            ("E001", "Float but the literal 1 "), ("E001", "Float but the literal 2 "), ("E001", "String but the literal 3 "),
            ("E001", "Bool but the literal 0 "), ("E001", "Float but the literal 4 "), ("E001", "Float but the literal 5 "),
            ("E001", "String but the literal 6 "), ("E001", "Float but the literal 7 "), ("E001", "String but the literal true "),
            ("E001", "Float but the literal 8 "), ("E001", "Float but the literal 9 "), ("E001", "String but the literal 10 "),
        ],
    );
}

#[test]
fn several_literals_an_or_pattern_and_an_alias() {
    refuses(
        "type Metres = Float\n\nfn f(n: Int) -> Int = match n {\n  1 => 1,\n  2.0 => 2,\n  \"x\" => 3,\n  _ => 0,\n}\n\nfn g(n: Metres) -> Int = match n {\n  4 | 2.0 | -5 => 1,\n  _ => 0,\n}\n",
        &[("E001", "Int but the literal 2.0 is Float"), ("E001", "Int but the literal \"x\" is String"), ("E001", "the literal 4 "), ("E001", "the literal -5 ")],
    );
}

#[test]
fn a_type_parameter_and_a_whole_container() {
    refuses(
        "fn f[T](n: T) -> Int = match n {\n  1 => 1,\n  _ => 0,\n}\n\nfn g(n: Int?) -> Int = match n {\n  2 => 1,\n  _ => 0,\n}\n",
        &[("E001", "the value is T but the literal 1 "), ("E001", "the value is Option[Int] but the literal 2 ")],
    );
}

#[test]
fn a_value_typed_later() {
    refuses(
        "fn f(xs: List[Float]) -> List[Int] = list.map(xs, (x) => match x {\n  0 => 1,\n  _ => 2,\n})\n\nfn g() -> Int = {\n  let h = (x) => match x {\n    1 => 1,\n    _ => 2,\n  }\n  h(1.0)\n}\n",
        &[("E001", "Float but the literal 0 "), ("E001", "Float but the literal 1 ")],
    );
}

#[test]
fn a_literal_outside_the_width_is_refused_as_in_a_let() {
    refuses(
        "type Small = Int8\n\nfn a(n: Small) -> Int = match n {\n  300 => 1,\n  -129 => 2,\n  -128 | 127 => 3,\n  _ => 0,\n}\n\nfn b(n: UInt8?) -> Int = match n {\n  some(-1) => 1,\n  some(255) => 2,\n  _ => 0,\n}\n\nfn c(n: Float32) -> Int = match n {\n  1000000000000000000000000000000000000000000.0 => 1,\n  0.1 => 2,\n  _ => 0,\n}\n\nfn d(n: UInt64) -> Int = match n {\n  18446744073709551615 => 1,\n  _ => 0,\n}\n",
        &[("E024", "'300' is out of range for Int8"), ("E024", "'-129' is out of range for Int8"), ("E024", "'-1' is out of range for UInt8"), ("E024", "out of range for Float32")],
    );
}

#[test]
fn a_literal_of_the_right_kind_takes_the_width() {
    prints(
        r#"type V = | A(Int8) | B(UInt8)

type Box[T] = { v: T }

fn a(n: Int8) -> Int = match n {
  -1 => 1,
  127 => 2,
  _ => 0,
}

fn b(n: V) -> Int = match n {
  A(-128) => 1,
  B(255) => 2,
  _ => 0,
}

fn c(n: Box[Int32]) -> Int = match n {
  Box { v: -5 } => 1,
  _ => 0,
}

fn d(n: Float) -> Int = match n {
  1.5 => 1,
  -2.5 => 2,
  _ => 0,
}

fn each(xs: List[Int]) -> List[String] = list.map(xs, (x) => match x {
  0 => "zero",
  _ => "more",
})

effect fn main() -> Unit = {
  let m: Int8 = -1
  let n: Int8 = -128
  let u: UInt8 = 255
  let i: Int32 = -5
  println("${a(m)} ${a(n)} ${b(A(n))} ${b(B(u))} ${c(Box { v: i })} ${d(1.5)} ${d(-2.5)} ${each([0, 4])}")
}
"#,
        "1 0 1 2 1 1 2 [\"zero\", \"more\"]\n",
    );
}

#[test]
fn a_value_whose_type_comes_from_a_literal() {
    refuses(
        "fn a() -> Int = match 1.5 {\n  1 => 1,\n  _ => 0,\n}\n\nfn b() -> Int = {\n  let x = 1\n  match x {\n    2.0 => 1,\n    300 => 2,\n    _ => 0,\n  }\n}\n\nfn c() -> Int = {\n  let t = (some(3), [1.5])\n  match t {\n    (some(\"3\"), [4, ..]) => 1,\n    _ => 0,\n  }\n}\n\nfn d(n: Int8) -> Int = {\n  let y = n + 1\n  match y {\n    301 => 1,\n    5 => 2,\n    _ => 0,\n  }\n}\n",
        &[("E001", "Float but the literal 1 "), ("E001", "Int but the literal 2.0 "), ("E001", "Int but the literal \"3\" "), ("E001", "Float but the literal 4 "), ("E024", "'301' is out of range for Int8")],
    );
}
