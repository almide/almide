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
fn as_binder_over_a_string_payload() {
    prints_everywhere(
        r#"type V = | P(String) | Q
fn f(v: V) -> String = match v {
  w @ P(s) => match w {
    P(t) => s + t,
    Q => s,
  },
  Q => "q",
}
effect fn main() -> Unit = println(f(P("a")))
"#,
        "aa\n",
    );
}

#[test]
fn as_binder_over_a_record_payload_with_guards() {
    prints_everywhere(
        r#"type V = | P { name: String, n: Int } | Q(String, Int)
fn show(v: V) -> String = match v {
  P { name, n } => name + "${n}",
  Q(s, n) => s + "${n}",
}
fn f(v: V) -> String = match v {
  w @ P { name, n } if n > 0 => name + "/" + show(w),
  w @ Q(s, _) if s != "" => s + ":" + show(w),
  w => "other:" + show(w),
}
effect fn main() -> Unit = {
  println(f(P { name: "a", n: 1 }))
  println(f(P { name: "b", n: 0 }))
  println(f(Q("c", 2)))
  println(f(Q("", 3)))
}
"#,
        "a/a1\nother:b0\nc:c2\nother:3\n",
    );
}

#[test]
fn as_binder_over_a_tuple_inside_some() {
    prints_everywhere(
        r#"fn f(o: Option[(String, List[Int])]) -> String = match o {
  some(p @ (s, xs)) => s + "${list.len(xs)}" + p.0,
  none => "none",
}
effect fn main() -> Unit = {
  println(f(some(("x", [1, 2]))))
  println(f(none))
}
"#,
        "x2x\nnone\n",
    );
}

#[test]
fn map_key_updated_from_itself_under_a_closure() {
    prints_everywhere(
        r#"effect fn main() -> Unit = {
  var x = ["a": 1]
  let see = () => map.get(x, "a") ?? 0
  x["a"] = (x["a"] ?? 0) + 1
  x["b"] = see() + 10
  println("${see()} ${x["b"] ?? 0}")
}
"#,
        "2 12\n",
    );
}

#[test]
fn global_map_and_list_updated_from_themselves() {
    prints_everywhere(
        r#"var g = ["a": 1]
var gs = [1, 2]
effect fn main() -> Unit = {
  g["a"] = (g["a"] ?? 0) + 1
  gs[0] = gs[1] + 5
  println("${g["a"] ?? 0} ${gs[0]}")
}
"#,
        "2 7\n",
    );
}
