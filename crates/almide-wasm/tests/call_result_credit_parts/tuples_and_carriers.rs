fn destructure_program(n: u32, body: &str) -> String {
    format!(
        r#"fn mkt(v: Int) -> (Bytes, Int) = (bytes.zeros(64), v)

fn mks(v: Int) -> (String, List[Int]) = (int.to_string(v % 10) + "s", [v, v])

fn stamp(mut b: Buf, v: Int) -> Int = {{
  bytes.put_int(b, 0, v, U8)
  v
}}

effect fn estamp(mut b: Buf, v: Int) -> Int = {{
  bytes.put_int(b, 0, v, U8)
  ok(v)
}}

fn first(v: Int) -> Bytes = {{
  let (b, k) = mkt(v)
  b
}}

effect fn main() -> Unit = {{
  var total = 0
  for i in 0..<{n} {{
{body}
  }}
  println("${{total}}")
}}
"#
    )
}

#[test]
fn an_owned_tuple_destructure_releases_the_tuple_and_its_contents() {
    let rows = [
        ("let (b, k) = mkt(i)", "    let (b, k) = mkt(i)\n    total = total + bytes.len(b) + k - i", "64000", "512000"),
        (
            "let (s, xs) = mks(i)",
            "    let (s, xs) = mks(i)\n    total = total + string.len(s) + list.len(xs)",
            "4000",
            "32000",
        ),
        ("let (b, _) = mkt(i) in a tail", "    let b = first(i)\n    total = total + bytes.len(b)", "64000", "512000"),
        (
            "stamp(fresh buffer) — the mut-param value return",
            "    var b = bytes.zeros(64)\n    let r = stamp(b, 7)\n    total = total + r + (bytes.get(b, 0) ?? 0)",
            "14000",
            "112000",
        ),
        (
            "estamp(fresh buffer)! — the mut-param effect value return",
            "    var b = bytes.zeros(64)\n    let r = estamp(b, 7)!\n    total = total + r + (bytes.get(b, 0) ?? 0)",
            "14000",
            "112000",
        ),
    ]
    .map(|(name, body, e1, e8)| (name, growth_in(destructure_program, name, body, e1, e8)));
    let leaked: Vec<_> = rows.iter().filter(|(_, g)| *g != 0).collect();
    assert!(leaked.is_empty(), "B per call leaked: {leaked:?}");
}

#[test]
fn a_borrowed_tuple_destructure_keeps_its_subject() {
    let g = growth_in(
        destructure_program,
        "let t = mkt(i); let (b, k) = t; read t again",
        "    let t = mkt(i)\n    let (b, k) = t\n    let (c, _) = t\n    total = total + bytes.len(b) + bytes.len(c) + k - i",
        "128000",
        "1024000",
    );
    assert_eq!(g, 0, "borrowed destructure: {g} B per call");
}

fn to_option_program(n: u32, body: &str) -> String {
    format!(
        r#"effect fn mko(v: Int) -> Bytes = if v % 3 == 2 then err("skip") else ok(bytes.zeros(64))

fn mkr(v: Int) -> Result[Bytes, String] = if v % 3 == 2 then err("skip") else ok(bytes.zeros(64))

fn width(o: Bytes?) -> Int = match o {{
  some(b) => bytes.len(b),
  none => 1,
}}

effect fn main() -> Unit = {{
  var total = 0
  for i in 0..<{n} {{
{body}
  }}
  println("${{total}}")
}}
"#
    )
}

#[test]
fn an_owned_carrier_to_option_releases_the_some_cell() {
    let g = growth_in(
        to_option_program,
        "let o = mko(i)?",
        "    let o = mko(i)?\n    total = total + width(o)",
        "43021",
        "344042",
    );
    assert_eq!(g, 0, "owned `?`: {g} B per call leaked");
}

#[test]
fn a_borrowed_carrier_to_option_releases_the_some_cell() {
    let g = growth_in(
        to_option_program,
        "let r: Result = mkr(i); let o = r?",
        "    let r: Result[Bytes, String] = mkr(i)\n    let o = r?\n    let p = r?\n    total = total + width(o) + width(p)",
        "86042",
        "688084",
    );
    assert_eq!(g, 0, "borrowed `?`: {g} B per call leaked");
}

fn later_operand_err_program(n: u32, body: &str) -> String {
    format!(
        r#"effect fn word(x: String) -> String = {{
  guard x != "stop" else err("stopped")
  x + "!"
}}

fn tag(label: String) -> String = label + "."

fn join2(a: String, b: String) -> String = a + b

fn join3(a: String, b: String, c: String) -> String = a + b + c

effect fn produced(x: String) -> Int = string.len(join3(tag(x), word(x)!, tag(x)))

effect fn variable(x: String) -> Int = {{
  let y = x + "~"
  string.len(join2(y, word(x)!))
}}

effect fn nested(x: String) -> Int = string.len(join2(tag(x), join2(tag(x + "in"), word(x)!)))

effect fn module_op(x: String) -> Int = string.len(string.replace(tag(x), word(x)!, "z"))

effect fn map_entry(x: String) -> Int = {{
  let m = [tag(x): word(x)!]
  map.len(m)
}}

effect fn main() -> Unit = {{
  var total = 0
  for i in 0..<{n} {{
{body}
  }}
  println("${{total}}")
}}
"#
    )
}

#[test]
fn a_later_operand_that_propagates_releases_the_operands_before_it() {
    for f in ["produced", "variable", "nested", "module_op", "map_entry"] {
        let failing = format!("    total = total + (match {f}(\"stop\") {{ ok(v) => v, err(_) => 1 }})");
        flat_in(later_operand_err_program, &format!("{f} (err)"), &failing, "1000", "8000");
        let passing = format!("    total = total + (match {f}(\"s\") {{ ok(_) => 2, err(_) => 1 }})");
        flat_in(later_operand_err_program, &format!("{f} (ok)"), &passing, "2000", "16000");
    }
}
