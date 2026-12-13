mod harness;
use harness::run_wasm;

fn counts(src: &str) -> (String, u64, u64, u64) {
    let ir = almide_spine::s5::lower_to_ir("accumulator_growth.almd", src).expect("front");
    let bytes = {
        let _armed = almide_wasm::alloc_count::CountGuard::set();
        almide_wasm::emit_program(&ir).expect("the structural leg lowers the probe")
    };
    let r = run_wasm(&bytes).expect("run");
    let c = r.alloc_count.expect("the armed module exports the counters");
    (r.stdout, c.bytes, c.allocs, c.frees)
}

const PRELUDE: &str = r#"type Buf = { text: String, xs: List[Int], n: Int, ps: List[(Int, Int)] }
type Outer = { tag: Int, buf: Buf }
"#;

fn program(body: &str, n: u32) -> String {
    format!(
        "{PRELUDE}
effect fn main() -> Unit = {{
  var s = \"\"
  var b = Buf {{ text: \"\", xs: [], n: 0, ps: [] }}
  var o = Outer {{ tag: 0, buf: Buf {{ text: \"\", xs: [], n: 0, ps: [] }} }}
  for i in 0..<{n} {{
    {body}
  }}
  println(\"${{string.len(s)}} ${{string.len(b.text)}} ${{list.len(b.xs)}} ${{list.len(o.buf.xs)}}\")
}}
"
    )
}

fn global_program(body: &str, n: u32) -> String {
    format!(
        "{PRELUDE}
var g = Buf {{ text: \"\", xs: [], n: 0, ps: [] }}
var go = Outer {{ tag: 0, buf: Buf {{ text: \"\", xs: [], n: 0, ps: [] }} }}

fn fill(n: Int) -> Unit = {{
  for i in 0..<n {{
    {body}
  }}
}}

effect fn main() -> Unit = {{
  fill({n})
  println(\"${{string.len(g.text)}} ${{list.len(g.xs)}} ${{list.len(go.buf.xs)}}\")
}}
"
    )
}

const SHAPES: [(&str, &str); 10] = [
    ("interpolation into a var", "s = \"${s}-${i}\""),
    ("concat into a string field", "b.text = b.text + \"ab\""),
    ("interpolation into a string field", "b.text = \"${b.text}-${i}\""),
    ("concat into a list field", "b.xs = b.xs + [i]"),
    ("push into a list field", "list.push(b.xs, i)"),
    ("push into a nested list field", "list.push(o.buf.xs, i)"),
    ("string push into a field", "string.push(b.text, \"ab\")"),
    ("push into a list field reading the root", "list.push(b.xs, i + b.n)"),
    ("push a tuple reading the root", "list.push(b.ps, (i, b.n))"),
    ("concat into a list field reading the root", "b.xs = b.xs + [i + b.n]"),
];

const GLOBAL_SHAPES: [(&str, &str); 5] = [
    ("push into a global's list field", "list.push(g.xs, i)"),
    ("push into a global's nested list field", "list.push(go.buf.xs, i)"),
    ("concat into a global's list field", "g.xs = g.xs + [i]"),
    ("string push into a global's field", "string.push(g.text, \"ab\")"),
    ("push a tuple reading the global", "list.push(g.ps, (i, g.n))"),
];

#[test]
fn field_and_interpolation_accumulators_grow_linearly() {
    let local = SHAPES.iter().map(|&(name, body)| (name, program(body, 4000), program(body, 8000)));
    let global = GLOBAL_SHAPES.iter().map(|&(name, body)| (name, global_program(body, 4000), global_program(body, 8000)));
    let mut failures = Vec::new();
    for (name, small_src, large_src) in local.chain(global) {
        let (_, small, a1, f1) = counts(&small_src);
        let (_, large, a2, f2) = counts(&large_src);
        assert_eq!(a1, f1, "{name}: n=4000 leaked {} block(s)", a1 - f1);
        assert_eq!(a2, f2, "{name}: n=8000 leaked {} block(s)", a2 - f2);
        eprintln!("{name}: {small} -> {large} bytes");
        if large * 2 > small * 5 {
            failures.push(format!("{name}: {small} -> {large} bytes ({:.2}x per doubling)", large as f64 / small as f64));
        }
    }
    assert!(failures.is_empty(), "quadratic accumulators on wasm:\n{}", failures.join("\n"));
}

const ALIASING: &str = r#"type Buf = { text: String, xs: List[Int], n: Int }
type Outer = { tag: Int, buf: Buf }
type Names = { all: List[String], keep: String }

fn record_copy(n: Int) -> String = {
  var b = Buf { text: "r", xs: [7], n: 0 }
  let old = b
  for i in 0..<n {
    b.text = b.text + "+"
    b.xs = b.xs + [i]
    b.text = "${b.text}${i}"
  }
  "${old.text} ${old.xs} ${b.text} ${b.xs}"
}

fn field_copy(n: Int) -> String = {
  var b = Buf { text: "f", xs: [1], n: 0 }
  let t = b.text
  let ys = b.xs
  for i in 0..<n {
    b.text = "${b.text}${i}"
    b.xs = b.xs + [i]
  }
  "${t} ${ys} ${b.text} ${b.xs}"
}

fn copy_inside(n: Int) -> String = {
  var b = Buf { text: "c", xs: [], n: 0 }
  var log = ""
  for i in 0..<n {
    let snap = b.text
    b.text = b.text + "${i}"
    log = "${log}${snap}|"
  }
  "${log} ${b.text}"
}

fn rereads(n: Int) -> String = {
  var b = Buf { text: "x", xs: [2], n: 0 }
  for _ in 0..<n {
    b.text = b.text + b.text
    b.xs = b.xs + b.xs
    b.text = "${b.text}${b.n}${b.text}"
    b.text = "<${b.text}>"
    b.n = b.n + 1
  }
  "${b.text} ${b.xs}"
}

fn nested(n: Int) -> String = {
  var o = Outer { tag: 1, buf: Buf { text: "n", xs: [], n: 0 } }
  let mid = o.buf
  for i in 0..<n {
    o.buf.text = "${o.buf.text}${i}"
    o.buf.xs = o.buf.xs + [i]
    o.buf.text = o.buf.text + "."
  }
  "${mid.text} ${mid.xs} ${o.buf.text} ${o.buf.xs} ${o.tag}"
}

fn var_interp(n: Int) -> String = {
  var s = "v"
  let keep = s
  var t = "w"
  for i in 0..<n {
    s = "${s}${i}"
    t = "${t}${s}"
  }
  "${keep} ${s} ${t}"
}

fn tag(i: Int) -> String = "<${i}>"

var gb = Buf { text: "g", xs: [5], n: 0 }

fn next(i: Int) -> Int = i * 2

fn field_push(n: Int) -> String = {
  var b = Buf { text: "p", xs: [3], n: 0 }
  let old = b
  let ys = b.xs
  for i in 0..<n {
    list.push(b.xs, i)
    string.push(b.text, "+")
  }
  "${old.xs} ${old.text} ${ys} ${b.xs} ${b.text}"
}

fn global_push(n: Int) -> String = {
  let old = gb
  let ys = gb.xs
  for i in 0..<n {
    list.push(gb.xs, i * 2)
    string.push(gb.text, "+")
  }
  list.push(gb.xs, next(9))
  gb.xs = gb.xs + [next(10)]
  "${old.xs} ${old.text} ${ys} ${gb.xs} ${gb.text}"
}

fn produced_parts(n: Int) -> String = {
  var s = "s"
  var b = Buf { text: "b", xs: [], n: 0 }
  var nm = Names { all: [], keep: "k" }
  let first = nm
  for i in 0..<n {
    s = "${s}${tag(i)}-${string.repeat("z", i)}"
    b.text = "${b.text}${tag(i)}"
    b.text = b.text + tag(i + 10)
    nm.all = nm.all + [tag(i)]
  }
  "${s} ${b.text} ${nm.all} ${first.all}"
}

// #4790: elements that read the root. `old` keeps the pre-loop record; the
// `list.len` row reads through a call and keeps the copying write; a pushed
// string read from the root is shared, so the next append to it copies.
fn root_reads(n: Int) -> String = {
  var b = Buf { text: "q", xs: [1], n: 4 }
  let old = b
  for i in 0..<n {
    list.push(b.xs, i + b.n)
    b.xs = b.xs + [list.len(b.xs)]
    b.n = b.n + 1
  }
  "${old.xs} ${old.n} ${b.xs} ${b.n}"
}

fn root_strings(n: Int) -> String = {
  var nm = Names { all: [], keep: "k" }
  for i in 0..<n {
    list.push(nm.all, nm.keep)
    nm.keep = nm.keep + "${i}"
  }
  "${nm.all} ${nm.keep}"
}

effect fn main() -> Unit = {
  println(produced_parts(3))
  println(record_copy(3))
  println(field_copy(3))
  println(copy_inside(3))
  println(rereads(2))
  println(nested(3))
  println(var_interp(3))
  println(field_push(3))
  println(global_push(3))
  println(root_reads(3))
  println(root_strings(3))
}
"#;

const ALIASING_NATIVE: &str = "s<0>-<1>-z<2>-zz b<0><10><1><11><2><12> [\"<0>\", \"<1>\", \"<2>\"] []
r [7] r+0+1+2 [7, 0, 1, 2]
f [1] f012 [1, 0, 1, 2]
c|c0|c01| c012
<<xx0xx><xx0xx>1<xx0xx><xx0xx>> [2, 2, 2, 2]
n [] n0.1.2. [0, 1, 2] 1
v v012 wv0v01v012
[3] p [3] [3, 0, 1, 2] p+++
[5] g [5] [5, 0, 2, 4, 18, 20] g+++
[1] 4 [1, 4, 2, 6, 4, 8, 6] 7
[\"k\", \"k0\", \"k01\"] k012
";

#[test]
fn aliasing_shapes_keep_their_copies_and_match_native() {
    let (out, _, allocs, frees) = counts(ALIASING);
    assert_eq!(out, ALIASING_NATIVE);
    assert_eq!(allocs, frees, "the aliasing probe leaked {} block(s)", allocs - frees);
}

#[test]
fn the_window_frames_certify() {
    let ir = almide_spine::s5::lower_to_ir("accumulator_growth.almd", ALIASING).expect("front");
    almide_wasm::witness::start_collecting();
    let _ = almide_wasm::emit_program(&ir).expect("the structural leg lowers the probe");
    let w: std::collections::BTreeMap<String, String> = almide_wasm::witness::take().into_iter().collect();
    for name in [
        "produced_parts",
        "record_copy",
        "field_copy",
        "copy_inside",
        "rereads",
        "nested",
        "var_interp",
        "field_push",
        "global_push",
        "root_reads",
        "root_strings",
    ] {
        let cert = w.get(name).unwrap_or_else(|| panic!("{name} must be witnessed; got {:?}", w.keys()));
        assert!(
            almide_verify::check(almide_verify::Property::Ownership, cert.as_bytes()),
            "{name}'s certificate is refused:\n{cert}"
        );
    }
}
