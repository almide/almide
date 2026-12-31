use std::process::Command;

fn run(src: &str, args: &[&str]) -> (String, String) {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("m.almd"), src).expect("write");
    let bin = std::env::var("ALMIDE_BIN").unwrap_or_else(|_| env!("CARGO_BIN_EXE_almide").to_string());
    let out = Command::new(bin)
        .current_dir(dir.path())
        .env("ALMIDE_WASM_ALLOC_COUNT", "1")
        .args(["run", "m.almd"])
        .args(args)
        .output()
        .expect("spawn almide");
    (String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned())
}

const SHARED: &str = r#"import bytes

fn show(b: Bytes) -> String = "${bytes.to_list(b)}"

fn grow(mut b: Buf, src: Bytes) -> Unit = bytes.append_bytes(b, src)

fn main() -> Unit = {
  var b = bytes.new_buf()
  bytes.append_bytes(b, bytes.from_list([]))
  println(show(bytes.to_bytes(b)))
  bytes.append_bytes(b, bytes.from_list([1, 2, 3]))
  let kept = bytes.to_bytes(b)
  bytes.append_bytes(b, kept)
  grow(b, bytes.from_list([255]))
  println("${show(kept)} ${show(bytes.to_bytes(b))}")
  let whole = bytes.freeze(b)
  var c = bytes.thaw(whole)
  bytes.append_bytes(c, whole)
  println("${show(whole)} ${show(bytes.freeze(c))}")
}
"#;

#[test]
fn an_append_leaves_every_other_holder_of_the_bytes_alone() {
    let want = "[]\n[1, 2, 3] [1, 2, 3, 1, 2, 3, 255]\n[1, 2, 3, 1, 2, 3, 255] [1, 2, 3, 1, 2, 3, 255, 1, 2, 3, 1, 2, 3, 255]\n";
    for args in [&[][..], &["--target", "wasm"]] {
        let (out, err) = run(SHARED, args);
        assert_eq!(out, want, "{args:?}: {err}");
    }
}

#[test]
fn repeated_appends_do_not_copy_the_buffer_each_time() {
    let src = r#"import bytes

fn main() -> Unit = {
  let piece = bytes.from_string("0123456789")
  var b = bytes.new_buf()
  for _ in 0..<4000 {
    bytes.append_bytes(b, piece)
  }
  println("${bytes.len(b)}")
}
"#;
    let (out, err) = run(src, &["--target", "wasm"]);
    assert_eq!(out, "40000\n", "{err}");
    let allocs: u32 = err.split("allocs=").nth(1).and_then(|s| s.split(' ').next()).and_then(|n| n.parse().ok()).expect("the allocation count");
    assert!(allocs < 100, "4000 appends made {allocs} blocks: each one copies the whole buffer");
}
