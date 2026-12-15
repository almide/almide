use std::path::PathBuf;
use std::process::Command;

fn almide() -> String {
    std::env::var("ALMIDE_BIN").unwrap_or_else(|_| env!("CARGO_BIN_EXE_almide").to_string())
}

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("almide-projection-of-branch-{}-{tag}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn prints(tag: &str, source: &str, expected: &str) {
    let dir = scratch(tag);
    let src = dir.join("prog.almd");
    std::fs::write(&src, source).unwrap();
    for target in [None, Some("wasm")] {
        let mut cmd = Command::new(almide());
        cmd.arg("run").arg(&src);
        if let Some(t) = target {
            cmd.args(["--target", t]);
        }
        let out = cmd.output().expect("almide");
        let (stdout, stderr) = (String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        assert_eq!(stdout, expected, "{tag} on {target:?}:\n{stderr}");
        assert!(out.status.success(), "{tag} on {target:?}:\n{stderr}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

const SHAPES: &str = r#"type R = { a: String, b: Option[String] }

fn f(x: String) -> Option[Option[String]] = some(some(x + "!"))

fn opt_shapes(n: Int) -> Option[String] = {
  let p = (f("cd"), 1)
  let x = p.0!
  let y = (f("ef"), 2).0!
  let z = (match n { 0 => (f("gh"), 3).0, _ => none })!
  let w = (if n > 0 then (f("ij"), 4).0 else f("kl"))!
  some("${x ?? "-"}${y ?? "-"}${z ?? "-"}${w ?? "-"}")
}

fn tail_match(n: Int) -> Option[String] = (match n { _ => (f("ab"), 1).0 })!

fn tail_if(n: Int) -> Option[String] = (if n > 0 then (f("ab"), 1).0 else none)!

fn pick(n: Int) -> Int = (match n { 0 => (1, 2), _ => (3, 4) }).0

fn pick_s(n: Int) -> String = (if n > 0 then ("p", 2) else ("q", 4)).0

fn nested(n: Int) -> String = {
  let p = (("x", 1), 2)
  let q = (if n > 0 then p else (("y", 1), 3)).0
  "${q.0}${((match n { 0 => (("u", 5), 6), _ => p }).0).1}"
}

fn fallback(n: Int) -> String = (match n { 0 => (some("a"), 2), _ => (none, 4) }).0 ?? "d"

fn member(n: Int) -> String = {
  let r = R { a: "ra", b: some("rb") }
  let s = (match n { 0 => r, _ => R { a: "sa", b: none } }).a
  "${s}${(if n > 0 then r else R { a: "ta", b: none }).b ?? "none"}"
}

effect fn main() -> Unit = {
  println("${opt_shapes(0) ?? "none"} ${opt_shapes(1) ?? "none"}")
  println("${tail_match(1) ?? "none"} ${tail_if(1) ?? "none"} ${tail_if(0) ?? "none"}")
  println("${pick(0)} ${pick(1)} ${pick_s(0)} ${pick_s(1)}")
  println("${nested(0)} ${nested(1)} ${fallback(0)} ${fallback(1)}")
  println("${member(0)} ${member(1)}")
}
"#;

#[test]
fn a_field_read_from_a_match_an_if_or_another_field_is_certified_and_right() {
    prints(
        "shapes",
        SHAPES,
        "cd!ef!gh!kl! none\nab! ab! none\n1 3 q p\ny5 x1 a d\nranone sarb\n",
    );
}
