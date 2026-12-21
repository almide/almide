use std::process::Command;

const FILL_THE_MEMORY: &str = r#"effect fn main() -> Unit = {
  var a = bytes.buf(3)
  bytes.fill(a, 7)
  var b = bytes.buf(5)
  bytes.fill(b, 9)
  var c = bytes.buf(1)
  let first = bytes.try_grow(a, 2000000000)
  let second = bytes.try_grow(b, 2147418000)
  let third = bytes.try_grow(c, 2000000000)
  let small = bytes.try_grow(c, 4)
  println("${first} ${bytes.len(a)} ${bytes.get(a, 2) ?? 0} ${bytes.get(a, 1999999999) ?? 1}")
  println("${second} ${bytes.len(b)} ${bytes.get(b, 4) ?? 0} ${bytes.get(b, 5) ?? 1}")
  println("${third} ${small} ${bytes.len(c)}")
}
"#;

const GROW_AMONG_FREED_BLOCKS: &str = r#"fn dirty(n: Int) -> Int = {
  var d = bytes.buf(n)
  bytes.fill(d, 170)
  bytes.len(d)
}

fn clean(b: Buf, from: Int) -> Bool = {
  var good = true
  for i in from..<bytes.len(b) {
    if bytes.get(b, i) != some(0) then { good = false } else ()
  }
  good
}

effect fn main() -> Unit = {
  var b = bytes.buf(0)
  var c = bytes.buf(0)
  var bad = 0
  var x = 7
  var keep: List[Bytes] = []
  for _ in 0..<400 {
    x = (x * 1103515245 + 12345) % 2147483648
    let big = if x % 7 == 0 then 90000 else 300
    let n = (x / 16) % big
    if dirty((x / 64) % 200000) < 0 then { bad = bad + 1 } else ()
    if x % 3 == 0 then list.push(keep, bytes.from_list([1, 2, 3])) else ()
    let before = bytes.len(b)
    if not bytes.try_grow(b, n) or bytes.len(b) != before + n or not clean(b, before) then { bad = bad + 1 } else ()
    if before > 0 and bytes.get(b, before - 1) != some(9) then { bad = bad + 1 } else ()
    bytes.push(b, 9)
    let held = bytes.len(c)
    if not bytes.try_grow(c, (x / 128) % 5000) or not clean(c, held) then { bad = bad + 1 } else ()
    bytes.fill(c, 5)
    if x % 11 == 0 then bytes.clear(c) else ()
    if x % 29 == 0 then { b = bytes.buf(3) } else ()
    if x % 29 == 0 then bytes.fill(b, 9) else ()
  }
  println("bad=${bad} ${bytes.len(b)} ${bytes.len(c)} ${list.len(keep)}")
}
"#;

fn run(name: &str, program: &str, target: &str, envs: &[(&str, &str)]) -> String {
    let dir = tempfile::tempdir().expect("tempdir");
    let src = dir.path().join(format!("{name}.almd"));
    std::fs::write(&src, program).expect("write probe");
    let out = Command::new(env!("CARGO_BIN_EXE_almide"))
        .args(["run", "--target", target])
        .arg(&src)
        .envs(envs.iter().copied())
        .output()
        .expect("spawn almide run");
    assert!(out.status.success(), "{name} on {target}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn a_grow_the_wasm_memory_cannot_hold_is_false_and_leaves_the_buf() {
    assert_eq!(
        run("fill_the_memory", FILL_THE_MEMORY, "wasm", &[]),
        "true 2000000003 7 0\ntrue 2147418005 9 0\nfalse true 5\n"
    );
}

#[test]
fn grown_bytes_are_zero_and_kept_bytes_stay_among_freed_blocks() {
    let want = "bad=0 198099 43386 135\n";
    assert_eq!(run("among_freed", GROW_AMONG_FREED_BLOCKS, "rust", &[]), want);
    for envs in [&[][..], &[("ALMIDE_WASM_CHECKED_ALLOC", "1")][..], &[("ALMIDE_WASM_CANONICAL_ALLOC", "1")][..]] {
        assert_eq!(run("among_freed", GROW_AMONG_FREED_BLOCKS, "wasm", envs), want, "{envs:?}");
    }
}

#[test]
#[cfg(target_os = "linux")]
fn a_grow_the_system_refuses_is_false_natively() {
    let dir = tempfile::tempdir().expect("tempdir");
    let src = dir.path().join("refused.almd");
    let bin = dir.path().join("refused");
    std::fs::write(&src, FILL_THE_MEMORY).expect("write probe");
    let built = Command::new(env!("CARGO_BIN_EXE_almide")).arg("build").arg(&src).arg("-o").arg(&bin).output().expect("build");
    assert!(built.status.success(), "{}", String::from_utf8_lossy(&built.stderr));
    let out = Command::new("sh").arg("-c").arg("ulimit -v 1000000; exec \"$0\"").arg(&bin).output().expect("run");
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "false 3 7 1\nfalse 5 9 1\nfalse true 5\n",
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}
