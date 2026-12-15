use std::process::Command;

const SOURCE: &str = r#"fn show(s: String) -> String = "${string.len(s)}:${string.to_upper(s)}:${bytes.to_list(bytes.from_string(s))}"

effect fn main() -> Unit = {
  let bad = bytes.from_list([255, 254, 65, 0xE6, 0x97, 0xA5, 0xE6, 0x97])
  let good = bytes.from_list([0x61, 0xC3, 0xA9, 0xE6, 0x97, 0xA5])
  println(show(bytes.to_string_lossy(bytes.slice(bad, 0, 3))))
  println(show(bytes.to_string_lossy(bytes.slice(bad, 3, 8))))
  println(show(bytes.to_string_lossy(bytes.slice(good, 0, 6))))
  println(show(bytes.to_string_lossy(bytes.slice(good, 1, 2))))
}
"#;

const EXPECTED: &str = r#"3:��A:[239, 191, 189, 239, 191, 189, 65]
2:日�:[230, 151, 165, 239, 191, 189]
3:AÉ日:[97, 195, 169, 230, 151, 165]
1:�:[239, 191, 189]
"#;

#[test]
fn windowed_byte_readers_decode_invalid_utf8_lossily_on_both_legs() {
    let dir = tempfile::tempdir().expect("scratch");
    let file = dir.path().join("read_string_lossy.almd");
    std::fs::write(&file, SOURCE).expect("source");
    for wasm in [false, true] {
        let mut c = Command::new(env!("CARGO_BIN_EXE_almide"));
        c.arg("run").arg(&file);
        if wasm {
            c.args(["--target", "wasm"]);
        }
        let out = c.output().expect("almide run");
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout), EXPECTED, "wasm={wasm}");
    }
}
