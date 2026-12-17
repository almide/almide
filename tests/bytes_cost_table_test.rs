use std::path::Path;
use std::process::Command;

const BLOCK: u64 = 65536;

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

const TABLE: &str = r#"fn word(m: Bytes, a: Int) -> Int = bytes.get_int(m, a, I64Le) ?? 0

fn at(m: Bytes, a: Int) -> Int = {
  let f = word(m, 64)
  if f < 0 then -1 else f + a
}
"#;

fn other_name(beside: bool) -> &'static str {
    if beside { "word" } else { "keep" }
}

fn other_src(name: &str) -> String {
    format!("var SEEN: Bytes = bytes.new()\n\nfn {name}(m: Bytes, a: Int) -> Int = {{\n  SEEN = m\n  bytes.get_i64_le(m, a) ?? 0\n}}\n")
}

fn main_src(n: u32, name: &str) -> String {
    format!(
        r#"import self.cpu
import self.other

fn run(mut m: Bytes, n: Int) -> Unit = {{
  for i in 0..<n {{
    cpu.single(m, 1, 128, 8)
    bytes.put_u8(m, 512 + i % 1024, i % 256)
  }}
}}

effect fn main() -> Unit = {{
  var m = bytes.zeros({BLOCK})
  run(m, {n})
  println("${{bytes.get_i64_le(m, 8) ?? 0}} ${{other.{name}(m, 0)}}")
}}
"#
    )
}

fn write_project(root: &Path, n: u32, beside: bool) -> std::path::PathBuf {
    let name = other_name(beside);
    std::fs::create_dir_all(root.join("src")).expect("mkdir src");
    std::fs::write(root.join("almide.toml"), "[package]\nname = \"costrow\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = [\"IO.stdout\"]\n").expect("manifest");
    std::fs::write(root.join("src/cpu.almd"), CPU).expect("cpu");
    std::fs::write(root.join("src/table.almd"), TABLE).expect("table");
    std::fs::write(root.join("src/other.almd"), other_src(name)).expect("other");
    let entry = root.join("src/main.almd");
    std::fs::write(&entry, main_src(n, name)).expect("main");
    entry
}

fn counted(n: u32, beside: bool, inline: bool) -> (u64, u64) {
    let dir = tempfile::tempdir().expect("tempdir");
    let entry = write_project(dir.path(), n, beside);
    let mut c = Command::new(env!("CARGO_BIN_EXE_almide"));
    c.current_dir(dir.path()).args(["run", entry.to_str().unwrap(), "--target", "wasm"]).env("ALMIDE_WASM_ALLOC_COUNT", "1");
    if !inline {
        c.env("ALMIDE_INLINE_OFF", "1");
    }
    let out = c.output().expect("almide run");
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "n={n} beside={beside} inline={inline}: {err}");
    let line = err.lines().find(|l| l.starts_with("__ALMD_WASM_ALLOC")).unwrap_or_else(|| panic!("no counter line: {err}"));
    let field = |k: &str| -> u64 {
        let v = line.split_whitespace().find_map(|w| w.strip_prefix(k)).unwrap_or_else(|| panic!("no {k} in {line}"));
        v.parse().expect("count")
    };
    (field("allocs="), field("bytes="))
}

#[test]
fn a_write_to_a_mut_bytes_copies_nothing_in_any_program() {
    for inline in [true, false] {
        for beside in [false, true] {
            let (short, long) = (counted(1000, beside, inline), counted(2000, beside, inline));
            assert!(
                long.1 - short.1 < BLOCK,
                "inline={inline} beside={beside}: 1000 more writes allocated {} more bytes, a whole {BLOCK}-byte block or more ({short:?} -> {long:?})",
                long.1 - short.1
            );
        }
        assert_eq!(counted(1000, false, inline), counted(1000, true, inline), "inline={inline}: the same writes allocate differently once the other module's fn is named `word`");
    }
}
