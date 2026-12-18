mod harness;
use harness::run_wasm;

fn get_family() -> Vec<(String, &'static str)> {
    let src = include_str!("../../../stdlib/bytes.almd");
    let lines: Vec<&str> = src.lines().collect();
    lines
        .iter()
        .enumerate()
        .filter_map(|(k, l)| {
            let rest = l.strip_prefix("mod fn try_get_").or_else(|| l.strip_prefix("fn try_get_"))?;
            let name = format!("try_get_{}", &rest[..rest.find('(')?]);
            let body = format!("{} {}", l, lines.get(k + 1).unwrap_or(&""));
            let checked = body.contains("then some(bytes.__read_") || l.ends_with(" = bytes.get(b, pos)");
            if name.ends_with("_array") || !checked {
                return None;
            }
            let kind = if l.contains("-> Bool?") {
                "bool"
            } else if l.contains("-> Float?") {
                "float"
            } else {
                "int"
            };
            Some((name, kind))
        })
        .collect()
}

/// The call a program writes for a reader the matrix names by the function it
/// compiles to (#5509): `try_get_u32_le` is `bytes.try_get_int(b, p, U32Le)`.
fn call(name: &str, p: &str) -> String {
    let Some(rest) = name.strip_prefix("try_get_").filter(|r| *r != "bool") else {
        return format!("bytes.{name}(b, {p})");
    };
    let (kind, form) = match rest {
        "u8" => ("int", "U8".to_string()),
        "i8" => ("int", "I8".to_string()),
        _ => {
            let (w, order) = rest.split_once('_').expect("a width and an order");
            let kind = if w.starts_with('f') { "float" } else { "int" };
            (kind, format!("{}{}", w.to_uppercase(), if order == "le" { "Le" } else { "Be" }))
        }
    };
    format!("bytes.try_get_{kind}(b, {p}, {form})")
}

fn sites(name: &str, src: &str) -> Vec<String> {
    almide_wasm::reader_sites(&ir_of(name, src)).into_iter().filter(|k| k.starts_with("bytes.")).collect()
}

fn ir_of(name: &str, src: &str) -> almide_ir::IrProgram {
    almide_spine::s5::lower_to_ir(&format!("{name}.almd"), src).expect("lowers")
}

fn agree(name: &str, src: &str) -> String {
    let bytes = almide_wasm::emit_program(&ir_of(name, src)).expect("emits");
    let r = run_wasm(&bytes).expect("runs");
    let i = almide_spine::s5::run_file(&format!("{name}.almd"), src).expect("interp runs");
    assert_eq!(r.exit, 0, "{name}: wasm exited {}: {}", r.exit, r.stderr);
    assert_eq!(i.exit, 0, "{name}: oracle exited {}: {}", i.exit, i.stderr);
    assert_eq!(r.stdout, i.stdout, "{name}: wasm and the interpreter disagree");
    r.stdout
}

fn fallback(kind: &str) -> &'static str {
    match kind {
        "bool" => "false",
        "float" => "-7.5",
        _ => "-7",
    }
}

#[test]
fn every_reader_reads_its_window_in_place_at_every_edge() {
    let fam = get_family();
    assert!(fam.len() >= 17, "the matrix lost cells: {fam:?}");
    assert!(fam.iter().any(|(n, _)| n == "try_get_u8"), "the one-byte read left the matrix: {fam:?}");
    for (name, kind) in fam {
        let d = fallback(kind);
        let mut body = String::new();
        let positions = ["0", "1", "8", "12", "14", "15", "16", "-1", "21", "9223372036854775807"];
        for p in positions {
            body.push_str(&format!(
                "  println(\"{p}: ${{{c} ?? {d}}} ${{match {c} {{ some(v) => \"${{v}}\", none => \"none\" }}}}\")\n",
                c = call(&name, p)
            ));
        }
        let src = format!(
            "effect fn main() -> Unit = {{\n  let b = bytes.from_list([1, 2, 3, 4, 128, 255, 127, 0, 63, 240, 0, 0, 192, 127, 0, 124])\n{body}}}\n"
        );
        let case = format!("rd_{name}");
        let out = agree(&case, &src);
        assert!(out.contains("-1: ") && out.contains("none\n"), "{name}: no read answered none:\n{out}");
        assert_eq!(sites(&case, &src).len(), 2 * positions.len(), "{name}: not every site read in place");
    }
}

#[test]
fn a_rewritten_site_keeps_the_calls_order() {
    let src = r#"effect fn at(p: Int) -> Int = {
  println("pos ${p}")
  p
}

effect fn dflt() -> Int = {
  println("fallback")
  -1
}

effect fn main() -> Unit = {
  let b = bytes.from_list([1, 0, 2, 0, 3, 0])
  let x = bytes.try_get_int(b, at(2)!, U16Le) ?? dflt()!
  let y = bytes.try_get_int(b, at(5)!, U16Le) ?? dflt()!
  let z = match bytes.try_get_int(b, at(4)!, U16Le) {
    some(v) => {
      println("some ${v}")
      v
    },
    none => {
      println("none")
      0
    },
  }
  let w = match bytes.try_get_int(b, at(-3)!, U16Le) {
    none => {
      println("none")
      0
    },
    some(v) => {
      println("some ${v}")
      v
    },
  }
  println("${x} ${y} ${z} ${w}")
}
"#;
    let out = agree("rd_order", src);
    assert_eq!(out, "pos 2\npos 5\nfallback\npos 4\nsome 3\npos -3\nnone\n2 -1 3 0\n");
    assert_eq!(sites("rd_order", src).len(), 4);
}

#[test]
fn only_a_module_reader_at_a_taking_apart_site_is_rewritten() {
    let src = r#"fn get_mine(b: Bytes, pos: Int) -> Int? = if pos >= 0 and pos < bytes.len(b) then some(pos * 2) else none

effect fn main() -> Unit = {
  let b = bytes.from_list([1, 2, 3, 4, 5])
  let kept = bytes.try_get_int(b, 1, U32Le)
  let g = match bytes.try_get_int(b, 0, U32Le) {
    some(v) if v > 100 => v,
    _ => 0,
  }
  println("${get_mine(b, 0) ?? 0} ${kept ?? 0} ${g} ${bytes.try_get_int(b, 0, U32Le) ?? 0}")
}
"#;
    let out = agree("rd_control", src);
    assert_eq!(out, "0 84148994 67305985 67305985\n");
    assert_eq!(sites("rd_control", src), vec!["bytes.try_get_u32_le".to_string()]);
}

#[test]
fn a_read_whose_fallback_never_returns_reads_in_place() {
    let src = r#"fn sum(b: Bytes, n: Int) -> Int = {
  var acc = 0
  var i = 0
  while i + 8 <= n {
    acc = acc + (bytes.try_get_int(b, i, I64Le) ?? panic("out of range")) + (bytes.try_get_int(b, i + 2, U16Le) ?? panic("out of range"))
    i = i + 8
  }
  acc
}

fn main() -> Unit = {
  let b = bytes.from_list([1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16])
  println("${sum(b, 16)}")
}
"#;
    assert_eq!(sites("reader_panic_fallback", src), vec!["bytes.try_get_i64_le", "bytes.try_get_u16_le"]);
    assert_eq!(agree("reader_panic_fallback", src), "1735596774209231896\n");
}

#[test]
fn a_read_past_the_end_with_a_never_returning_fallback_still_stops() {
    let src = r#"fn main() -> Unit = {
  let b = bytes.from_list([1, 2, 3])
  println("before")
  let v = bytes.try_get_int(b, 1, U32Le) ?? panic("past the end")
  println("${v}")
}
"#;
    assert!(!sites("reader_panic_past_end", src).is_empty(), "the site reads in place");
    let ir = ir_of("reader_panic_past_end", src);
    let w = run_wasm(&almide_wasm::emit_program(&ir).expect("emits")).expect("runs");
    let i = almide_spine::s5::run_file("reader_panic_past_end.almd", src).expect("interp runs");
    assert_ne!(w.exit, 0, "the wasm leg went on past the panic");
    assert_eq!(w.exit, i.exit, "the two legs exit differently");
    assert_eq!(w.stdout, "before\n");
    assert_eq!(w.stdout, i.stdout);
}

#[test]
fn a_one_byte_read_allocates_nothing() {
    let program = |n: usize| {
        format!(
            r#"fn sum(b: Span, n: Int) -> Int = {{
  var acc = 0
  for i in 0..<n {{
    acc = acc + (bytes.try_get_int(b, i, U8) ?? -1)
    acc = match bytes.try_get_int(b, i + 1, U8) {{
      some(v) => acc + v,
      none => acc - 1,
    }}
  }}
  acc
}}

fn bump(mut b: Buf, n: Int) -> Unit = {{
  for i in 0..<n {{
    bytes.put_int(b, i, (bytes.try_get_int(b, i, U8) ?? 0) + 1, U8)
  }}
}}

fn main() -> Unit = {{
  var b = bytes.thaw(bytes.repeat(bytes.from_list([255]), {n}))
  let before = sum(b, {n})
  bump(b, {n})
  println("${{before}} ${{sum(b, {n})}}")
}}
"#
        )
    };
    let allocs = |n: usize| {
        let ir = ir_of("rd_u8_allocs", &program(n));
        let _armed = almide_wasm::alloc_count::CountGuard::set();
        let r = run_wasm(&almide_wasm::emit_program(&ir).expect("emits")).expect("runs");
        assert_eq!(r.stdout, format!("{} -1\n", 2 * 255 * n - 256));
        let c = r.alloc_count.expect("the armed module exports the counters");
        assert_eq!(c.live(), 0, "every block is released by exit");
        c.allocs
    };
    agree("rd_u8_allocs", &program(10));
    assert_eq!(allocs(10), allocs(1000), "a one-byte read allocates");
}
