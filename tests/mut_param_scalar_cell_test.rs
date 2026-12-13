//! #5300: a scalar module `var` (or a scalar local a closure shares) handed to
//! a `mut` parameter. Each lives in a `Cell`; the standard native codegen
//! passed `&mut cell.get()`, a copy, and the callee's write was lost with no
//! error. That codegen is what `almide run` ships when the verified render
//! walls the program, so its Rust (`almide emit`) is built here directly too.
//! A write made before an err that then propagates is held here as well: wasm
//! and the verified render dropped it for a module variable.
//! spec/lang/mut_param_scalar_module_var_test.almd has the single-file shapes.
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

/// The issue's program: the list of module variables makes the verified render
/// wall it, so `run` takes the standard codegen.
#[test]
fn a_walled_program_keeps_the_write() {
    prints_everywhere(
        "var out = 1\n\nfn bump(mut n: Int) -> Unit = {\n  n = n + 1\n}\n\nvar parts: List[Bytes] = []\n\nvar buf: Bytes = bytes.new()\n\neffect fn main() -> Unit = {\n  parts = [buf, buf]\n  bump(out)\n  println(\"${out} ${list.len(parts)}\")\n}\n",
        "",
        "2 2\n",
    );
}

const M: &str = r#"var own = 1

fn bump(mut n: Int) -> Unit = {
  n = n + 1
}

fn next(mut n: Int) -> Int = {
  bump(n)
  n * 10
}

fn grow(mut b: Bytes, mut s: String, mut xs: List[Int], mut x: Float, mut on: Bool) -> Unit = {
  bytes.push(b, 7)
  s = s + "!"
  list.push(xs, 3)
  x = x + 0.5
  on = not on
}

fn fill(mut n: Int?) -> Unit = {
  n = some(4)
}

fn fails(mut n: Int, bad: Bool) -> Int! = {
  n = n + 1
  guard not bad else err("bad")
  ok(n)
}

fn own_up() -> Int = {
  bump(own)
  next(own)
}

fn own_fails() -> Int! = fails(own, true)! + 1
"#;

/// A variable of one module and a callee of another, each way round: scalars
/// and heap values, a callee's answer, a field, and a shared local.
#[test]
fn a_callee_in_another_module_writes_it() {
    prints_everywhere(
        r#"import self.m

type Rec = { n: Int, t: (Int, Int) }

var n = 1

var x = 1.0

var on = false

var b: Bytes = bytes.new()

var s = "a"

var xs: List[Int] = []

var r = Rec { n: 1, t: (1, 2) }

var maybe: Int? = none

effect fn main() -> Unit = {
  m.bump(n)
  println("${m.next(n)} ${n}")
  m.grow(b, s, xs, x, on)
  println("${bytes.len(b)} ${s} ${xs} ${x} ${on}")
  m.bump(r.n)
  m.bump(r.t.1)
  println("${r.n} ${r.t}")
  println("${m.own_up()} ${m.own}")
  m.fill(maybe)
  println("${maybe ?? 0}")
  var k = 1
  let f = () => {
    m.bump(k)
  }
  f()
  m.bump(k)
  println("${k}")
}
"#,
        M,
        "30 3\n1 a! [3] 1.5 true\n2 (1, 3)\n30 3\n4\n3\n",
    );
}

/// C-132, "a write made before the err stays visible", where the err leaves
/// the caller by `!`: a module variable outlives the caller, and so does a
/// captured local of the closure the err leaves. A nested place of the
/// caller's own `mut` parameter lost the write for another reason (the err
/// arm stored into the ok arm's temporary).
#[test]
fn a_write_before_a_propagated_err_stays() {
    prints_everywhere(
        r#"import self.m

type Rec = { n: Int, xs: List[Int] }

type Wrap = { r: Rec, k: Int }

var n = 1

var xs: List[Int] = [5]

var w = Wrap { r: Rec { n: 1, xs: [] }, k: 0 }

fn push(mut l: List[Int], bad: Bool) -> Int! = {
  list.push(l, 9)
  guard not bad else err("bad")
  ok(list.len(l))
}

fn scalar() -> Int! = m.fails(n, true)! + 5

fn tail() -> Int! = m.fails(n, true)!

fn lists() -> Int! = {
  let a = push(xs, false)!
  let b = push(xs, true)!
  ok(a + b)
}

fn nested() -> Int! = {
  let a = m.fails(w.r.n, true)!
  ok(a)
}

fn own(mut v: Wrap) -> Int! = {
  let a = push(v.r.xs, true)!
  ok(a)
}

effect fn main() -> Unit = {
  println("${scalar() ?? 7} ${n} ${tail() ?? 7} ${n}")
  println("${lists() ?? 7} ${xs}")
  println("${nested() ?? 7} ${w.r.n} ${own(w) ?? 7} ${w.r.xs}")
  println("${m.own_fails() ?? 7} ${m.own}")
  var k = 1
  let f: effect () -> Int = () => m.fails(k, true)! + 1
  println("${f() ?? 7} ${k}")
}
"#,
        M,
        "7 2 7 3\n7 [5, 9, 9]\n7 2 7 [9]\n7 2\n7 2\n",
    );
}

#[test]
fn the_single_file_shapes_hold_on_the_standard_codegen() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let out = standard(root, "spec/lang/mut_param_scalar_module_var_test.almd", &["--test"]);
    assert!(out.status.success() && text(&out).contains("12 passed; 0 failed"), "{}", text(&out));
}
