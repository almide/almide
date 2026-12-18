use std::path::Path;
use std::process::Command;

const BLOCK: u64 = 65536;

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

fn other_name(beside: bool) -> &'static str {
    if beside { "word" } else { "keep" }
}

fn other_src(name: &str) -> String {
    format!("var SEEN: Bytes = bytes.new()\n\nfn {name}(m: Bytes, a: Int) -> Int = {{\n  SEEN = m\n  bytes.try_get_int(m, a, I64Le) ?? 0\n}}\n")
}

fn main_src(n: u32, name: &str) -> String {
    format!(
        r#"import self.cpu
import self.other

fn run(mut m: Buf, n: Int) -> Unit = {{
  for i in 0..<n {{
    cpu.single(m, 1, 128, 8)
    bytes.put_int(m, 512 + i % 1024, i % 256, U8)
  }}
}}

effect fn main() -> Unit = {{
  var m = bytes.buf({BLOCK})
  run(m, {n})
  println("${{bytes.try_get_int(m, 8, I64Le) ?? 0}} ${{other.{name}(bytes.to_bytes(m), 0)}}")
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

/// A function that only reads takes a `Span`: a `Buf` lent to it in a loop is
/// not copied, and neither is one read through a form (#5509).
#[test]
fn a_span_read_of_a_buf_copies_nothing() {
    let src = |n: u32| format!(
        r#"fn sum(m: Span, n: Int) -> Int = {{
  var s = 0
  for i in 0..<n {{
    s = s + (bytes.try_get_int(m, (i * 8) % 4096, U32Le) ?? 0)
  }}
  s
}}

effect fn main() -> Unit = {{
  var m = bytes.buf({BLOCK})
  var t = 0
  for k in 0..<{n} {{
    bytes.put_int(m, (k * 8) % 4096, k, U32Le)
    t = t + sum(m, 16)
  }}
  println("${{t}}")
}}
"#
    );
    let count = |n: u32| {
        let dir = tempfile::tempdir().expect("tempdir");
        let entry = dir.path().join("main.almd");
        std::fs::write(&entry, src(n)).expect("main");
        let out = Command::new(env!("CARGO_BIN_EXE_almide"))
            .current_dir(dir.path())
            .args(["run", entry.to_str().unwrap(), "--target", "wasm"])
            .env("ALMIDE_WASM_ALLOC_COUNT", "1")
            .output()
            .expect("almide run");
        let err = String::from_utf8_lossy(&out.stderr).to_string();
        assert!(out.status.success(), "{err}");
        let line = err.lines().find(|l| l.starts_with("__ALMD_WASM_ALLOC")).unwrap_or_else(|| panic!("no counter line: {err}")).to_string();
        line.split_whitespace().find_map(|w| w.strip_prefix("bytes=")).expect("bytes=").parse::<u64>().expect("count")
    };
    let (short, long) = (count(1000), count(2000));
    assert!(long - short < BLOCK, "1000 more lends of a Buf to a Span allocated {} more bytes ({short} -> {long})", long - short);
}

/// A form is a constant at the call, and the call compiles to the function
/// for that form: nothing in the program chooses a form at run time.
#[test]
fn a_form_call_compiles_to_the_function_for_its_form() {
    use almide::ir::visit::{walk_expr, IrVisitor};
    use almide::ir::{CallTarget, IrExpr, IrExprKind};
    struct Calls(Vec<String>);
    impl IrVisitor for Calls {
        fn visit_expr(&mut self, e: &IrExpr) {
            if let IrExprKind::Call { target: CallTarget::Module { module, func, .. }, .. } = &e.kind {
                self.0.push(format!("{module}.{func}"));
            }
            walk_expr(self, e);
        }
    }
    let src = "effect fn main() -> Unit = {\n  var b = bytes.buf(16)\n  bytes.put_int(b, 0, 7, U32Le)\n  bytes.put_float(b, 8, 1.5, F64Be)\n  println(\"${bytes.try_get_int(b, 0, U32Le) ?? 0} ${bytes.try_get_float(b, 8, F64Be) ?? 0.0}\")\n}\n";
    let ir = almide::wasm_leg::lower_to_ir("main.almd", src).expect("lowers");
    let mut calls = Calls(Vec::new());
    for f in ir.functions.iter().chain(ir.modules.iter().flat_map(|m| &m.functions)) {
        calls.visit_expr(&f.body);
    }
    for want in ["bytes.put_u32_le", "bytes.put_f64_be", "bytes.try_get_u32_le", "bytes.try_get_f64_be"] {
        assert!(calls.0.iter().any(|c| c == want), "no call to {want}: {:?}", calls.0);
    }
    for dispatch in ["bytes.get_int", "bytes.try_get_int", "bytes.put_int", "bytes.get_float", "bytes.try_get_float", "bytes.put_float"] {
        assert!(!calls.0.iter().any(|c| c == dispatch), "a call to {dispatch} is left: a form is chosen at run time: {:?}", calls.0);
    }
}
