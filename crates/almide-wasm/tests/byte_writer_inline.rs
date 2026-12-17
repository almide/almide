mod harness;
use harness::run_wasm;

const LEN: i64 = 16;

fn put_family() -> Vec<(String, i64, &'static str)> {
    let src = include_str!("../../../stdlib/bytes.almd");
    src.lines()
        .filter_map(|l| l.strip_prefix("fn put_"))
        .map(|rest| {
            let name = format!("put_{}", &rest[..rest.find('(').expect("a param list")]);
            let w = match name.as_str() {
                n if n.contains("64") => 8,
                n if n.contains("32") => 4,
                n if n.contains("16") => 2,
                _ => 1,
            };
            let kind = match name.as_str() {
                "put_bool" => "bool",
                n if n.starts_with("put_f") => "float",
                _ => "int",
            };
            (name, w, kind)
        })
        .collect()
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

fn reader(name: &str) -> String {
    let get = name.replacen("put_", "get_", 1);
    format!("fn rd(b: Bytes, p: Int) -> String = match bytes.{get}(b, p) {{\n  some(v) => \"${{v}}\",\n  none => \"none\",\n}}\n")
}

#[test]
fn every_writer_writes_its_window_at_both_edges() {
    for (name, w, kind) in put_family() {
        let last = LEN - w;
        let mut body = String::new();
        for v in values(kind) {
            body.push_str(&format!(
                "  bytes.{name}(b, 0, {v})\n  bytes.{name}(b, {last}, {v})\n  println(\"${{bytes.to_list(b)}}\")\n"
            ));
        }
        for p in [0, last, last + 1, -1, LEN + 5] {
            body.push_str(&format!("  println(\"{p}: ${{rd(b, {p})}}\")\n"));
        }
        let src = format!("{}\neffect fn main() -> Unit = {{\n  var b = bytes.zeros({LEN})\n{body}}}\n", reader(&name));
        let out = agree(&format!("wr_{name}"), &src);
        assert!(out.contains(&format!("{}: none", last + 1)), "{name}: the read past the window answered:\n{out}");
        assert_eq!(almide_wasm::writer_sites(&ir_of(&format!("wr_{name}"), &src)).len(), 2 * values(kind).len(), "{name}");
    }
}

#[test]
fn every_writer_aborts_outside_its_window() {
    for (name, w, kind) in put_family() {
        let v = values(kind)[0];
        for p in [LEN - w + 1, -1, LEN + 3, i64::MAX] {
            let src = format!(
                "effect fn main() -> Unit = {{\n  var b = bytes.zeros({LEN})\n  bytes.{name}(b, {p}, {v})\n  println(\"unreachable\")\n}}\n"
            );
            let case = format!("wr_abort_{name}");
            let ((exit, out, err), (iexit, _, ierr)) = both(&case, &src);
            let msg = format!("bytes.{name}: {w}-byte write at {p} is out of range for length {LEN}");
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
    for (name, _, kind) in &fam {
        body.push_str(&format!("  bytes.{name}(b, 8, {})\n", values(kind)[0]));
    }
    let src = format!(
        r#"fn put_mine(mut b: Buf, pos: Int, x: Int) -> Unit = if pos >= 0 then bytes.put_int(b, pos, x, U8) else ()

effect fn main() -> Unit = {{
  var b = bytes.buf({LEN})
{body}  put_mine(b, 1, 7)
  bytes.append_int(b, 9, U8)
  println("${{bytes.to_list(b)}} ${{bytes.get_int(b, 1, U8) ?? -1}}")
}}
"#
    );
    agree("wr_family", &src);
    let mut sites = almide_wasm::writer_sites(&ir_of("wr_family", &src));
    sites.sort();
    let mut want: Vec<String> = fam.iter().map(|(n, _, _)| format!("bytes.{n}")).chain(["bytes.put_u8".to_string()]).collect();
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
    let src = r#"fn w4(mut b: Bytes, p: Int) -> Unit = if p >= 0 and p <= bytes.len(b) - 2 then bytes.__set_u32_le(b, p, 0x01020304) else ()

effect fn main() -> Unit = {
  var b = bytes.zeros(6)
  w4(b, 3)
  w4(b, 2)
  println("${bytes.to_list(b)}")
}
"#;
    assert_eq!(agree("wr_narrow", src), "[0, 0, 4, 3, 2, 1]\n");
}
