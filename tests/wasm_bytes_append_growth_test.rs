use std::process::Command;

fn almide() -> String {
    std::env::var("ALMIDE_BIN").unwrap_or_else(|_| env!("CARGO_BIN_EXE_almide").to_string())
}

fn run(src: &str, wasm: bool) -> (bool, String, String) {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = dir.path().join("m.almd");
    std::fs::write(&file, src).expect("write");
    let mut cmd = Command::new(almide());
    cmd.arg("run").arg(&file);
    if wasm {
        cmd.args(["--target", "wasm"]);
    }
    let out = cmd.output().expect("spawn almide");
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn appending_160k_values_completes_on_wasm() {
    for (call, width) in [
        ("bytes.append_float(b, float.from(i), F32Le)", 4),
        ("bytes.append_int(b, i, I64Be)", 8),
        ("bytes.append_int(b, i, U32Be)", 4),
        ("bytes.append_bool(b, i % 2 == 0)", 1),
        ("bytes.append_int(b, i, U16Le)", 2),
    ] {
        let src = format!(
            "effect fn main() -> Unit = {{\n  var b = bytes.buf(0)\n  for i in 0..<160000 {{ {call} }}\n  println(int.to_string(bytes.len(b)))\n}}\n"
        );
        let (ok, out, err) = run(&src, true);
        assert!(ok, "{call}: wasm run failed (quadratic growth ran out of memory before #3294):\n{err}");
        assert_eq!(out.trim(), (160000 * width).to_string(), "{call}");
    }
}

const FAMILY: &str = r#"fn fill(mut p: Buf) -> Unit = {
  bytes.append_int(p, 7, U32Be)
  bytes.append_int(p, bytes.len(bytes.from_string("hé")), U32Be)
  bytes.append_bytes(p, bytes.from_string("hé"))
}

effect fn main() -> Unit = {
  var b = bytes.buf(0)
  bytes.append_int(b, -2, U16Le)
  bytes.append_int(b, 65535, U16Be)
  bytes.append_int(b, -300, I16Le)
  bytes.append_int(b, 300, I16Be)
  bytes.append_int(b, 4294967295, U32Le)
  bytes.append_int(b, 1, U32Be)
  bytes.append_int(b, -1, I32Le)
  bytes.append_int(b, -123456, I32Be)
  bytes.append_int(b, -9223372036854775807, I64Le)
  bytes.append_int(b, 81985529216486895, I64Be)
  bytes.append_float(b, 1.5, F32Le)
  bytes.append_float(b, 0.0 / 0.0, F32Be)
  bytes.append_float(b, -2.25, F64Le)
  bytes.append_float(b, 0.0 / 0.0, F64Be)
  bytes.append_int(b, 300, U8)
  let snap = bytes.copy(b)
  bytes.push(b, 513)
  bytes.append_int(b, 3735928559, U32Be)
  bytes.append_int(b, -5, I64Be)
  bytes.append_float(b, 3.0, F64Be)
  bytes.append_bool(b, true)
  bytes.append_bool(b, false)
  bytes.append_int(b, bytes.len(bytes.from_string("añb")), U32Be)
  bytes.append_bytes(b, bytes.from_string("añb"))
  bytes.append_int(b, 258, U16Le)
  bytes.append_int(b, 258, U16Be)
  bytes.append_int(b, 16909060, U32Le)
  bytes.append_int(b, -2, I32Be)
  bytes.append_float(b, 2.5, F32Le)
  fill(b)
  println(int.to_string(bytes.len(snap)))
  println(int.to_string(bytes.len(b)))
  println(bytes.to_list(b) |> list.map((x) => int.to_string(x)) |> list.join(","))
  var big = bytes.buf(3)
  for i in 0..<5000 { bytes.append_float(big, float.from(i), F64Le) }
  println(int.to_string(bytes.len(big)))
  println(float.to_string(bytes.try_get_float(big, 3 + 8 * 4999, F64Le) ?? 0.0))
}
"#;

#[test]
fn the_whole_family_writes_the_bytes_native_writes() {
    let (ok, native, err) = run(FAMILY, false);
    assert!(ok, "native run failed:\n{err}");
    let (ok, wasm, err) = run(FAMILY, true);
    assert!(ok, "wasm run failed:\n{err}");
    assert_eq!(wasm, native, "wasm bytes must equal native bytes");
    assert!(native.starts_with("65\n123\n"), "{native}");
}
