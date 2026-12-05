//! #5021 — the equal-run prefix (src/equal_run.rs): a loop that walks two
//! byte windows while they agree takes up to eight of its steps at once,
//! and then runs itself from where the prefix stopped.
//!
//! The claim is that the program does the same. Every case runs on the wasm
//! leg (with the prefix) and on the interpreter (which has none), and pins
//! the text: where the run ends for every length and every position of the
//! first difference, at each limit, at the buffer's end, and where the loop
//! aborts. The prefix's presence is read from the fn's own bytes (the op's
//! odd-byte mask is a constant nothing else emits), so a loop the pass must
//! leave alone is checked to have none.

mod harness;
use harness::run_wasm;

fn emit(name: &str, src: &str) -> Vec<u8> {
    let ir = almide_spine::s5::lower_to_ir(&format!("{name}.almd"), src).expect("lowers");
    almide_wasm::emit_program(&ir).expect("emits")
}

/// How many times the exported fn `name` holds the op's odd-byte mask: once
/// per prefix (nothing else an entry fn of these programs does emits it).
const ODD_BYTES: i64 = 0xFF00_FF00_FF00_FF00_u64 as i64;

fn prefixes(bytes: &[u8], name: &str) -> usize {
    use wasmparser::{ExternalKind, Operator, Parser, Payload, TypeRef};
    let (mut imported, mut index, mut bodies) = (0u32, None, Vec::new());
    for payload in Parser::new(0).parse_all(bytes) {
        match payload.expect("valid module") {
            Payload::ImportSection(r) => {
                for group in r {
                    for item in group.expect("imports") {
                        imported += u32::from(matches!(item.expect("import").1.ty, TypeRef::Func(_)));
                    }
                }
            }
            Payload::ExportSection(r) => {
                for e in r {
                    let e = e.expect("export");
                    if e.name == name && e.kind == ExternalKind::Func {
                        index = Some(e.index);
                    }
                }
            }
            Payload::CodeSectionEntry(body) => {
                let ops = body.get_operators_reader().expect("operators");
                let mask = |op: &wasmparser::Result<Operator<'_>>| matches!(op, Ok(Operator::I64Const { value }) if *value == ODD_BYTES);
                bodies.push(ops.into_iter().filter(mask).count());
            }
            _ => {}
        }
    }
    let index = index.unwrap_or_else(|| panic!("no exported fn `{name}`"));
    bodies[(index - imported) as usize]
}

/// Both legs, the pinned text, and the number of prefixes in each named fn.
fn check(name: &str, src: &str, expected: &str, fns: &[(&str, usize)]) {
    let bytes = emit(name, src);
    for (f, want) in fns {
        assert_eq!(prefixes(&bytes, f), *want, "{name}: the prefixes in `{f}`");
    }
    let run = run_wasm(&bytes).expect("runs");
    let interp = almide_spine::s5::run_file(&format!("{name}.almd"), src).expect("interp runs");
    assert_eq!(run.exit, interp.exit, "{name}: exit codes differ: {} / {}", run.stderr, interp.stderr);
    assert_eq!(run.stdout, interp.stdout, "{name}: wasm and the interpreter disagree");
    assert_eq!(run.stdout, expected, "{name}: both legs agree on the wrong text");
}

/// The kernel's shape: two limits and two indices into one buffer. For every
/// distance and every length of agreement from 0 to 40, the run ends at the
/// first difference — before, inside and after an 8-byte step.
#[test]
fn the_run_ends_at_the_first_difference_wherever_it_is() {
    check(
        "run_first_difference",
        r#"fn run(src: Bytes, a: Int, b: Int, cap: Int) -> Int = {
  let n = bytes.len(src)
  var m = 0
  while m < cap and b + m < n and src[a + m] == src[b + m] {
    m = m + 1
  }
  m
}

fn main() -> Unit = {
  var total = 0
  var checked = 0
  for same in 0..<41 {
    var buf = bytes.zeros(128)
    for k in 0..<128 {
      buf[k] = (k * 7 + 3) % 251
    }
    // The window at 64 repeats the one at 3 for `same` bytes, then differs.
    for k in 0..<same {
      buf[64 + k] = buf[3 + k]
    }
    buf[64 + same] = (buf[3 + same] + 1) % 256
    let got = run(buf, 3, 64, 1000)
    total = total + got
    checked = checked + (if got == same then 1 else 0)
  }
  println("${checked} of 41, total ${total}")
}
"#,
        "41 of 41, total 820\n",
        &[("run", 1)],
    );
}

/// Each limit stops the run where the loop's own test would: a cap on the
/// counter, a bound on an index, and the end of the buffer, at every
/// remainder of 8 — the bytes agree past all of them.
#[test]
fn each_limit_stops_the_run_at_its_own_step() {
    check(
        "run_limits",
        r#"fn run(src: Bytes, a: Int, b: Int, cap: Int, n: Int) -> Int = {
  var m = 0
  while m < cap and b + m < n and src[a + m] == src[b + m] {
    m = m + 1
  }
  m
}

fn main() -> Unit = {
  let buf = bytes.zeros(100)
  var caps: List[Int] = []
  for cap in 0..<20 {
    caps = caps + [run(buf, 0, 40, cap, 100)]
  }
  println("${caps}")
  var bounds: List[Int] = []
  for n in 40..<60 {
    bounds = bounds + [run(buf, 0, 40, 1000, n)]
  }
  println("${bounds}")
  var ends: List[Int] = []
  for b in 80..<100 {
    ends = ends + [run(buf, 0, b, 1000, 100)]
  }
  println("${ends}")
  println("${run(buf, 0, 40, 0 - 5, 100)} ${run(buf, 0, 40, 1000, 0 - 5)} ${run(buf, 0, 40, 7, 47)} ${run(buf, 0, 40, 8, 48)} ${run(buf, 0, 40, 9, 49)}")
}
"#,
        "[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19]\n\
[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19]\n\
[20, 19, 18, 17, 16, 15, 14, 13, 12, 11, 10, 9, 8, 7, 6, 5, 4, 3, 2, 1]\n\
0 0 7 8 9\n",
        &[("run", 1)],
    );
}

/// An index that leaves its buffer ABORTS, as the loop always did: the
/// prefix answers 0 there and the loop itself meets the index. The bytes
/// agree up to the end, and nothing but the buffer's end bounds the walk.
#[test]
fn an_index_past_the_end_still_aborts() {
    let src = |start: &str| {
        format!(
            r#"fn run(src: Bytes, a: Int, b: Int) -> Int = {{
  var m = 0
  while m < 1000 and src[a + m] == src[b + m] {{
    m = m + 1
  }}
  m
}}

fn main() -> Unit = {{
  let buf = bytes.zeros(64)
  println("start")
  println("${{run(buf, 0, {start})}}")
}}
"#
        )
    };
    for start in ["20", "56", "57", "63", "64", "0 - 1", "0 - 8", "4294967296", "9223372036854775800"] {
        let name = "run_abort";
        let program = src(start);
        let bytes = emit(name, &program);
        assert_eq!(prefixes(&bytes, "run"), 1);
        let run = run_wasm(&bytes).expect("runs");
        let interp = almide_spine::s5::run_file("run_abort.almd", &program).expect("interp runs");
        assert_ne!(run.exit, 0, "start {start}: the walk leaves the buffer and aborts");
        assert_eq!(run.exit, interp.exit, "start {start}: {} / {}", run.stderr, interp.stderr);
        assert_eq!(run.stdout, "start\n", "start {start}");
        assert_eq!(run.stdout, interp.stdout, "start {start}");
    }
}

/// Two buffers, a counter that starts above zero and is read after the loop,
/// a `<=` limit, a mirrored `>` limit and a conjunct that reads no counter.
#[test]
fn two_buffers_and_the_other_spellings_of_a_limit() {
    check(
        "run_two_buffers",
        r#"fn common(a: Bytes, b: Bytes, from: Int, on: Int) -> Int = {
  let last = bytes.len(a) - 1
  let nb = bytes.len(b)
  var i = from
  while on > 0 and i <= last and nb > i and a[i] == b[i] {
    i = i + 1
  }
  i
}

fn main() -> Unit = {
  let a = bytes.from_list([1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20])
  var b = bytes.from_list([1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 99, 19, 20, 21, 22])
  println("${common(a, b, 0, 1)} ${common(a, b, 3, 1)} ${common(a, b, 17, 1)} ${common(a, b, 18, 1)} ${common(a, b, 0, 0)}")
  b[17] = 18
  println("${common(a, b, 0, 1)} ${common(b, a, 0, 1)} ${common(a, a, 5, 1)}")
}
"#,
        "17 17 17 20 0\n20 20 20\n",
        &[("common", 1)],
    );
}

/// The ends of `Int`. A bound within 7 of the smallest Int makes `R - 7`
/// wrap to a huge value, and a counting side within 8 of its bound has no
/// whole step left: in both the prefix must not run, and the loop answers
/// as it always did. A bound that is the largest Int is an ordinary one.
/// (No case here makes the program itself overflow.)
#[test]
fn a_limit_at_either_end_of_int_is_not_stepped_over() {
    check(
        "run_int_ends",
        r#"fn bounded(a: Bytes, b: Bytes, n: Int) -> Int = {
  var i = 0
  while i < n and a[i] == b[i] {
    i = i + 1
  }
  i
}

fn shifted(a: Bytes, b: Bytes, x: Int, n: Int) -> Int = {
  var i = 0
  while x + i <= n and a[i] == b[i] {
    i = i + 1
  }
  i
}

fn main() -> Unit = {
  let a = bytes.zeros(40)
  var b = bytes.zeros(40)
  b[29] = 1
  let least = 0 - 9223372036854775807 - 1
  println("${bounded(a, b, least)} ${bounded(a, b, least + 3)} ${bounded(a, b, least + 7)} ${bounded(a, b, least + 8)} ${bounded(a, b, 9223372036854775807)}")
  let most = 9223372036854775807
  println("${shifted(a, b, most - 3, most - 1)} ${shifted(a, b, most - 12, most - 1)} ${shifted(a, b, least, least + 20)} ${shifted(a, b, least, least + 3)} ${shifted(a, b, 5, 4)}")
}
"#,
        "0 0 0 0 29\n3 12 21 4 0\n",
        &[("bounded", 1), ("shifted", 1)],
    );
}

/// Windows of ONE buffer that overlap (the second starts 1, 3 and 8 bytes
/// after the first), an index that subtracts, and a counter that is a
/// module-level variable read after the loop.
#[test]
fn overlapping_windows_and_a_subtracting_index() {
    check(
        "run_overlap",
        r#"var steps = 0

fn period(buf: Bytes, d: Int, n: Int) -> Int = {
  steps = 0
  while steps + d < n and buf[steps] == buf[d + steps] {
    steps = steps + 1
  }
  steps
}

fn back(buf: Bytes, hi: Int, n: Int) -> Int = {
  var k = 1
  while k <= n and buf[k - 1] == buf[hi + k - 1] {
    k = k + 1
  }
  k - 1
}

fn main() -> Unit = {
  var buf = bytes.zeros(64)
  for k in 0..<64 {
    buf[k] = k % 3
  }
  buf[40] = 9
  println("${period(buf, 1, 64)} ${period(buf, 3, 64)} ${period(buf, 6, 50)} ${period(buf, 8, 64)} ${steps}")
  println("${back(buf, 3, 30)} ${back(buf, 3, 61)} ${back(buf, 9, 20)} ${back(buf, 2, 10)}")
}
"#,
        "0 37 34 0 0\n30 37 20 0\n",
        &[("period", 1), ("back", 1)],
    );
}

/// What keeps its loop as it is: a body that does more than count, a step
/// of 2, a compare that is not the last conjunct, a list, an index the
/// counter enters twice, a limit whose bound calls. Each still answers as
/// the interpreter does.
#[test]
fn a_loop_that_is_not_an_equal_run_gets_no_prefix() {
    check(
        "run_not_admitted",
        r#"fn counts_too(a: Bytes, b: Bytes) -> Int = {
  var i = 0
  var seen = 0
  while i < bytes.len(a) - 1 and a[i] == b[i] {
    i = i + 1
    seen = seen + 1
  }
  seen
}

fn by_two(a: Bytes, b: Bytes, n: Int) -> Int = {
  var i = 0
  while i < n and a[i] == b[i] {
    i = i + 2
  }
  i
}

fn compare_first(a: Bytes, b: Bytes, n: Int) -> Int = {
  var i = 0
  while a[i] == b[i] and i < n {
    i = i + 1
  }
  i
}

fn of_lists(a: List[Int], b: List[Int], n: Int) -> Int = {
  var i = 0
  while i < n and a[i] == b[i] {
    i = i + 1
  }
  i
}

fn twice(a: Bytes, b: Bytes, n: Int) -> Int = {
  var i = 0
  while i < n and a[i + i] == b[i] {
    i = i + 1
  }
  i
}

fn least(x: Int, y: Int) -> Int = if x < y then x else y

fn bound_calls(a: Bytes, b: Bytes) -> Int = {
  var i = 0
  while i < least(bytes.len(a), bytes.len(b)) and a[i] == b[i] {
    i = i + 1
  }
  i
}

fn main() -> Unit = {
  let a = bytes.zeros(40)
  let b = bytes.zeros(40)
  println("${counts_too(a, b)} ${by_two(a, b, 30)} ${compare_first(a, b, 30)} ${of_lists([1, 2, 3, 4], [1, 2, 9, 4], 4)} ${twice(a, b, 20)} ${bound_calls(a, b)}")
}
"#,
        "39 30 30 2 20 40\n",
        &[("counts_too", 0), ("by_two", 0), ("compare_first", 0), ("of_lists", 0), ("twice", 0), ("bound_calls", 0)],
    );
}
