use std::path::Path;

const CPU: &str = r#"import self.table

fn peek(m: Span, a: Int, n: Int) -> Int = {
  let at = table.at(m, a)
  if at < 0 then 0 else bytes.try_get_int(m, at, I64Le) ?? 0
}

fn put(mut regs: Buf, at: Int, v: Int) -> Unit = bytes.put_int(regs, at, v, I64Le)

fn set_x(mut regs: Buf, n: Int, v: Int) -> Unit = {
  if n != 31 then put(regs, n * 8, v)
  if n == 40 then put(regs, 0, v + 1)
  if n == 41 then put(regs, 8, v + 2)
  if n == 42 then put(regs, 16, v + 3)
}

fn single(mut m: Buf, t: Int, a: Int, w: Int) -> Unit = {
  set_x(m, t, peek(m, a, w))
}
"#;

const TABLE: &str = r#"fn word(m: Span, a: Int) -> Int = bytes.try_get_int(m, a, I64Le) ?? 0

fn at(m: Span, a: Int) -> Int = {
  let f = word(m, 64)
  if f < 0 then -1 else f + a
}
"#;

const OTHER: &str = r#"var SEEN: Bytes = bytes.new()

fn word(m: Bytes, a: Int) -> Int = {
  SEEN = m
  bytes.try_get_int(m, a, I64Le) ?? 0
}
"#;

fn main_src(with_other: bool) -> String {
    let (import, use_it) = if with_other { ("import self.other\n", " ${other.word(bytes.to_bytes(m), 0)}") } else { ("", "") };
    format!(
        r#"import self.cpu
{import}
fn run(mut m: Buf, n: Int) -> Unit = {{
  for _ in 0..<n {{
    cpu.single(m, 1, 128, 8)
  }}
}}

effect fn main() -> Unit = {{
  var m = bytes.buf(1048576)
  run(m, 8)
  println("${{bytes.try_get_int(m, 8, I64Le) ?? 0}}{use_it}")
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
    // SAFETY: this test binary holds this one test, so no other thread reads
    // the environment while it is set.
    unsafe { std::env::set_var("ALMIDE_INLINE_OFF", "1") };
    let alone = single_frames(false);
    let beside = single_frames(true);
    assert_eq!(alone, beside, "single's frame differs once another module has a fn named `word`");
}
