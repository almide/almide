use std::process::Command;

const SRC: &str = r#"fn bump(mut b: Buf, i: Int) -> Unit = bytes.put_int(b, i, (bytes.try_get_int(b, i, U8) ?? 0) + 1, U8)

effect fn main() -> Unit = {
  var b = bytes.buf(64)
  for i in 0..<8 {
    bump(b, i)
  }
  let head = bytes.slice(b, 0, 4)
  let both = [1, 2] + [3]
  println("${bytes.len(head)} ${list.len(both)}")
}
"#;

fn build(flag: &str) -> (bool, String) {
    build_src(SRC, flag)
}

fn build_src(src: &str, flag: &str) -> (bool, String) {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("almide.toml"), "[package]\nname = \"ec\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = [\"IO.stdout\"]\n").expect("manifest");
    std::fs::create_dir_all(dir.path().join("src")).expect("src");
    let entry = dir.path().join("src/main.almd");
    std::fs::write(&entry, src).expect("main");
    let out = dir.path().join("ec.wasm");
    let o = Command::new(env!("CARGO_BIN_EXE_almide"))
        .current_dir(dir.path())
        .args(["build", "src/main.almd", "--target", "wasm", flag, "-o", out.to_str().unwrap()])
        .output()
        .expect("spawn almide build");
    (o.status.success(), String::from_utf8_lossy(&o.stderr).into_owned())
}

#[test]
fn the_places_that_always_copy_are_listed_with_their_line() {
    let (ok, stderr) = build("--explain-copies");
    assert!(ok, "{stderr}");
    assert!(stderr.contains("copies: 2 places always copy a whole block"), "{stderr}");
    assert!(stderr.contains("src/main.almd:8:14  in main: copies the range into a new block"), "{stderr}");
    assert!(stderr.contains("src/main.almd:9:21  in main: builds a new block from both sides"), "{stderr}");
}

#[test]
fn every_place_is_listed_on_request_and_none_without_the_flag() {
    let (ok, all) = build("--explain-copies=all");
    assert!(ok, "{all}");
    assert!(all.contains("copies the range into a new block"), "{all}");
    // A write into a Buf never copies (#5509): no place copies only if shared.
    assert!(!all.contains("only if it is shared"), "{all}");
    let (ok, plain) = build("--release");
    assert!(ok, "{plain}");
    assert!(!plain.contains("copies:"), "{plain}");
}

/// A conversion that copies is listed at the call that asks for it, where the
/// program can be changed: a `Bytes` thawed to be written and returned copies
/// it on every call.
#[test]
fn a_thaw_is_listed_at_its_call() {
    let src = "fn extend(b: Bytes, x: Int) -> Bytes = {\n  var out = bytes.thaw(b)\n  bytes.push(out, x)\n  bytes.freeze(out)\n}\n\neffect fn main() -> Unit = {\n  let b = extend(bytes.from_list([1]), 2)\n  println(\"${bytes.len(b)}\")\n}\n";
    let (ok, stderr) = build_src(src, "--explain-copies");
    assert!(ok, "{stderr}");
    assert!(
        stderr.lines().any(|l| l.contains("src/main.almd:2:") && l.contains("in extend: copies a whole block into a new one")),
        "{stderr}"
    );
}
