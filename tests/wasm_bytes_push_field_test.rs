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

fn refused(tag: &str, source: &str) {
    let dir = scratch(tag);
    let src = dir.join("prog.almd");
    std::fs::write(&src, source).unwrap();
    let out = Command::new(almide()).arg("check").arg(&src).output().expect("almide");
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(!out.status.success(), "{tag}: a write into bytes held in a field was accepted:\n{text}");
    assert!(text.contains("E136"), "{tag}: refused without E136:\n{text}");
    let _ = std::fs::remove_dir_all(&dir);
}

// Bytes 2.0 (#5509): a Bytes is never written in place, and a Buf cannot sit
// in a record field (E134). A write into bytes held in a field is refused
// (E136) on every target, so no alias of the record can see it.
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
fn bytes_push_on_a_field_is_refused() {
    refused("fields", FIELDS);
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
fn bytes_push_on_a_nested_field_is_refused() {
    refused("nested", NESTED);
}
