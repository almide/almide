//! #5013 — a `mut`-parameter fn called from inside a loop is written out in
//! that loop (src/mut_inline.rs).
//!
//! Every case is emitted twice — as shipped, and with the calls kept
//! (`emit_keeping_mut_calls`) — and both must print what the interpreter
//! prints and the text pinned here. `mut_loop_sites` names the caller of
//! each site the pass wrote out, so a case that prints the right text
//! because the pass quietly declined (or quietly ran) is told apart.

mod harness;
use harness::run_wasm;

/// Runs `src` in both forms against the interpreter and `expected`; answers
/// the caller of every site written out.
fn check(name: &str, src: &str, expected: &str) -> Vec<String> {
    let file = format!("{name}.almd");
    let ir = almide_spine::s5::lower_to_ir(&file, src).expect("lowers");
    let interp = almide_spine::s5::run_file(&file, src).expect("interp runs");
    assert_eq!(interp.exit, 0, "{name}: oracle run failed: {}", interp.stderr);
    let forms = [("as shipped", almide_wasm::emit_program(&ir)), ("calls kept", almide_wasm::emit_keeping_mut_calls(&ir))];
    for (form, bytes) in forms {
        let run = run_wasm(&bytes.expect("emits")).expect("runs");
        assert_eq!(run.exit, 0, "{name} ({form}): wasm exited {}: {}", run.exit, run.stderr);
        assert_eq!(run.stdout, interp.stdout, "{name} ({form}): wasm and the interpreter disagree");
        assert_eq!(run.stdout, expected, "{name} ({form}): both legs agree on the wrong text");
    }
    almide_wasm::mut_loop_sites(&ir)
}

/// The three site forms — a scalar answer, a heap answer, a Unit fn — under
/// a `for` and a `while`.
#[test]
fn a_site_under_a_loop_runs_in_the_loop() {
    let sites = check(
        "inline_forms",
        r#"fn put(mut out: Bytes, at: Int, v: Int) -> Int = {
  bytes.put_u16_le(out, at, v)
  at + 2
}

fn tag(mut out: Bytes, i: Int) -> String = {
  bytes.put_u8(out, i, 65 + i)
  "t${i}"
}

fn mark(mut out: Bytes, at: Int) -> Unit = {
  bytes.put_u8(out, at, 255)
}

fn main() -> Unit = {
  var out = bytes.zeros(12)
  var at = 0
  for i in 0..<4 {
    at = put(out, at, 257 * (i + 1))
  }
  var k = 8
  while k < 12 {
    mark(out, k)
    k = k + 2
  }
  var names: List[String] = []
  var tags = bytes.zeros(3)
  for i in 0..<3 {
    let n = tag(tags, i)
    list.push(names, n)
  }
  println("${at} ${bytes.to_list(out)} ${list.join(names, "+")} ${bytes.to_list(tags)}")
}
"#,
        "8 [1, 1, 2, 2, 3, 3, 4, 4, 255, 0, 255, 0] t0+t1+t2 [65, 66, 67]\n",
    );
    assert_eq!(sites, ["main", "main", "main"]);
}

/// One fn written out at two sites of one loop and in a second caller: its
/// `let`, its loop variable and its `match` binder are fresh at each.
#[test]
fn two_sites_and_two_callers_share_no_local() {
    let sites = check(
        "inline_fresh_locals",
        r#"fn run(mut out: Bytes, at: Int, n: Int, v: Int) -> Int = {
  var p = at
  for j in 0..<n {
    let w = match j % 2 {
      0 => v,
      r => v + r,
    }
    bytes.put_u8(out, p, w)
    p = p + 1
  }
  p
}

fn twice(k: Int) -> List[Int] = {
  var out = bytes.zeros(12)
  var at = 0
  for i in 0..<k {
    at = run(out, at, 2, 10 * (i + 1))
    at = run(out, at, 1, 7)
  }
  bytes.to_list(out)
}

fn main() -> Unit = {
  var out = bytes.zeros(4)
  var at = 0
  var i = 0
  while i < 2 {
    at = run(out, at, 2, 100 + i)
    i = i + 1
  }
  println("${twice(3)} ${at} ${bytes.to_list(out)}")
}
"#,
        "[10, 11, 7, 20, 21, 7, 30, 31, 7, 0, 0, 0] 4 [100, 101, 101, 102]\n",
    );
    assert_eq!(sites, ["twice", "twice", "main"]);
}

/// The buffer passed BESIDE itself by value: the fn's `src` is the bytes the
/// buffer held at the call, so a read after the first store sees the old
/// byte. Written out, `src` would be a `let` of the buffer; no heap value is
/// bound by this pass, so the site keeps its call. (Writing through would
/// print `[9, 9, 9, 10]`.)
#[test]
fn a_by_value_alias_of_the_buffer_keeps_the_bytes_of_the_call() {
    let sites = check(
        "inline_alias_arg",
        r#"fn stamp(mut out: Bytes, src: Bytes, i: Int) -> Unit = {
  bytes.put_u8(out, i, 9)
  bytes.put_u8(out, i + 1, src[i] + 1)
}

fn main() -> Unit = {
  var a = bytes.from_list([1, 2, 3, 4])
  let before = a
  for i in 0..<3 {
    stamp(a, a, i)
  }
  println("${bytes.to_list(a)} ${bytes.to_list(before)}")
}
"#,
        "[9, 9, 9, 4] [1, 2, 3, 4]\n",
    );
    assert_eq!(sites, [] as [&str; 0]);
}

/// A later argument assigns the local an earlier argument names: the fn gets
/// the value from BEFORE the assignment. The scalar is bound where its
/// argument stood, in order (the first site is written out); the heap one
/// cannot be substituted past the assignment, so its site keeps the call.
/// (A list, not a `Bytes`: the interpreter this is pinned against loses such
/// an assignment to a `Bytes` variable, #5020.)
#[test]
fn a_later_argument_that_assigns_an_earlier_one() {
    let sites = check(
        "inline_arg_order",
        r#"fn at3(mut out: Bytes, y: Int, i: Int) -> Unit = {
  bytes.put_u8(out, i, y)
}

fn first_of(mut out: Bytes, src: List[Int], i: Int) -> Unit = {
  bytes.put_u8(out, i, src[0])
}

fn main() -> Unit = {
  var out = bytes.zeros(3)
  var y = 5
  for i in 0..<3 {
    at3(out, y, {
      y = y + 10
      i
    })
  }
  var got = bytes.zeros(3)
  var src = [1]
  for i in 0..<3 {
    first_of(got, src, {
      src = [i + 50]
      i
    })
  }
  println("${y} ${bytes.to_list(out)} ${bytes.to_list(got)} ${src}")
}
"#,
        "35 [5, 15, 25] [1, 50, 51] [52]\n",
    );
    assert_eq!(sites, ["main"]);
}

/// A fn written out into a fn that is itself written out: `row`'s copy in
/// `main` has its `byte` site written out too (the second `main`). Its
/// `break` must leave the fn's own loop and not the caller's.
#[test]
fn a_written_out_fn_inside_a_written_out_fn() {
    let sites = check(
        "inline_nested",
        r#"fn byte(mut out: Bytes, i: Int, v: Int) -> Unit = {
  bytes.put_u8(out, i, v)
}

fn row(mut out: Bytes, r: Int) -> Int = {
  var c = 0
  while c < 3 {
    if c == r then break else ()
    byte(out, r * 3 + c, 10 * r + c)
    c = c + 1
  }
  c
}

fn main() -> Unit = {
  var out = bytes.zeros(9)
  var total = 0
  for r in 0..<3 {
    let c = row(out, r)
    total = total + c
  }
  println("${total} ${bytes.to_list(out)}")
}
"#,
        "3 [0, 0, 0, 10, 0, 0, 20, 21, 0]\n",
    );
    assert_eq!(sites, ["row", "main", "main"]);
}

/// Two fns that call each other from their loops: each is written out into
/// the other once, and the copy keeps its call back (no endless unfolding).
#[test]
fn mutual_recursion_is_written_out_one_level() {
    let sites = check(
        "inline_mutual",
        r#"fn ping(mut out: Bytes, n: Int) -> Unit = {
  for k in 0..<n {
    bytes.push(out, 1)
    pong(out, n - 1)
  }
}

fn pong(mut out: Bytes, n: Int) -> Unit = {
  for k in 0..<n {
    bytes.push(out, 2)
    ping(out, n - 1)
  }
}

fn main() -> Unit = {
  var out = bytes.new()
  ping(out, 2)
  println("${bytes.to_list(out)}")
}
"#,
        "[1, 2, 1, 2]\n",
    );
    assert_eq!(sites, ["ping", "pong"]);
}

/// What keeps its call: a fn that can leave its frame early (`guard`), one
/// that calls itself, a buffer that is a module-level `var`, and a site no
/// loop surrounds.
#[test]
fn what_is_not_admitted_keeps_its_call() {
    let sites = check(
        "inline_declined",
        r#"var store = bytes.zeros(3)

fn guarded(mut out: Bytes, i: Int) -> Int = {
  guard i < bytes.len(out) else 0 - 1
  bytes.put_u8(out, i, 7)
  i + 1
}

fn down(mut out: Bytes, i: Int) -> Unit = {
  if i >= 0 then {
    bytes.put_u8(out, i, i + 1)
    down(out, i - 1)
  } else ()
}

fn mark(mut out: Bytes, i: Int) -> Unit = {
  bytes.put_u8(out, i, 255)
}

fn main() -> Unit = {
  var out = bytes.zeros(4)
  var last = 0
  for i in 0..<6 {
    last = guarded(out, i)
  }
  var d = bytes.zeros(3)
  for r in 0..<2 {
    down(d, 2)
  }
  for i in 0..<3 {
    mark(store, i)
  }
  var once = bytes.zeros(2)
  mark(once, 1)
  println("${last} ${bytes.to_list(out)} ${bytes.to_list(d)} ${bytes.to_list(store)} ${bytes.to_list(once)}")
}
"#,
        "-1 [7, 7, 7, 7] [1, 2, 3] [255, 255, 255] [0, 255]\n",
    );
    assert_eq!(sites, [] as [&str; 0]);
}

/// A site inside an OPERAND or an ARGUMENT keeps its call, and so does one
/// in the value an assignment gives the buffer itself. `ys = keep(grow(ys))`
/// is the shape that leaked a block per iteration when its site was written
/// out (the assignment's accounting of `ys` counts on the call), so the run
/// is also held to free every block it allocates.
#[test]
fn a_site_inside_an_operand_or_an_argument_keeps_its_call() {
    let src = r#"fn keep(xs: List[Int]) -> List[Int] = xs

fn grow(mut ys: List[Int]) -> List[Int] = {
  list.push(ys, list.len(ys))
  ys
}

fn put(mut out: Bytes, at: Int, v: Int) -> Int = {
  bytes.put_u8(out, at, v)
  at + 1
}

fn main() -> Unit = {
  var ys = [1, 2, 3]
  var zs = [9]
  var out = bytes.zeros(4)
  var total = 0
  for i in 0..<4 {
    ys = keep(grow(ys))
    zs = grow(zs)
    total = total + put(out, i, 10 + i)
  }
  println("${ys} ${zs} ${total} ${bytes.to_list(out)}")
}
"#;
    let sites = check("inline_not_at_a_statement", src, "[1, 2, 3, 3, 4, 5, 6] [9, 1, 2, 3, 4] 10 [10, 11, 12, 13]\n");
    assert_eq!(sites, [] as [&str; 0]);
    let ir = almide_spine::s5::lower_to_ir("inline_not_at_a_statement.almd", src).expect("lowers");
    let bytes = {
        let _counts = almide_wasm::alloc_count::CountGuard::set();
        almide_wasm::emit_program(&ir).expect("emits")
    };
    let counts = run_wasm(&bytes).expect("runs").alloc_count.expect("the harness counts allocations");
    assert_eq!(counts.allocs, counts.frees, "a block is left live at exit");
}

/// A list buffer and a record answer: the pass is not about bytes.
#[test]
fn a_list_buffer_and_a_record_answer() {
    let sites = check(
        "inline_list",
        r#"type Span = { from: Int, len: Int }

fn add_run(mut xs: List[Int], v: Int, n: Int) -> Span = {
  let from = list.len(xs)
  for k in 0..<n {
    list.push(xs, v + k)
  }
  { from: from, len: n }
}

fn main() -> Unit = {
  var xs: List[Int] = []
  var spans: List[Span] = []
  for i in 0..<3 {
    let s = add_run(xs, 10 * i, i + 1)
    list.push(spans, s)
  }
  let shown = spans |> list.map((s) => "${s.from}:${s.len}") |> list.join(" ")
  println("${xs} ${shown}")
}
"#,
        "[0, 10, 11, 20, 21, 22] 0:1 1:2 3:3\n",
    );
    assert_eq!(sites, ["main"]);
}
