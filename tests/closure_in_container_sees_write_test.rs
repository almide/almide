//! #5308: a closure shares the local it captures, whatever route it takes to
//! where it is called and however the local is written. The verified native
//! render decided both by a list that had gaps: `list.push(hooks, f)` was
//! taken for a call that cannot keep `f`, so the local's buffer was lent to a
//! `mut` parameter and the closure kept a stale copy; and `x[0] = v` was not
//! taken for a write to a captured list. The standard codegen missed a write
//! through a tuple slot or a nested field (`add(x.1)`, `add(x.r.xs)`). Each
//! printed a wrong number with no error.
//!
//! One program per route, crossed with every write: after each write the
//! closure must answer what the local itself answers. Each program runs as the
//! standard codegen builds it, as `run` builds it on native, and on wasm.
//! spec/lang/closure_in_container_sees_write_test.almd has the plain shapes.
use std::path::Path;
use std::process::{Command, Output};

fn almide(dir: &Path, args: &[&str]) -> Output {
    let bin = std::env::var("ALMIDE_BIN").unwrap_or_else(|_| format!("{}/target/release/almide", env!("CARGO_MANIFEST_DIR")));
    Command::new(bin).args(args).current_dir(dir).output().unwrap()
}

fn text(out: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

/// The output of the standard codegen's Rust for `main.almd`.
fn standard(dir: &Path) -> Output {
    let emitted = almide(dir, &["emit", "main.almd"]);
    assert!(emitted.status.success(), "{}", text(&emitted));
    let (rs, exe) = (dir.join("main.rs"), dir.join("main"));
    std::fs::write(&rs, &emitted.stdout).unwrap();
    let built = Command::new("rustc").arg("--edition=2021").arg(&rs).arg("-o").arg(&exe).output().unwrap();
    assert!(built.status.success(), "{}", text(&built));
    Command::new(&exe).output().unwrap()
}

const HELPERS: &str = r#"type Box = { f: () -> Int, k: Int }

type Slot = | Empty | Full(() -> Int)

type Rec = { k: Int, xs: List[Int] }

type Wrap = { r: Rec }

var kept: List[() -> Int] = []

fn add_int(mut n: Int) -> Unit = {
  n = n + 1
}

fn add_list(mut l: List[Int]) -> Unit = list.push(l, 1)

fn add_text(mut s: String) -> Unit = {
  s = s + "c"
}

fn add_key(mut m: Map[String, Int]) -> Unit = {
  m["z"] = 1
}

fn add_byte(mut b: Bytes) -> Unit = bytes.push(b, 2)

fn sum(fs: List[() -> Int]) -> Int = {
  var t = 0
  let held = fs // iterating `fs` itself trips the ownership certifier (#5317)
  for f in held {
    t = t + f()
  }
  t
}

fn sum_kept() -> Int = sum(kept)

fn same(f: () -> Int) -> () -> Int = f

fn call(f: () -> Int) -> Int = f()

fn boxed(f: () -> Int) -> Box = Box { f: f, k: 1 }

fn filled(f: () -> Int) -> Slot = Full(f)

fn keep(f: () -> Int) -> Unit = list.push(kept, f)

fn keep_in(mut fs: List[() -> Int], f: () -> Int) -> Unit = list.push(fs, f)

fn hand(to: (() -> Int) -> Unit, f: () -> Int) -> Unit = to(f)

"#;

/// The local `x`, what the closure reads of it, and the writes.
const LOCALS: &[(&str, &str, &[&str])] = &[
    ("var x = 5", "x", &["add_int(x)", "x = x + 1", "for i in 0..<2 {\n x = x + 1\n }", "if x > 0 then {\n x = 9\n } else ()"]),
    (
        "var x: List[Int] = [7]",
        "(list.len(x) * 10 + x[0])",
        &["add_list(x)", "x = [1, 2, 3]", "list.push(x, 1)", "x[0] = x[0] + 3", "for i in 0..<2 {\n x[0] = x[0] + i\n }"],
    ),
    ("var x = \"ab\"", "string.len(x)", &["add_text(x)", "x = x + \"c\""]),
    ("var x = Rec { k: 1, xs: [] }", "(x.k * 10 + list.len(x.xs))", &["x.k = 4", "add_int(x.k)", "add_list(x.xs)", "list.push(x.xs, 2)"]),
    ("var x = (1, [1])", "(x.0 * 10 + list.len(x.1))", &["add_list(x.1)", "x = (x.0 + 1, x.1)"]),
    ("var x = Wrap { r: Rec { k: 1, xs: [] } }", "(x.r.k * 10 + list.len(x.r.xs))", &["add_list(x.r.xs)", "add_int(x.r.k)"]),
    ("var x: Map[String, Int] = [:]", "map.len(x)", &["x[\"q\"] = 1", "add_key(x)"]),
    ("var x: List[String] = [\"ab\"]", "string.len(x[0])", &["x[0] = x[0] + \"c\""]),
    ("var x = bytes.new()", "bytes.len(x)", &["bytes.push(x, 1)", "add_byte(x)"]),
];

/// A program in which the closure takes the route `set_up` (its body spelled
/// `READ`) and is called as `ask`: every local and write, each answer checked
/// against the local's own.
fn program(set_up: &str, ask: &str) -> String {
    let mut out = String::from(HELPERS);
    let mut main = String::new();
    for (i, (init, read, writes)) in LOCALS.iter().enumerate() {
        for (j, write) in writes.iter().enumerate() {
            let check = format!("  if {ask} != {read} then {{\n    bad = bad + 1\n  }} else ()\n");
            let part = format!(
                "effect fn part_{i}_{j}() -> Int = {{\n  var bad = 0\n  {init}\n  {set_up}\n{check}  {write}\n{check}  {write}\n{check}  bad\n}}\n\n"
            );
            out.push_str(&part.replace("READ", read));
            main.push_str(&format!("  println(\"{i}.{j} ${{part_{i}_{j}()!}}\")\n"));
        }
    }
    out + "effect fn main() -> Unit = {\n" + &main + "}\n"
}

fn sees_every_write(set_up: &str, ask: &str) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("main.almd"), program(set_up, ask)).unwrap();
    let expected: String =
        LOCALS.iter().enumerate().flat_map(|(i, (_, _, w))| (0..w.len()).map(move |j| format!("{i}.{j} 0\n"))).collect();
    let mut routes = vec![("standard codegen", standard(dir.path()))];
    routes.push(("rust", almide(dir.path(), &["run", "main.almd"])));
    // wasm cannot certify a closure that makes a closure, or one called out of
    // a record read from a list; what it answers is still held here.
    routes.push(("wasm", almide(dir.path(), &["run", "main.almd", "--target", "wasm", "--allow-incomplete-verification"])));
    for (route, out) in routes {
        assert!(out.status.success(), "{route}: {}", text(&out));
        assert_eq!(String::from_utf8_lossy(&out.stdout), expected, "{route}: wrong answers per local.write");
    }
}

macro_rules! routes {
    ($($name:ident: $set_up:expr, $ask:expr;)*) => {
        $(#[test]
        fn $name() {
            sees_every_write($set_up, $ask);
        })*
    };
}

routes! {
    a_plain_binding: "let f = () => READ", "f()";
    pushed_to_a_list: "var fs: List[() -> Int] = []\n  list.push(fs, () => READ)", "sum(fs)";
    bound_then_pushed: "var fs: List[() -> Int] = []\n  let f = () => READ\n  list.push(fs, f)", "sum(fs)";
    in_a_list_literal: "let fs = [() => READ]", "fs[0]()";
    concatenated: "let fs = [() => 0] + [() => READ]", "sum(fs)";
    stored_at_an_index: "var fs: List[() -> Int] = [() => 0]\n  fs[0] = () => READ", "sum(fs)";
    in_a_map_literal: "let m: Map[String, () -> Int] = [\"a\": () => READ]", "(match map.get(m, \"a\") { some(f) => f(), none => -1 })";
    stored_at_a_key: "var m: Map[String, () -> Int] = [:]\n  m[\"a\"] = () => READ", "(match map.get(m, \"a\") { some(f) => f(), none => -1 })";
    in_a_record: "let b = Box { f: () => READ, k: 1 }", "(b.f)()";
    assigned_to_a_field: "var b = Box { f: () => 0, k: 1 }\n  b.f = () => READ", "(b.f)()";
    in_a_pushed_record: "var bs: List[Box] = []\n  list.push(bs, Box { f: () => READ, k: 1 })", "(bs[0].f)()";
    in_a_tuple: "let t = (() => READ, 1)", "(t.0)()";
    in_an_option: "let o: (() -> Int)? = some(() => READ)", "(match o { some(f) => f(), none => -1 })";
    in_a_variant: "let v = Full(() => READ)", "(match v { Full(f) => f(), Empty => -1 })";
    pushed_to_a_module_variable: "kept = []\n  list.push(kept, () => READ)", "sum_kept()";
    assigned_to_a_module_variable: "kept = [() => READ]", "sum_kept()";
    returned_by_a_callee: "let f = same(() => READ)", "f()";
    returned_in_a_record: "let b = boxed(() => READ)", "(b.f)()";
    returned_in_a_variant: "let v = filled(() => READ)", "(match v { Full(f) => f(), Empty => -1 })";
    kept_by_a_callee_in_a_module_variable: "kept = []\n  keep(() => READ)", "sum_kept()";
    kept_by_a_callee_in_its_mut_parameter: "var fs: List[() -> Int] = []\n  keep_in(fs, () => READ)", "sum(fs)";
    kept_by_another_closure: "var fs: List[() -> Int] = []\n  hand((h) => { list.push(fs, h) }, () => READ)", "sum(fs)";
    a_callback: "", "call(() => READ)";
    a_closure_that_makes_it: "let g = () => () => READ\n  let f = g()", "f()";
    from_a_branch: "let f = if 1 > 0 then () => READ else () => 0", "f()";
    a_rebound_variable: "var f = () => 0\n  f = () => READ", "f()";
}

fn prints(main: &str, expected: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("main.almd"), main).unwrap();
    let native = Command::new(std::env::var("ALMIDE_BIN").unwrap_or_else(|_| format!("{}/target/release/almide", env!("CARGO_MANIFEST_DIR"))))
        .args(["run", "main.almd"])
        .env("ALMIDE_DBG_CELLS", "1")
        .current_dir(dir.path())
        .output()
        .unwrap();
    let wasm = almide(dir.path(), &["run", "main.almd", "--target", "wasm"]);
    for (route, out) in [("standard codegen", &standard(dir.path())), ("rust", &native), ("wasm", &wasm)] {
        assert!(out.status.success(), "{route}: {}", text(out));
        assert_eq!(String::from_utf8_lossy(&out.stdout), expected, "{route}");
    }
    String::from_utf8_lossy(&native.stderr).into_owned()
}

/// An element write the closure can miss is not only one spelled after it: the
/// next iteration's, and one another closure makes.
#[test]
fn an_element_write_in_a_loop_or_a_closure() {
    prints(
        r#"fn sum(fs: List[() -> Int]) -> Int = {
  var t = 0
  let held = fs // iterating `fs` itself trips the ownership certifier (#5317)
  for f in held {
    t = t + f()
  }
  t
}

effect fn main() -> Unit = {
  var x = [0]
  var fs: List[() -> Int] = []
  for i in 0..<3 {
    x[0] = x[0] + 1
    list.push(fs, () => x[0])
  }
  println("${sum(fs)}")
  var y = [0]
  let up = () => {
    y[0] = y[0] + 1
  }
  let at = () => y[0]
  up()
  up()
  println("${at()} ${y}")
  var gs: List[() -> Int] = []
  for i in 0..<3 {
    var z = [i]
    z[0] = z[0] + 10
    list.push(gs, () => z[0])
  }
  println("${sum(gs)}")
  var w = [1]
  var n = 0
  for i in 0..<3 {
    n = n + list.fold([1, 2], 0, (a, k) => a + k * w[0])
    w[0] = w[0] + 1
  }
  println("${n}")
}
"#,
        "9\n2 [2]\n33\n18\n",
    );
}

/// A list filled before the closure that reads it, or read by a callback, is
/// no shared cell on the verified render: the closure's copy is exact, and the
/// cell made the fill loop 3.7 times slower.
#[test]
fn a_fill_no_closure_can_miss_keeps_the_plain_list() {
    let trace = prints(
        r#"effect fn main() -> Unit = {
  var xs = list.repeat(0, 10)
  for i in 0..<10 {
    xs[i] = i * list.fold([1, 2], 0, (a, k) => a + xs[k] - xs[k] + 1)
  }
  let at = (k: Int) => xs[k]
  println("${at(3)} ${at(9)}")
}
"#,
        "6 18\n",
    );
    let cells: Vec<&str> = trace.lines().filter(|l| l.starts_with("[cells]")).collect();
    assert!(!cells.is_empty(), "no cell trace: {trace}");
    assert!(cells.iter().all(|l| l.ends_with("cells=[]")), "{cells:?}");
}
