//! #5309: a fn that writes its `mut` parameter and also runs a closure some
//! module `var` keeps, where that closure reads the very variable passed in.
//! During the call the closure answers the value from before it (C-132: a
//! `mut` argument is copied in and written back). wasm moved the variable's
//! buffer out of its shared cell for the call after looking only at the
//! arguments for a closure, so the kept one read an empty value.
//!
//! One program per way the callee reaches the closure, crossed with what is
//! passed. Each runs as the standard codegen builds it, as `run` builds it on
//! native, and on wasm with its certificate complete.
//! spec/lang/callee_runs_kept_closure_test.almd has the plain shapes.
use std::path::Path;
use std::process::{Command, Output};

fn almide(dir: &Path, args: &[&str]) -> Output {
    let bin = std::env::var("ALMIDE_BIN").unwrap_or_else(|_| format!("{}/target/release/almide", env!("CARGO_MANIFEST_DIR")));
    Command::new(bin).args(args).current_dir(dir).output().unwrap()
}

fn text(out: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

/// The output of the standard codegen's Rust for `src/main.almd`.
fn standard(dir: &Path) -> Output {
    let emitted = almide(dir, &["emit", "src/main.almd"]);
    assert!(emitted.status.success(), "{}", text(&emitted));
    let (rs, exe) = (dir.join("main.rs"), dir.join("main"));
    std::fs::write(&rs, &emitted.stdout).unwrap();
    let built = Command::new("rustc").arg("--edition=2021").arg(&rs).arg("-o").arg(&exe).output().unwrap();
    assert!(built.status.success(), "{}", text(&built));
    Command::new(&exe).output().unwrap()
}

/// The module that keeps closures, and the ways to run them.
const KEEPER: &str = r#"type Box = { f: () -> Int, k: Int }

type Slot = | Empty | Full(() -> Int)

var hooks: List[() -> Int] = []

var boxed = Box { f: () => 0, k: 1 }

var slot = Empty

var named: Map[String, () -> Int] = [:]

var maybe: (() -> Int)? = none

var boxes: List[Box] = []

fn keep(f: () -> Int) -> Unit = {
  hooks = [f]
  boxed = Box { f: f, k: 1 }
  slot = Full(f)
  named = ["a": f]
  maybe = some(f)
  boxes = [Box { f: f, k: 2 }]
}

fn run_hooks() -> Int = {
  var t = 0
  for h in hooks {
    t = t + h()
  }
  t
}

fn run_deep() -> Int = run_hooks() + 0

fn add(mut l: List[Int]) -> Int = {
  list.push(l, 1)
  run_hooks()
}
"#;

/// The local `x`, its type, what the closure reads of it, the place passed and
/// the place's type, and the callee's write to it.
const LOCALS: &[(&str, &str, &str, &str, &str)] = &[
    ("var x = 5", "x", "x", "Int", "p = p + 1"),
    ("var x: List[Int] = [7]", "(list.len(x) * 10 + x[0])", "x", "List[Int]", "list.push(p, 1)"),
    ("var x: List[Int] = [7]", "(list.len(x) * 10 + x[0])", "x", "List[Int]", "p[0] = p[0] + 1"),
    ("var x = \"ab\"", "string.len(x)", "x", "String", "p = p + \"c\""),
    ("var x: Map[String, Int] = [:]", "map.len(x)", "x", "Map[String, Int]", "p[\"k\" + int.to_string(map.len(p))] = 1"),
    ("var x = bytes.new()", "bytes.len(x)", "x", "Bytes", "bytes.push(p, 1)"),
    ("var x = Rec { k: 1, xs: [] }", "(x.k * 10 + list.len(x.xs))", "x.xs", "List[Int]", "list.push(p, 1)"),
    ("var x = Rec { k: 1, xs: [] }", "(x.k * 10 + list.len(x.xs))", "x", "Rec", "p.k = p.k + 1"),
    ("var x = (1, [1])", "(x.0 * 10 + list.len(x.1))", "x.1", "List[Int]", "list.push(p, 1)"),
];

/// How the callee comes by the closure.
struct Callee {
    /// `fn` or `effect fn`.
    kind: &'static str,
    /// A further parameter, and the argument for it (`READ` is the read).
    param: &'static str,
    arg: &'static str,
    /// The body's last expression, which runs the closure.
    run: &'static str,
}

/// Every local, passed three times in a loop and once after it.
fn program(callee: &Callee) -> String {
    let Callee { kind, param, arg, run } = callee;
    let bang = if *kind == "effect fn" { "!" } else { "" };
    let mut out = String::from("import self.keeper\n\ntype Rec = { k: Int, xs: List[Int] }\n\n");
    let mut main = String::new();
    for (i, (init, read, place, ty, write)) in LOCALS.iter().enumerate() {
        out.push_str(&format!(
            r#"{kind} call_{i}(mut p: {ty}{param}) -> Int = {{
  {write}
  {run}
}}

effect fn part_{i}() -> Int = {{
  {init}
  keeper.keep(() => {read})
  var bad = 0
  for _ in 0..<3 {{
    let before = {read}
    let seen = call_{i}({place}{arg}){bang}
    if seen != before then {{
      bad = bad + 1
    }} else ()
    if {read} == before then {{
      bad = bad + 100
    }} else ()
  }}
  let before = {read}
  if call_{i}({place}{arg}){bang} != before then {{
    bad = bad + 10
  }} else ()
  bad
}}

"#,
            arg = arg.replace("READ", read),
        ));
        main.push_str(&format!("  println(\"{i} ${{part_{i}()!}}\")\n"));
    }
    out + "effect fn main() -> Unit = {\n" + &main + "}\n"
}

fn runs_everywhere(main: &str, expected: &str) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("src")).unwrap();
    std::fs::write(dir.path().join("almide.toml"), "[package]\nname = \"pk\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = [\"IO.stdout\"]\n").unwrap();
    std::fs::write(dir.path().join("src/main.almd"), main).unwrap();
    std::fs::write(dir.path().join("src/keeper.almd"), KEEPER).unwrap();
    let mut routes = vec![("standard codegen", standard(dir.path()))];
    for target in ["rust", "wasm"] {
        routes.push((target, almide(dir.path(), &["run", "src/main.almd", "--target", target])));
    }
    for (route, out) in routes {
        assert!(out.status.success(), "{route}: {}", text(&out));
        assert_eq!(String::from_utf8_lossy(&out.stdout), expected, "{route}");
    }
}

fn sees_the_value_before_the_call(callee: Callee) {
    let expected: String = (0..LOCALS.len()).map(|i| format!("{i} 0\n")).collect();
    runs_everywhere(&program(&callee), &expected);
}

macro_rules! reaches {
    ($($name:ident: $kind:expr, $param:expr, $arg:expr, $run:expr;)*) => {
        $(#[test]
        fn $name() {
            sees_the_value_before_the_call(Callee { kind: $kind, param: $param, arg: $arg, run: $run });
        })*
    };
}

reaches! {
    the_callee_loops_over_the_variable: "fn", "", "", "var t = 0\n  for h in keeper.hooks {\n    t = t + h()\n  }\n  t";
    the_callee_indexes_it: "fn", "", "", "keeper.hooks[0]()";
    a_callee_of_the_callee_runs_it: "fn", "", "", "keeper.run_hooks()";
    two_calls_down: "fn", "", "", "keeper.run_deep()";
    in_a_record: "fn", "", "", "(keeper.boxed.f)()";
    in_a_variant: "fn", "", "", "match keeper.slot { Full(f) => f(), Empty => -1 }";
    in_a_map: "fn", "", "", "match map.get(keeper.named, \"a\") { some(f) => f(), none => -1 }";
    in_an_option: "fn", "", "", "match keeper.maybe { some(f) => f(), none => -1 }";
    in_a_list_of_records: "fn", "", "", "var t = 0\n  for b in keeper.boxes {\n    t = t + (b.f)()\n  }\n  t";
    through_a_stdlib_callback: "fn", "", "", "list.fold(keeper.hooks, 0, (t, h) => t + h())";
    through_a_closure_of_the_callee: "fn", "", "", "let g = () => keeper.run_hooks()\n  g()";
    an_effect_callee: "effect fn", "", "", "keeper.run_hooks()";
    an_argument: "fn", ", f: () -> Int", ", () => READ", "f()";
    an_argument_of_an_effect_callee: "effect fn", ", f: () -> Int", ", () => READ", "f()";
    an_argument_handed_on: "fn", ", f: () -> Int", ", () => READ", "list.fold([f], 0, (t, h) => t + h())";
    an_argument_in_a_record: "fn", ", b: keeper.Box", ", keeper.Box { f: () => READ, k: 1 }", "(b.f)()";
    an_argument_in_a_list: "fn", ", fs: List[() -> Int]", ", [() => READ]", "fs[0]()";
}

/// The callee in the keeper's module, a method, two `mut` parameters, a
/// rebound variable, and a caller that is itself a closure.
#[test]
fn other_callees_and_callers() {
    runs_everywhere(
        r#"import self.keeper

type Rec = { k: Int, xs: List[Int] }

fn Rec.grow(mut self: Rec) -> Int = {
  list.push(self.xs, 1)
  self.k = self.k + 1
  keeper.run_hooks()
}

fn both(mut a: List[Int], mut b: List[Int]) -> Int = {
  list.push(a, 1)
  list.push(b, 2)
  keeper.run_hooks()
}

fn grown(l: List[Int]) -> List[Int] = l + [keeper.run_hooks()]

fn note(mut l: List[Int], s: String, g: () -> Int) -> Int = {
  let k = g()
  list.push(l, string.len(s))
  k
}

effect fn main() -> Unit = {
  var x: List[Int] = [7]
  keeper.keep(() => list.len(x))
  for _ in 0..<3 {
    let s = keeper.add(x)
    println("${s} ${list.len(x)}")
  }
  var r = Rec { k: 1, xs: [] }
  keeper.keep(() => r.k * 10 + list.len(r.xs))
  for _ in 0..<3 {
    let s = r.grow()
    println("${s} ${r.k} ${r.xs}")
  }
  var a = [1]
  var b = [2]
  keeper.keep(() => list.len(a) * 10 + list.len(b))
  for _ in 0..<3 {
    let s = both(a, b)
    println("${s} ${a} ${b}")
  }
  var y = [0]
  keeper.keep(() => list.len(y))
  for _ in 0..<3 {
    y = grown(y)
  }
  println("${y}")
  var z = [0]
  keeper.keep(() => list.len(z))
  let step = () => keeper.add(z)
  for _ in 0..<3 {
    println("${step()}")
  }
  var l: List[Int] = []
  var s = "a"
  let g = () => {
    s = s + "b"
    string.len(s)
  }
  for _ in 0..<3 {
    let k = note(l, s, g)
    println("${k} ${l}")
  }
}
"#,
        "1 2\n2 3\n3 4\n10 2 [1]\n21 3 [1, 1]\n32 4 [1, 1, 1]\n11 [1, 1] [2, 2]\n22 [1, 1, 1] [2, 2, 2]\n33 [1, 1, 1, 1] [2, 2, 2, 2]\n[0, 1, 2, 3]\n1\n2\n3\n2 [1]\n3 [1, 2]\n4 [1, 2, 3]\n",
    );
}
