use std::process::Command;

const SOURCE: &str = r#"fn main() -> Unit = {
  let s = "héllo wörld 👨\u{200D}👩\u{200D}👧!"
  for n in [0, 1, 3, 7, 30, -1] {
    println("${n}: [${string.take_end(s, n)}] [${string.drop_end(s, n)}]")
  }
  let e = ""
  println("[${string.take_end(e, 2)}] [${string.drop_end(e, 2)}] [${string.take_end(e, -1)}]")
  for p in ["", "!", "👧!", "wörld 👨\u{200D}👩\u{200D}👧!", "x!", "héllo wörld 👨\u{200D}👩\u{200D}👧!", "_héllo wörld 👨\u{200D}👩\u{200D}👧!", "rld"] {
    println("${p}: ${string.ends_with(s, p)} ${string.starts_with(s, p)}")
  }
  println("${string.ends_with("", "")} ${string.ends_with("a", "")} ${string.ends_with("", "a")}")
}
"#;

const EXPECTED: &str = r#"0: [] [héllo wörld 👨‍👩‍👧!]
1: [!] [héllo wörld 👨‍👩‍👧]
3: [‍👧!] [héllo wörld 👨‍👩]
7: [ 👨‍👩‍👧!] [héllo wörld]
30: [héllo wörld 👨‍👩‍👧!] []
-1: [] [héllo wörld 👨‍👩‍👧!]
[] [] []
: true true
!: true false
👧!: true false
wörld 👨‍👩‍👧!: true false
x!: false false
héllo wörld 👨‍👩‍👧!: true true
_héllo wörld 👨‍👩‍👧!: false false
rld: false false
true true false
"#;

const SIZED: &str = r#"fn main() -> Unit = {
  let s = string.repeat("aé", 50000) + "!"
  var hits = 0
  var i = 0
  while i < 1000 {
    if string.ends_with(s, if i % 2 == 0 then "é!" else "x!") then hits = hits + 1 else hits = hits
    i = i + 1
  }
  println("${hits} ${string.len(string.take_end(s, 3))} ${string.len(string.drop_end(s, 149999))}")
}
"#;

fn run(src: &str, wasm: bool, count: bool) -> (String, String) {
    let dir = tempfile::tempdir().expect("scratch");
    let file = dir.path().join("suffix.almd");
    std::fs::write(&file, src).expect("source");
    let mut c = Command::new(env!("CARGO_BIN_EXE_almide"));
    c.arg("run").arg(&file);
    if wasm {
        c.args(["--target", "wasm"]);
    }
    if count {
        c.env("ALMIDE_WASM_ALLOC_COUNT", "1");
    }
    let out = c.output().expect("almide run");
    assert!(out.status.success(), "wasm={wasm}: {}", String::from_utf8_lossy(&out.stderr));
    (String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned())
}

#[test]
fn suffix_ops_print_the_same_on_both_legs() {
    assert_eq!(run(SOURCE, false, false).0, EXPECTED, "native");
    assert_eq!(run(SOURCE, true, false).0, EXPECTED, "wasm");
}

#[test]
fn wasm_ends_with_does_not_copy_the_string() {
    let (out, err) = run(SIZED, true, true);
    assert_eq!(out, "500 3 0\n");
    let line = err.lines().find(|l| l.contains("__ALMD_WASM_ALLOC")).expect("alloc count line");
    let bytes: u64 = line
        .split_whitespace()
        .find_map(|w| w.strip_prefix("bytes="))
        .and_then(|v| v.parse().ok())
        .expect("bytes=");
    assert!(bytes < 2_000_000, "ends_with copies the string again: {line}");
    assert!(line.contains("live=0"), "{line}");
}
