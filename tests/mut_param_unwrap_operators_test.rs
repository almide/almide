use std::path::Path;
use std::process::{Command, Output};

fn almide(dir: &Path, args: &[&str]) -> Output {
    let bin = std::env::var("ALMIDE_BIN").unwrap_or_else(|_| format!("{}/target/release/almide", env!("CARGO_MANIFEST_DIR")));
    Command::new(bin).args(args).current_dir(dir).output().unwrap()
}

fn text(out: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

fn standard(dir: &Path, source: &str, flags: &[&str]) -> Output {
    let bin = std::env::var("ALMIDE_BIN").unwrap_or_else(|_| format!("{}/target/release/almide", env!("CARGO_MANIFEST_DIR")));
    let emitted = Command::new(bin).args(["emit", source]).env("ALMIDE_CERTIFY_OWNERSHIP", "fail").current_dir(dir).output().unwrap();
    assert!(emitted.status.success(), "{}", text(&emitted));
    let out = tempfile::tempdir().unwrap();
    let (rs, exe) = (out.path().join("main.rs"), out.path().join("main"));
    std::fs::write(&rs, &emitted.stdout).unwrap();
    let built = Command::new("rustc").arg("--edition=2021").args(flags).arg(&rs).arg("-o").arg(&exe).output().unwrap();
    assert!(built.status.success(), "{}", text(&built));
    Command::new(&exe).output().unwrap()
}

fn prints_everywhere(main: &str, expected: &str) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("src")).unwrap();
    std::fs::write(dir.path().join("almide.toml"), "[package]\nname = \"pk\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = [\"IO.stdout\"]\n").unwrap();
    std::fs::write(dir.path().join("src/main.almd"), main).unwrap();
    let out = standard(dir.path(), "src/main.almd", &[]);
    assert!(out.status.success(), "standard codegen: {}", text(&out));
    assert_eq!(String::from_utf8_lossy(&out.stdout), expected, "standard codegen");
    for target in ["rust", "wasm"] {
        let out = almide(dir.path(), &["run", "src/main.almd", "--target", target]);
        assert!(out.status.success(), "{target}: {}", text(&out));
        assert_eq!(String::from_utf8_lossy(&out.stdout), expected, "{target}");
    }
}
#[test]
fn a_scalar_option() {
    prints_everywhere(
        r#"fn f(mut n: Int?) -> Int = {
  n = some((n ?? 0) + 1)
  n ?? -1
}

effect fn main() -> Unit = {
  var a: Int? = none
  println("${f(a)} ${f(a)} ${a}")
}
"#,
        r#"1 2 some(2)
"#,
    );
}

#[test]
fn a_string_option() {
    prints_everywhere(
        r#"fn f(mut n: String?) -> Int = {
  n = some((n ?? "x") + "y")
  string.len(n ?? "")
}

fn show(mut n: String?) -> String = "<${n ?? "none"}>"

effect fn main() -> Unit = {
  var a: String? = none
  println(show(a))
  println("${f(a)} ${f(a)} ${a} ${show(a)}")
}
"#,
        r#"<none>
2 3 some("xyy") <xyy>
"#,
    );
}

#[test]
fn a_list_option() {
    prints_everywhere(
        r#"fn f(mut n: List[Int]?) -> Int = {
  let m = n ?? [1]
  n = some(m + [2])
  list.len(n ?? [])
}

effect fn main() -> Unit = {
  var a: List[Int]? = none
  println("${f(a)} ${f(a)} ${a}")
}
"#,
        r#"2 3 some([1, 2, 2])
"#,
    );
}

#[test]
fn a_record_option_and_its_field() {
    prints_everywhere(
        r#"type R = { k: Int, s: String }

fn f(mut n: R?) -> Int = {
  n = some(R { k: (n ?? R { k: 3, s: "" }).k + 1, s: "a" })
  (n ?? R { k: 0, s: "" }).k
}

effect fn main() -> Unit = {
  var a: R? = none
  println("${f(a)} ${f(a)} ${a}")
}
"#,
        r#"4 5 some(R { k: 5, s: "a" })
"#,
    );
}

#[test]
fn a_float_and_a_bool_option() {
    prints_everywhere(
        r#"fn f(mut n: Float?) -> Float = {
  n = some((n ?? 0.5) + 1.0)
  n ?? 0.0
}

fn b(mut n: Bool?) -> Bool = {
  n = some(not (n ?? false))
  n ?? false
}

effect fn main() -> Unit = {
  var a: Float? = none
  var c: Bool? = none
  println("${f(a)} ${f(a)} ${a}")
  println("${b(c)} ${b(c)} ${c}")
}
"#,
        r#"1.5 2.5 some(2.5)
true false some(false)
"#,
    );
}

#[test]
fn a_result() {
    prints_everywhere(
        r#"fn f(mut n: Result[Int, String]) -> Int = {
  let k = n ?? 5
  n = ok(k + 1)
  n ?? 0
}

fn opt(mut n: Result[Int, String]) -> Int? = n?

fn bang(mut n: Result[Int, String]) -> Int! = ok(n! + 1)

effect fn main() -> Unit = {
  var a: Result[Int, String] = err("z")
  println("${opt(a)} ${bang(a) ?? -1}")
  println("${f(a)} ${f(a)} ${opt(a)} ${bang(a) ?? -1}")
}
"#,
        r#"none -1
6 7 some(7) 8
"#,
    );
}

#[test]
fn unwrapping_with_a_bang() {
    prints_everywhere(
        r#"fn f(mut n: Int?) -> Int? = {
  let v = n!
  n = some(v + 1)
  n
}

fn g(mut n: Int?) -> Int? = some(n! + 1)

effect fn main() -> Unit = {
  var a: Int? = some(2)
  var z: Int? = none
  println("${f(a)} ${a} ${g(a)} ${f(z)} ${g(z)}")
}
"#,
        r#"some(3) some(3) some(4) none none
"#,
    );
}

#[test]
fn a_fallback_that_is_a_mut_parameter_or_another_option() {
    prints_everywhere(
        r#"fn i(mut n: Int?, mut d: Int) -> Int = n ?? d

fn s(mut n: String?, mut d: String) -> String = n ?? d

fn chain(mut n: Int?, o: Int?) -> Int = (n ?? (o ?? 7)) + 1

fn nested(mut n: (Int?)?) -> Int = (n ?? some(2)) ?? 3

fn branch(mut n: Int?, c: Bool) -> Int = (if c then n else some(4)) ?? 9

effect fn main() -> Unit = {
  var a: Int? = none
  var b: String? = none
  var c: (Int?)? = none
  var d = 6
  var e = "a"
  println("${i(a, d)} ${s(b, e)} ${chain(a, none)} ${nested(c)} ${branch(a, true)} ${branch(a, false)}")
}
"#,
        r#"6 a 8 2 9 4
"#,
    );
}

#[test]
fn a_map_literal_entry() {
    prints_everywhere(
        r#"fn f(mut n: String, mut l: List[Int]) -> Map[String, List[Int]] = [n: l]

effect fn main() -> Unit = {
  var a = "a"
  var l = [1]
  println("${f(a, l)} ${a} ${l}")
}
"#,
        r#"["a": [1]] a [1]
"#,
    );
}
