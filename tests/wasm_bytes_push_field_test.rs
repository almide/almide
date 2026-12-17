use std::path::PathBuf;
use std::process::Command;

fn almide() -> String {
    std::env::var("ALMIDE_BIN").unwrap_or_else(|_| env!("CARGO_BIN_EXE_almide").to_string())
}

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("almide-bytes-push-field-{}-{tag}", std::process::id()));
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

const FIELDS: &str = r#"type Rec = { b: Bytes, n: Int }
type Outer = { r: Rec, tag: String }

var g: Rec = { b: bytes.new(), n: 0 }

fn fill(mut o: Outer, k: Int) -> Unit = {
  for i in 0..<k {
    bytes.push(o.r.b, i + 65)
  }
}

effect fn main() -> Unit = {
  var r: Rec = { b: bytes.new(), n: 3 }
  bytes.push(r.b, 7)
  println("${bytes.len(r.b)}")
  let keep = r
  for i in 0..<40 {
    bytes.push(r.b, i)
  }
  println("${bytes.len(r.b)} ${bytes.len(keep.b)} ${r.n}")
  var o: Outer = { r: { b: bytes.from_list([1, 2]), n: 1 }, tag: "t" }
  let snap = o
  bytes.push(o.r.b, bytes.len(o.r.b) + 9)
  fill(o, 3)
  println("${bytes.to_list(o.r.b)} ${bytes.to_list(snap.r.b)} ${o.tag}")
  bytes.push(g.b, 1)
  bytes.push(g.b, 2)
  println("${bytes.to_list(g.b)}")
}
"#;

#[test]
fn bytes_push_on_a_record_field_grows_that_field_only() {
    prints("fields", FIELDS, "1\n41 1 3\n[1, 2, 11, 65, 66, 67] [1, 2] t\n[1, 2]\n");
}

const NESTED: &str = r#"type Rec = { b: Bytes, n: Int }
type Outer = { r: Rec, tag: String }
type Top = { o: Outer, k: Int }

var g: Outer = { r: { b: bytes.new(), n: 0 }, tag: "g" }

fn fill(mut o: Outer, k: Int) -> Unit = {
  for i in 0..<k {
    bytes.push(o.r.b, i + 65)
  }
}

effect fn main() -> Unit = {
  var o: Outer = { r: { b: bytes.from_list([1, 2]), n: 1 }, tag: "t" }
  let s = o.r
  let t = o
  bytes.push(o.r.b, 9)
  bytes.append_int(o.r.b, 300, U8)
  fill(o, 3)
  let u = o.r.b
  bytes.push(o.r.b, 7)
  var top: Top = { o: o, k: 0 }
  bytes.push(top.o.r.b, 8)
  bytes.push(g.r.b, 5)
  println("${bytes.to_list(o.r.b)} ${bytes.to_list(s.b)} ${bytes.to_list(t.r.b)} ${bytes.to_list(u)}")
  println("${bytes.to_list(top.o.r.b)} ${bytes.to_list(g.r.b)} ${o.tag} ${t.tag}")
}
"#;

#[test]
fn bytes_push_on_a_nested_field_leaves_every_earlier_alias_alone() {
    prints(
        "nested",
        NESTED,
        "[1, 2, 9, 44, 65, 66, 67, 7] [1, 2] [1, 2] [1, 2, 9, 44, 65, 66, 67]\n[1, 2, 9, 44, 65, 66, 67, 7, 8] [5] t t\n",
    );
}
