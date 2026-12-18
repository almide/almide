mod harness;
use harness::run_wasm;

const LEN: i64 = 16;

/// One cell of the writer matrix: the function it compiles to (the site
/// the inliner reports), the call a program writes, its width and its kind.
#[derive(Debug)]
struct Cell {
    site: String,
    call: String,
    w: i64,
    kind: &'static str,
}

impl Cell {
    /// `bytes.put_int(b, at, v, U32Le)`, or `bytes.put_bool(b, at, v)`.
    fn write(&self, at: impl std::fmt::Display, v: &str) -> String {
        match self.call.split_once(' ') {
            Some((f, form)) => format!("bytes.{f}(b, {at}, {v}, {form})"),
            None => format!("bytes.{}(b, {at}, {v})", self.call),
        }
    }

    /// The name the out-of-range message gives: `put_int(.., U32Le)`.
    fn written(&self) -> String {
        match self.call.split_once(' ') {
            Some((f, form)) => format!("{f}(.., {form})"),
            None => self.call.clone(),
        }
    }

    /// The read of the same cell: `bytes.try_get_int(b, p, U32Le)`.
    fn read(&self) -> String {
        match self.call.split_once(' ') {
            Some((f, form)) => format!("bytes.{}(b, p, {form})", f.replacen("put_", "try_get_", 1)),
            None => format!("bytes.{}(b, p)", self.call.replacen("put_", "try_get_", 1)),
        }
    }
}

/// Every form of `put_int` and `put_float` (#5509), and `put_bool`.
fn put_family() -> Vec<Cell> {
    let ints = [("U8", "u8", 1), ("I8", "i8", 1), ("U16Le", "u16_le", 2), ("U16Be", "u16_be", 2), ("I16Le", "i16_le", 2), ("I16Be", "i16_be", 2), ("U32Le", "u32_le", 4), ("U32Be", "u32_be", 4), ("I32Le", "i32_le", 4), ("I32Be", "i32_be", 4), ("I64Le", "i64_le", 8), ("I64Be", "i64_be", 8)];
    let floats = [("F16Le", "f16_le", 2), ("F16Be", "f16_be", 2), ("F32Le", "f32_le", 4), ("F32Be", "f32_be", 4), ("F64Le", "f64_le", 8), ("F64Be", "f64_be", 8)];
    let mut cells: Vec<Cell> = ints.iter().map(|(c, s, w)| Cell { site: format!("put_{s}"), call: format!("put_int {c}"), w: *w, kind: "int" }).collect();
    cells.extend(floats.iter().map(|(c, s, w)| Cell { site: format!("put_{s}"), call: format!("put_float {c}"), w: *w, kind: "float" }));
    cells.push(Cell { site: "put_bool".into(), call: "put_bool".into(), w: 1, kind: "bool" });
    cells
}

fn ir_of(name: &str, src: &str) -> almide_ir::IrProgram {
    almide_spine::s5::lower_to_ir(&format!("{name}.almd"), src).expect("lowers")
}

fn both(name: &str, src: &str) -> ((i32, String, String), (i32, String, String)) {
    let bytes = almide_wasm::emit_program(&ir_of(name, src)).expect("emits");
    let r = run_wasm(&bytes).expect("runs");
    let i = almide_spine::s5::run_file(&format!("{name}.almd"), src).expect("interp runs");
    ((r.exit, r.stdout, r.stderr), (i.exit, i.stdout, i.stderr))
}

fn agree(name: &str, src: &str) -> String {
    let ((exit, out, err), (iexit, iout, ierr)) = both(name, src);
    assert_eq!(exit, 0, "{name}: wasm exited {exit}: {err}");
    assert_eq!(iexit, 0, "{name}: oracle exited {iexit}: {ierr}");
    assert_eq!(out, iout, "{name}: wasm and the interpreter disagree");
    out
}

fn values(kind: &str) -> Vec<&'static str> {
    match kind {
        "bool" => vec!["true", "false"],
        "float" => vec![
            "1.5",
            "-0.0",
            "float.from_bits(0x7FF0000000000001)",
            "-float.from_bits(0x7FF8000000000123)",
            "1.0 / 0.0",
            "-1.0 / 0.0",
            "1.0e-45",
            "65504.0",
        ],
        _ => vec!["-1", "0x0102030405060708", "128", "-32769", "255"],
    }
}

fn reader(cell: &Cell) -> String {
    format!("fn rd(b: Span, p: Int) -> String = match {} {{\n  some(v) => \"${{v}}\",\n  none => \"none\",\n}}\n", cell.read())
}

#[test]
fn every_writer_writes_its_window_at_both_edges() {
    for cell in put_family() {
        let (name, kind) = (&cell.site, cell.kind);
        let last = LEN - cell.w;
        let mut body = String::new();
        for v in values(kind) {
            body.push_str(&format!("  {}\n  {}\n  println(\"${{bytes.to_list(b)}}\")\n", cell.write(0, v), cell.write(last, v)));
        }
        for p in [0, last, last + 1, -1, LEN + 5] {
            body.push_str(&format!("  println(\"{p}: ${{rd(b, {p})}}\")\n"));
        }
        let src = format!("{}\neffect fn main() -> Unit = {{\n  var b = bytes.buf({LEN})\n{body}}}\n", reader(&cell));
        let out = agree(&format!("wr_{name}"), &src);
        assert!(out.contains(&format!("{}: none", last + 1)), "{name}: the read past the window answered:\n{out}");
        assert_eq!(almide_wasm::writer_sites(&ir_of(&format!("wr_{name}"), &src)).len(), 2 * values(kind).len(), "{name}");
    }
}

#[test]
fn every_writer_aborts_outside_its_window() {
    for cell in put_family() {
        let (name, w) = (&cell.site, cell.w);
        let v = values(cell.kind)[0];
        for p in [LEN - w + 1, -1, LEN + 3, i64::MAX] {
            let src = format!(
                "effect fn main() -> Unit = {{\n  var b = bytes.buf({LEN})\n  {}\n  println(\"unreachable\")\n}}\n",
                cell.write(p, v)
            );
            let case = format!("wr_abort_{name}");
            let ((exit, out, err), (iexit, _, ierr)) = both(&case, &src);
            let msg = format!("bytes.{}: {w}-byte write at {p} is out of range for length {LEN}", cell.written());
            assert_ne!(exit, 0, "{case} at {p}: wasm did not abort");
            assert_eq!(exit, iexit, "{case} at {p}: exit codes differ ({err} / {ierr})");
            assert!(out.is_empty(), "{case} at {p}: wasm ran past the abort: {out}");
            assert!(err.contains(&msg), "{case} at {p}: wasm said {err:?}, not {msg:?}");
            assert!(ierr.contains(&msg), "{case} at {p}: the oracle said {ierr:?}");
            assert_eq!(almide_wasm::writer_sites(&ir_of(&case, &src)), vec![format!("bytes.{name}")], "{case}");
        }
    }
}

#[test]
fn the_whole_family_and_nothing_else_inlines() {
    let fam = put_family();
    assert!(fam.len() >= 19, "the matrix lost cells: {fam:?}");
    let mut body = String::new();
    for cell in &fam {
        body.push_str(&format!("  {}\n", cell.write(8, values(cell.kind)[0])));
    }
    let src = format!(
        r#"fn put_mine(mut b: Buf, pos: Int, x: Int) -> Unit = if pos >= 0 then bytes.put_int(b, pos, x, U8) else ()

effect fn main() -> Unit = {{
  var b = bytes.buf({LEN})
{body}  put_mine(b, 1, 7)
  bytes.append_int(b, 9, U8)
  println("${{bytes.to_list(b)}} ${{bytes.try_get_int(b, 1, U8) ?? -1}}")
}}
"#
    );
    agree("wr_family", &src);
    let mut sites = almide_wasm::writer_sites(&ir_of("wr_family", &src));
    sites.sort();
    let mut want: Vec<String> = fam.iter().map(|c| format!("bytes.{}", c.site)).chain(["bytes.put_u8".to_string()]).collect();
    want.sort();
    assert_eq!(sites, want);
}

#[test]
fn inlined_writes_keep_value_semantics() {
    let src = r#"var g = bytes.buf(4)

fn fill(mut b: Buf, x: Int) -> Unit = {
  bytes.put_int(b, 0, x, U16Le)
  bytes.put_int(b, 2, x, U16Be)
}

effect fn main() -> Unit = {
  var b = bytes.buf(4)
  let snap = bytes.copy(b)
  bytes.put_int(b, 0, 0x01020304, U32Le)
  fill(b, 0x0506)
  bytes.put_int(g, 3, -2, I8)
  let gs = bytes.copy(g)
  bytes.put_int(g, 0, 1, U8)
  println("${bytes.to_list(snap)} ${bytes.to_list(b)} ${bytes.to_list(gs)} ${bytes.to_list(g)}")
}
"#;
    let out = agree("wr_alias", src);
    assert_eq!(out, "[0, 0, 0, 0] [6, 5, 5, 6] [0, 0, 0, 254] [1, 0, 0, 254]\n");
    assert_eq!(almide_wasm::writer_sites(&ir_of("wr_alias", src)).len(), 5);
}

#[test]
fn a_narrower_guard_keeps_the_sets_own_room_test() {
    let src = r#"fn w4(mut b: Buf, p: Int) -> Unit = if p >= 0 and p <= bytes.len(b) - 2 then bytes.__set_u32_le(b, p, 0x01020304) else ()

effect fn main() -> Unit = {
  var b = bytes.buf(6)
  w4(b, 3)
  w4(b, 2)
  println("${bytes.to_list(b)}")
}
"#;
    assert_eq!(agree("wr_narrow", src), "[0, 0, 4, 3, 2, 1]\n");
}
