//! A heap local shared with a closure, handed to a `mut` parameter of a fn that
//! runs the closure. The standard native codegen held the local's cell borrowed
//! for the whole call, so the closure's read ended the program with `RefCell
//! already mutably borrowed`. The callee now writes a copy that goes back into
//! the cell after the call, as for a module variable (#2960) and on wasm. Every
//! program assigns a list of module variables, which the verified render walls:
//! `almide run` ships the standard codegen for it.
use std::path::Path;
use std::process::{Command, Output};

fn almide(dir: &Path, args: &[&str]) -> Output {
    let bin = std::env::var("ALMIDE_BIN").unwrap_or_else(|_| format!("{}/target/release/almide", env!("CARGO_MANIFEST_DIR")));
    Command::new(bin).args(args).current_dir(dir).output().unwrap()
}

fn text(out: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

/// The output of the standard codegen's Rust for `source`, built with `flags`.
fn standard(dir: &Path, source: &str, flags: &[&str]) -> Output {
    let emitted = almide(dir, &["emit", source]);
    assert!(emitted.status.success(), "{}", text(&emitted));
    let out = tempfile::tempdir().unwrap();
    let (rs, exe) = (out.path().join("main.rs"), out.path().join("main"));
    std::fs::write(&rs, &emitted.stdout).unwrap();
    let built = Command::new("rustc").arg("--edition=2021").args(flags).arg(&rs).arg("-o").arg(&exe).output().unwrap();
    assert!(built.status.success(), "{}", text(&built));
    Command::new(&exe).output().unwrap()
}

/// `main` (with `m` beside it) prints `expected` as the standard codegen
/// builds it, as `run` builds it on native, and on wasm.
fn prints_everywhere(main: &str, m: &str, expected: &str) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("src")).unwrap();
    std::fs::write(dir.path().join("almide.toml"), "[package]\nname = \"pk\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = [\"IO.stdout\"]\n").unwrap();
    std::fs::write(dir.path().join("src/main.almd"), main).unwrap();
    std::fs::write(dir.path().join("src/m.almd"), m).unwrap();
    let out = standard(dir.path(), "src/main.almd", &[]);
    assert!(out.status.success(), "standard codegen: {}", text(&out));
    assert_eq!(String::from_utf8_lossy(&out.stdout), expected, "standard codegen");
    for target in ["rust", "wasm"] {
        let out = almide(dir.path(), &["run", "src/main.almd", "--target", target]);
        assert!(out.status.success(), "{target}: {}", text(&out));
        assert_eq!(String::from_utf8_lossy(&out.stdout), expected, "{target}");
    }
}

#[test]
fn a_closure_reads_the_list_the_callee_writes() {
    prints_everywhere(
        r#"var parts: List[Bytes] = []

var buf: Bytes = bytes.new()

fn ap(mut l: List[Int], f: () -> Int) -> Int = {
  list.push(l, 5)
  f() * 100 + list.len(l)
}

effect fn part0() -> Unit = {
  var x: List[Int] = []
  let f = () => list.len(x)
  println("${ap(x, f)} ${x} ${ap(x, f)} ${x}")
}

effect fn main() -> Unit = {
  parts = [buf, buf]
  part0()!
}
"#,
        "",
        r#"1 [5] 102 [5, 5]
"#,
    );
}

/// The write-back is the last word, as on wasm.
#[test]
fn a_closure_writes_it_too() {
    prints_everywhere(
        r#"var parts: List[Bytes] = []

var buf: Bytes = bytes.new()

fn ap(mut l: List[Int], f: () -> Int) -> Int = {
  list.push(l, 5)
  f() * 100 + list.len(l)
}

effect fn part0() -> Unit = {
  var x: List[Int] = []
  let f = () => {
    list.push(x, 9)
    list.len(x)
  }
  println("${ap(x, f)} ${x} ${ap(x, f)} ${x}")
}

effect fn part1() -> Unit = {
  var x: List[Int] = []
  let f = () => list.len(x)
  println("${ap(x, () => ap(x, f))} ${x}")
}

effect fn part2() -> Unit = {
  var x: List[Int] = []
  let f = () => list.len(x)
  var t = 0
  for i in 0..<4 {
    t = t + ap(x, f)
  }
  println("${t} ${x}")
}

effect fn main() -> Unit = {
  parts = [buf, buf]
  part0()!
  part1()!
  part2()!
}
"#,
        "",
        r#"101 [5] 202 [5, 5]
101 [5]
610 [5, 5, 5, 5]
"#,
    );
}

/// A field, a tuple slot, a method receiver and two places in one call.
#[test]
fn a_place_below_the_local() {
    prints_everywhere(
        r#"var parts: List[Bytes] = []

var buf: Bytes = bytes.new()

fn ap(mut l: List[Int], f: () -> Int) -> Int = {
  list.push(l, 5)
  f() * 100 + list.len(l)
}

type St = { xs: List[Int], t: (Int, List[Int]) }

fn St.add(mut self: St, f: () -> Int) -> Int = {
  list.push(self.xs, 5)
  f()
}

fn a2(mut a: List[Int], mut b: List[Int], f: () -> Int) -> Int = {
  list.push(a, 1)
  list.push(b, 2)
  f()
}

effect fn part0() -> Unit = {
  var r = St { xs: [], t: (1, [7]) }
  let f = () => list.len(r.xs) + list.len(r.t.1)
  println("${ap(r.xs, f)} ${r.xs} ${ap(r.t.1, f)} ${r.t}")
}

effect fn part1() -> Unit = {
  var r = St { xs: [], t: (1, [7]) }
  let f = () => {
    list.push(r.xs, 4)
    list.len(r.xs)
  }
  println("${ap(r.t.1, f)} ${r.xs} ${r.t} ${ap(r.xs, f)} ${r.xs}")
}

effect fn part2() -> Unit = {
  var r = St { xs: [], t: (1, [7]) }
  let f = () => list.len(r.xs)
  println("${r.add(f)} ${r.xs} ${r.add(f)} ${r.xs}")
}

effect fn part3() -> Unit = {
  var x: List[Int] = []
  var y: List[Int] = []
  let f = () => list.len(x) * 10 + list.len(y)
  println("${a2(x, y, f)} ${x} ${y} ${a2(y, x, f)} ${x} ${y}")
}

effect fn main() -> Unit = {
  parts = [buf, buf]
  part0()!
  part1()!
  part2()!
  part3()!
}
"#,
        "",
        r#"101 [5] 202 (1, [7, 5])
102 [4] (1, [7, 5]) 202 [4, 5]
0 [5] 1 [5, 5]
0 [1] [2] 11 [1, 2] [2, 1]
"#,
    );
}

#[test]
fn other_heap_values() {
    prints_everywhere(
        r#"var parts: List[Bytes] = []

var buf: Bytes = bytes.new()

fn aps(mut s: String, mut m: Map[String, Int], f: () -> Int) -> Int = {
  s = s + "a"
  m["k"] = f()
  f() * 100 + string.len(s)
}

fn ab(mut b: Bytes, f: () -> Int) -> Int = {
  bytes.push(b, 5)
  f() * 100 + bytes.len(b)
}

effect fn part0() -> Unit = {
  var s = "q"
  var m: Map[String, Int] = [:]
  let f = () => string.len(s) + map.len(m)
  println("${aps(s, m, f)} ${s} ${m} ${aps(s, m, f)} ${s} ${m}")
}

effect fn part1() -> Unit = {
  var b = bytes.new()
  let f = () => bytes.len(b)
  println("${ab(b, f)} ${bytes.len(b)} ${ab(b, f)} ${bytes.len(b)}")
}

effect fn main() -> Unit = {
  parts = [buf, buf]
  part0()!
  part1()!
}
"#,
        "",
        r#"102 qa ["k": 1] 303 qaa ["k": 3]
1 1 102 2
"#,
    );
}

/// In a record, a variant, a list, an Option, behind an alias, or as a generic argument.
#[test]
fn the_closure_arrives_inside_a_value() {
    prints_everywhere(
        r#"var parts: List[Bytes] = []

var buf: Bytes = bytes.new()

type Hold = { cb: () -> Int, k: Int }

type Deep = | None1 | Has(Hold)

type Cb = () -> Int

fn ar0(mut l: List[Int], h: Hold) -> Int = {
  list.push(l, h.k)
  let f = h.cb
  f()
}

fn ar1(mut l: List[Int], d: Deep) -> Int = {
  list.push(l, 1)
  match d {
    Has(h) => (h.cb)(),
    None1 => -1,
  }
}

fn ar2(mut l: List[Int], fs: List[() -> Int]) -> Int = {
  list.push(l, 1)
  var t = 0
  let held = fs // iterating `fs` itself trips the ownership certifier (#5317)
  for f in held {
    t = t + f()
  }
  t
}

fn ar3(mut l: List[Int], o: (() -> Int)?) -> Int = {
  list.push(l, 1)
  match o {
    some(f) => f(),
    none => 0,
  }
}

fn ar4(mut l: List[Int], f: Cb) -> Int = {
  list.push(l, 1)
  f()
}

type HA = { cb: Cb, ks: List[Cb] }

fn ar5(mut l: List[Int], h: HA) -> Int = {
  list.push(l, 1)
  (h.cb)() + list.len(h.ks)
}

fn ag[T](mut l: List[T], v: T, f: () -> Int) -> Int = {
  list.push(l, v)
  f()
}

fn ag2[T](mut l: List[Int], v: T, g: (T) -> Int) -> Int = {
  list.push(l, 1)
  g(v)
}

effect fn part0() -> Unit = {
  var x: List[Int] = []
  let h = Hold { cb: () => list.len(x), k: 3 }
  println("${ar0(x, h)} ${x}")
}

effect fn part1() -> Unit = {
  var x: List[Int] = []
  println("${ar1(x, Has(Hold { cb: () => list.len(x), k: 3 }))} ${x}")
}

effect fn part2() -> Unit = {
  var x: List[Int] = [1]
  println("${ar2(x, [
    () => list.len(x),
    () => 10
  ])} ${x}")
}

effect fn part3() -> Unit = {
  var x: List[Int] = [1]
  println("${ar3(x, some(() => list.len(x)))} ${x}")
}

effect fn part4() -> Unit = {
  var x: List[Int] = []
  println("${ar4(x, () => list.len(x))} ${x}")
}

effect fn part5() -> Unit = {
  var x: List[Int] = []
  println("${ar5(x, HA { cb: () => list.len(x), ks: [] })} ${x}")
}

effect fn part6() -> Unit = {
  var x: List[String] = []
  let f = () => list.len(x)
  println("${ag(x, "a", f)} ${x}")
  var y: List[Int] = []
  let h = () => list.len(y)
  println("${ag2(y, h, (q) => q())} ${y}")
}

effect fn main() -> Unit = {
  parts = [buf, buf]
  part0()!
  part1()!
  part2()!
  part3()!
  part4()!
  part5()!
  part6()!
}
"#,
        "",
        r#"0 [3]
0 [1]
11 [1, 1]
1 [1, 1]
0 [1]
0 [1]
0 ["a"]
0 [1]
"#,
    );
}

#[test]
fn the_closure_waits_in_the_written_list_itself() {
    prints_everywhere(
        r#"var parts: List[Bytes] = []

var buf: Bytes = bytes.new()

fn ar0(mut fs: List[() -> Int]) -> Int = {
  let f = fs[0]
  list.push(fs, () => 1)
  f()
}

effect fn part0() -> Unit = {
  var fs: List[() -> Int] = [
    () => 1
  ]
  fs[0] = () => list.len(fs)
  println("${ar0(fs)} ${list.len(fs)}")
}

effect fn main() -> Unit = {
  parts = [buf, buf]
  part0()!
}
"#,
        "",
        r#"1 2
"#,
    );
}

#[test]
fn the_closure_waits_in_a_module_variable() {
    prints_everywhere(
        r#"var parts: List[Bytes] = []

var buf: Bytes = bytes.new()

var hooks: List[() -> Int] = []

fn ar0(mut l: List[Int]) -> Int = {
  list.push(l, 1)
  var t = 0
  for h in hooks {
    t = t + h()
  }
  t
}

effect fn part0() -> Unit = {
  var x: List[Int] = []
  list.push(hooks, () => list.len(x))
  println("${ar0(x)} ${x}")
}

effect fn main() -> Unit = {
  parts = [buf, buf]
  part0()!
}
"#,
        "",
        r#"0 [1]
"#,
    );
}

#[test]
fn an_err_and_a_none_keep_the_write() {
    prints_everywhere(
        r#"var parts: List[Bytes] = []

var buf: Bytes = bytes.new()

fn apr(mut l: List[Int], f: () -> Int) -> Int! = {
  list.push(l, 5)
  guard f() > 0 else err("no")
  ok(f())
}

fn mid(b: Bool) -> Int! = {
  var x: List[Int] = if b then [1]
  else []
  let f = () => list.len(x)
  let a = apr(x, f)!
  ok(a * 10 + list.len(x))
}

fn ob(mut l: List[Int], f: () -> Int?) -> Int? = {
  list.push(l, 1)
  let v = f()!
  list.push(l, v)
  some(v)
}

effect fn ae(mut l: List[Int], f: effect () -> Int) -> Int = {
  list.push(l, 5)
  let a = f()!
  list.push(l, a)
  a
}

effect fn part0() -> Unit = {
  var x: List[Int] = []
  let f = () => list.len(x)
  println("${apr(x, f) ?? 7} ${x} ${apr(x, f) ?? 7} ${x}")
}

effect fn part1() -> Unit = {
  println("${mid(true) ?? 7} ${mid(false) ?? 7}")
}

effect fn part2() -> Unit = {
  var x: List[Int] = []
  let f = () => list.first(x)
  println("${ob(x, f) ?? 7} ${x} ${ob(x, f) ?? 7} ${x}")
}

effect fn part3() -> Unit = {
  var x: List[Int] = []
  println("${ae(x, () => list.len(x))!} ${x}")
  let bad: effect () -> Int = () => if list.len(x) > 0 then err("z") else ok(1)
  println("${ae(x, bad) ?? 7} ${x}")
}

effect fn main() -> Unit = {
  parts = [buf, buf]
  part0()!
  part1()!
  part2()!
  part3()!
}
"#,
        "",
        r#"7 [5] 1 [5, 5]
12 7
7 [1] 1 [1, 1, 1]
0 [5, 0]
7 [5, 0, 5]
"#,
    );
}

#[test]
fn a_caller_that_is_a_closure_or_a_generic_fn() {
    prints_everywhere(
        r#"var parts: List[Bytes] = []

var buf: Bytes = bytes.new()

fn ap(mut l: List[Int], f: () -> Int) -> Int = {
  list.push(l, 5)
  f() * 100 + list.len(l)
}

fn go[T](v: T, g: (T) -> Int) -> Int = {
  var y: List[Int] = []
  let h = () => list.len(y) + g(v)
  let a = ap(y, h)
  a + list.len(y)
}

effect fn part0() -> Unit = {
  var x: List[Int] = []
  let f = () => list.len(x)
  let g = () => ap(x, f)
  println("${g()} ${x} ${g()} ${x}")
}

effect fn part1() -> Unit = {
  println("${go("ab", (s) => string.len(s))}")
}

effect fn main() -> Unit = {
  parts = [buf, buf]
  part0()!
  part1()!
}
"#,
        "",
        r#"1 [5] 102 [5, 5]
202
"#,
    );
}

/// Its call still borrows the cell.
#[test]
fn a_callee_that_runs_no_closure() {
    prints_everywhere(
        r#"var parts: List[Bytes] = []

var buf: Bytes = bytes.new()

fn app(mut l: List[Int], n: Int) -> Unit = list.push(l, n)

effect fn part0() -> Unit = {
  var x: List[Int] = []
  let f = () => list.len(x)
  for i in 0..<3 {
    app(x, i + f())
  }
  println("${x} ${f()}")
}

effect fn main() -> Unit = {
  parts = [buf, buf]
  part0()!
}
"#,
        "",
        r#"[0, 2, 4] 3
"#,
    );
}

#[test]
fn a_callee_in_another_module() {
    prints_everywhere(
        r#"import self.m

var parts: List[Bytes] = []
var buf: Bytes = bytes.new()

effect fn main() -> Unit = {
  parts = [buf, buf]
  var x: List[Int] = []
  var s = m.St { xs: [], t: (1, [2]) }
  let f = () => list.len(x) + list.len(s.xs)
  println("${m.ap(x, f)} ${x} ${m.ap(s.xs, f)} ${s.xs} ${m.ap(x, f)}")
}
"#,
        r#"type St = { xs: List[Int], t: (Int, List[Int]) }

fn ap(mut l: List[Int], f: () -> Int) -> Int = {
  list.push(l, 5)
  f() * 100 + list.len(l)
}
"#,
        "1 [5] 101 [5] 202\n",
    );
}
