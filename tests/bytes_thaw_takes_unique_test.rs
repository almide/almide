//! `bytes.thaw(x)` takes x's block when x dies at the call and nothing else
//! holds it, and copies it otherwise; `bytes.freeze(b)` never copies (#5566,
//! the cost table of #5509). A buffer kept in a map is moved out, written in
//! place and moved back with no copy, on native and on wasm alike.

use std::process::Command;

const BLOCK: u64 = 1 << 20;
const ROUNDS: u64 = 64;

/// A 1 MiB block kept in a map, moved out, written and moved back 64 times.
/// `share` keeps a second reference to the block across the thaw.
fn program(share: bool) -> String {
    let take = if share {
        "    let seen = taken(1)\n    var m = bytes.thaw(seen)\n    if bytes.len(seen) == 0 then println(\"empty\")\n"
    } else {
        "    var m = bytes.thaw(taken(1))\n"
    };
    format!(
        "var MEMORY: Map[Int, Bytes] = map.new()\n\
         \n\
         fn taken(k: Int) -> Bytes = {{\n\
         \x20 let m = map.get(MEMORY, k) ?? bytes.new()\n\
         \x20 MEMORY = map.remove(MEMORY, k)\n\
         \x20 m\n\
         }}\n\
         \n\
         fn grown(own b: Buf) -> Buf = {{\n\
         \x20 var out = bytes.thaw(bytes.freeze(b))\n\
         \x20 bytes.put_int(out, 0, 9, U8)\n\
         \x20 out\n\
         }}\n\
         \n\
         effect fn main() -> Unit = {{\n\
         \x20 MEMORY[1] = bytes.freeze(bytes.buf({BLOCK}))\n\
         \x20 for i in 0..<{ROUNDS} {{\n\
         {take}\
         \x20   bytes.put_int(m, i, i + 1, U8)\n\
         \x20   m = grown(m)\n\
         \x20   MEMORY[1] = bytes.freeze(m)\n\
         \x20 }}\n\
         \x20 let m = taken(1)\n\
         \x20 println(\"${{bytes.len(m)}} ${{bytes.get_int(m, 0, U8)}} ${{bytes.get_int(m, 1, U8)}} ${{bytes.get_int(m, {last}, U8)}}\")\n\
         }}\n",
        last = ROUNDS - 1,
    )
}

fn field(line: &str, key: &str) -> u64 {
    line.split_whitespace()
        .find_map(|w| w.strip_prefix(key))
        .and_then(|v| v.parse().ok())
        .unwrap_or_else(|| panic!("no {key} in {line}"))
}

fn run(src: &str, wasm: bool) -> (String, String) {
    let dir = tempfile::tempdir().expect("scratch");
    let file = dir.path().join("keep.almd");
    std::fs::write(&file, src).expect("source");
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_almide"));
    cmd.arg("run").arg(&file);
    if wasm {
        cmd.args(["--target", "wasm"]).env("ALMIDE_WASM_ALLOC_COUNT", "1");
    } else {
        cmd.env("ALMIDE_ALLOC_COUNT", "1");
    }
    let out = cmd.output().expect("run");
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "{stderr}");
    (String::from_utf8_lossy(&out.stdout).into_owned(), stderr)
}

/// Bytes allocated on wasm; the peak live heap on native.
fn measured(stderr: &str, wasm: bool) -> u64 {
    let (tag, key) = if wasm { ("__ALMD_WASM_ALLOC", "bytes=") } else { ("__ALMD_ALLOC", "peak=") };
    let line = stderr.lines().find(|l| l.starts_with(tag)).unwrap_or_else(|| panic!("no {tag}: {stderr}"));
    if wasm {
        assert_eq!(field(line, "live="), 0, "wasm must free everything: {line}");
    }
    field(line, key)
}

const EXPECTED: &str = "1048576 9 2 64\n";

#[test]
fn a_block_nothing_else_holds_is_thawed_and_frozen_without_a_copy() {
    let src = program(false);
    for wasm in [false, true] {
        let (stdout, stderr) = run(&src, wasm);
        assert_eq!(stdout, EXPECTED, "wasm={wasm}");
        let got = measured(&stderr, wasm);
        assert!(got < 2 * BLOCK, "wasm={wasm}: {got} bytes for one {BLOCK}-byte block moved {ROUNDS} times: {stderr}");
    }
}

#[test]
fn a_shared_block_is_still_copied() {
    let src = program(true);
    for wasm in [false, true] {
        let (stdout, stderr) = run(&src, wasm);
        assert_eq!(stdout, EXPECTED, "wasm={wasm}");
        let got = measured(&stderr, wasm);
        let floor = if wasm { ROUNDS * BLOCK } else { 2 * BLOCK };
        assert!(got >= floor, "wasm={wasm}: {got} bytes, expected a copy per round: {stderr}");
    }
}

#[test]
fn explain_copies_lists_a_taking_thaw_as_shared_only() {
    let dir = tempfile::tempdir().expect("scratch");
    let file = dir.path().join("keep.almd");
    std::fs::write(&file, program(false)).expect("source");
    let out = Command::new(env!("CARGO_BIN_EXE_almide"))
        .arg("build")
        .arg(&file)
        .args(["--target", "wasm", "--explain-copies", "-o"])
        .arg(dir.path().join("keep.wasm"))
        .output()
        .expect("build");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    assert!(stderr.contains("no place in this program always copies a whole block"), "{stderr}");
    assert!(stderr.contains("only if it is shared"), "{stderr}");
}

/// `bytes.swap` moves a buffer out of a `mut` parameter, which cannot be
/// handed over, and copies nothing.
const SWAP: &str = "var SPARE: List[Bytes] = []

fn widened(mut m: Buf, need: Int) -> Unit =
  if need > bytes.len(m) then {
    var wide = bytes.buf(need)
    bytes.copy_from(wide, m, 0, 0, bytes.len(m))
    bytes.swap(m, wide)
    bytes.put_int(wide, 0, 0, U8)
    SPARE = SPARE + [bytes.freeze(wide)]
  } else ()

fn reloaded(mut m: Buf, need: Int) -> Unit = {
  var out = bytes.new_buf()
  bytes.swap(m, out)
  m = bytes.thaw(roomy(bytes.freeze(out), need))
}

fn roomy(m: Bytes, need: Int) -> Bytes = if bytes.len(m) >= need then m else bytes.zeros(need)

effect fn main() -> Unit = {
  var m = bytes.buf(1048576)
  bytes.put_int(m, 5, 7, U8)
  for i in 0..<32 {
    reloaded(m, 1048576)
    bytes.put_int(m, i, i, U8)
  }
  widened(m, 2097152)
  println(\"${bytes.len(m)} ${bytes.get_int(m, 5, U8)} ${bytes.get_int(m, 31, U8)} ${list.len(SPARE)} ${bytes.len(SPARE[0])} ${bytes.get_int(SPARE[0], 0, U8)}\")
}
";

#[test]
fn a_buffer_swapped_out_of_a_mut_parameter_is_not_copied() {
    for wasm in [false, true] {
        let (stdout, stderr) = run(SWAP, wasm);
        assert_eq!(stdout, "2097152 5 31 1 1048576 0\n", "wasm={wasm}");
        let got = measured(&stderr, wasm);
        assert!(got < 3 * BLOCK + BLOCK / 2, "wasm={wasm}: {got} bytes for a 1 MiB and a 2 MiB block: {stderr}");
    }
}
