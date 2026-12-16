//! #5507: a call that writes a buffer it is lent `mut` and reads the same
//! buffer through a user function in another argument,
//! `set_x(m, t, peek(m, a, w))`, must take the same reference-count steps in
//! every program. It did not: whether `m` was handed to `set_x` without a
//! second reference depended on whether some other module had a function of
//! the same name as one `peek` calls, so adding an unrelated module made
//! every write in `set_x` copy the whole buffer. The read is now bound before
//! the call, so the frame of the function holding that call is the same with
//! and without the other module.

use std::path::Path;

const CPU: &str = r#"import self.table

fn peek(m: Bytes, a: Int, n: Int) -> Int = {
  let at = table.at(m, a)
  if at < 0 then 0 else bytes.get_i64_le(m, at) ?? 0
}

fn put(mut regs: Bytes, at: Int, v: Int) -> Unit = bytes.put_i64_le(regs, at, v)

fn set_x(mut regs: Bytes, n: Int, v: Int) -> Unit = {
  if n != 31 then put(regs, n * 8, v)
  if n == 40 then put(regs, 0, v + 1)
  if n == 41 then put(regs, 8, v + 2)
  if n == 42 then put(regs, 16, v + 3)
}

fn single(mut m: Bytes, t: Int, a: Int, w: Int) -> Unit = {
  set_x(m, t, peek(m, a, w))
}
"#;

const TABLE: &str = r#"fn word(m: Bytes, a: Int) -> Int = bytes.get_i64_le(m, a) ?? 0

fn at(m: Bytes, a: Int) -> Int = {
  let f = word(m, 64)
  if f < 0 then -1 else f + a
}
"#;

/// Another `word`, which keeps the buffer it reads in a global.
const OTHER: &str = r#"var SEEN: Bytes = bytes.new()

fn word(m: Bytes, a: Int) -> Int = {
  SEEN = m
  bytes.get_i64_le(m, a) ?? 0
}
"#;

fn main_src(with_other: bool) -> String {
    let (import, use_it) = if with_other { ("import self.other\n", " ${other.word(m, 0)}") } else { ("", "") };
    format!(
        r#"import self.cpu
{import}
fn run(mut m: Bytes, n: Int) -> Unit = {{
  for _ in 0..<n {{
    cpu.single(m, 1, 128, 8)
  }}
}}

effect fn main() -> Unit = {{
  var m = bytes.zeros(1048576)
  run(m, 8)
  println("${{bytes.get_i64_le(m, 8) ?? 0}}{use_it}")
}}
"#
    )
}

fn write_project(root: &Path, with_other: bool) -> std::path::PathBuf {
    std::fs::create_dir_all(root.join("src")).expect("mkdir src");
    std::fs::write(root.join("almide.toml"), "[package]\nname = \"mutread\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = [\"IO.stdout\"]\n").expect("manifest");
    std::fs::write(root.join("src/cpu.almd"), CPU).expect("cpu");
    std::fs::write(root.join("src/table.almd"), TABLE).expect("table");
    if with_other {
        std::fs::write(root.join("src/other.almd"), OTHER).expect("other");
    }
    let entry = root.join("src/main.almd");
    std::fs::write(&entry, main_src(with_other)).expect("main");
    entry
}

/// The ownership certificate of every frame whose name ends in `single`.
fn single_frames(with_other: bool) -> Vec<String> {
    let dir = tempfile::tempdir().expect("tempdir");
    let entry = write_project(dir.path(), with_other);
    let source = std::fs::read_to_string(&entry).expect("read entry");
    let ir = almide::wasm_leg::lower_to_ir(entry.to_str().unwrap(), &source).expect("front");
    almide_wasm::witness::start_collecting();
    let emitted = almide_wasm::emit_program(&ir);
    let certs = almide_wasm::witness::take();
    emitted.expect("emits");
    let frames: Vec<String> = certs.into_iter().filter(|(n, _)| n == "single" || n.ends_with(".single")).map(|(_, c)| c).collect();
    assert!(!frames.is_empty(), "no frame for single (with_other: {with_other})");
    frames
}

#[test]
fn a_read_through_a_user_call_beside_a_mut_buffer_takes_the_same_steps_in_every_program() {
    // The inliner would fold `single` away in a program this small; the
    // program that found #5507 kept it a call.
    // SAFETY: this test binary holds this one test, so no other thread reads
    // the environment while it is set.
    unsafe { std::env::set_var("ALMIDE_INLINE_OFF", "1") };
    let alone = single_frames(false);
    let beside = single_frames(true);
    assert_eq!(alone, beside, "single's frame differs once another module has a fn named `word`");
}
