use std::process::Command;

const HELPERS: &str = r#"type Pair = { n: Int, s: String }
type Tree = | Leaf(Int) | Node(List[Tree])

fn dig(n: Int) -> Int = {
  var i = 0
  while i >= 0 { i = (i + n) % 1000003 }
  i
}
fn words(n: Int) -> String = "w${dig(n)}"
fn all(n: Int) -> List[Int] = [dig(n)]
fn pair(n: Int) -> Pair = Pair { n: dig(n), s: "x" }
fn tree(n: Int) -> Tree = Node([Leaf(dig(n))])
fn result(n: Int) -> Result[Int, String] = ok(dig(n))
fn option(n: Int) -> Int? = some(dig(n))

fn pick(xs: List[Int]) -> Int = {
  let at = dig(1)
  println("picked ${at}")
  xs[at]
}
fn from_words(n: Int) -> Int = {
  let w = words(n)
  println("words ${w}")
  string.len(w)
}
fn from_list(n: Int) -> Int = {
  let xs = all(n)
  println("list")
  xs[3]
}
fn from_pair(n: Int) -> Int = {
  let p = pair(n)
  println("pair")
  p.n
}
fn from_tree(n: Int) -> Int = {
  let t = tree(n)
  println("tree")
  match t { Leaf(k) => k, Node(ts) => list.len(ts) }
}
fn from_result(n: Int) -> Int = match result(n) {
  ok(k) => k + pick([]),
  err(_) => pick([]),
}
fn from_option(n: Int) -> Int = {
  let k = option(n) ?? pick([])
  println("option")
  k
}
fn join(a: String, n: Int, b: List[String]) -> Int = {
  println("joined")
  string.len(a) + n + list.len(b)
}
fn mid_call(s: String) -> Int = join(s + "tmp", dig(1), [s, s + "b"])
fn mid_text(s: String) -> Int = {
  let t = s + "x" + words(1) + "y"
  println("text ${t}")
  string.len(t)
}
fn down(n: Int) -> Int = {
  let v = if n == 0 then dig(1) else down(n - 1)
  println("back ${n}")
  v + 1
}
"#;

const CALLBACKS: &str = r#"fn mapped(xs: List[Int]) -> Int = {
  let ys = list.map(xs, (x) => {
    let v = if x == 1 then dig(x) else x
    println("in ${v}")
    v
  })
  println("mapped")
  ys[9]
}
fn apply(f: (Int) -> Int, n: Int) -> Int = {
  let v = f(n)
  println("applied ${v}")
  v
}
fn through(n: Int) -> Int = apply((x) => dig(x) + n, n)
"#;

const CALLBACK_BODIES: [&str; 2] = ["mapped([1, 2, 3])", "through(1)"];

const BODIES: [&str; 12] = [
    "pick([])",
    "from_words(1)",
    "from_list(1)",
    "from_pair(1)",
    "from_tree(1)",
    "from_result(1)",
    "from_option(1)",
    "mid_call(\"q\")",
    "mid_text(\"q\")",
    "down(3)",
    "{\n    var i = 0\n    while i >= 0 { i = (i + 1) % 7 }\n    println(\"past\")\n    i\n  }",
    "{\n    let xs: List[Int] = []\n    let at = dig(1)\n    println(\"picked ${at}\")\n    xs[at]\n  }",
];

fn program(helpers: &str, bodies: &[&str], region: &str) -> String {
    let cuts: String = bodies.iter().map(|b| {
        let body = if b.starts_with('{') { b.to_string() } else { format!("{{ {b} }}") };
        format!("  println(\"${{{region} {} ?? -2}}\")\n", body.replace('\n', "\n  "))
    }).collect();
    format!("{helpers}\neffect fn main() -> Unit = {{\n{cuts}  println(\"${{fan.bounded(compute.ms(20)) {{ 40 + 2 }} ?? -3}}\")\n  println(\"${{fan.timeout(duration.s(60)) {{ 40 + 2 }} ?? -3}}\")\n}}\n")
}

fn expected(cuts: usize) -> String {
    "-2\n".repeat(cuts) + "42\n42\n"
}

fn run(source: &str, args: &[&str], env: &[(&str, &str)]) -> String {
    let dir = tempfile::tempdir().expect("scratch");
    std::fs::write(dir.path().join("main.almd"), source).expect("source");
    let out = Command::new(env!("CARGO_BIN_EXE_almide")).arg("run").args(args).arg("main.almd").current_dir(dir.path())
        .envs(env.iter().copied()).output().expect("almide");
    assert!(out.status.success(), "{args:?} {env:?}\n{}\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn answers_everywhere(source: &str, expected: &str) {
    assert_eq!(run(source, &[], &[]), expected, "native");
    answers_on_the_other_routes(source, expected);
}

fn answers_on_the_other_routes(source: &str, expected: &str) {
    assert_eq!(run(source, &[], &[("ALMIDE_FORCE_METER_CODEGEN", "1")]), expected, "the standard codegen's own meter");
    assert_eq!(run(source, &["--target", "wasm"], &[]), expected, "wasm");
    let ir = almide::wasm_leg::lower_to_ir("main.almd", source).expect("front");
    let out = almide_interp::Interpreter::new(&ir).run_main();
    assert!(matches!(out.status, almide_interp::RunStatus::Ok), "{:?}\n{}", out.status, out.stdout);
    assert_eq!(out.stdout, expected, "the interpreter");
}

#[test]
fn a_spent_budget_leaves_at_once() {
    answers_everywhere(&program(HELPERS, &BODIES, "fan.bounded(compute.ms(2))"), &expected(BODIES.len()));
}

#[test]
fn a_passed_deadline_leaves_at_once() {
    answers_everywhere(&program(HELPERS, &BODIES, "fan.timeout(duration.ms(20))"), &expected(BODIES.len()));
}

#[test]
fn a_cut_leaves_a_callback_at_once() {
    let helpers = format!("{HELPERS}{CALLBACKS}");
    for region in ["fan.bounded(compute.ms(2))", "fan.timeout(duration.ms(20))"] {
        answers_on_the_other_routes(&program(&helpers, &CALLBACK_BODIES, region), &expected(CALLBACK_BODIES.len()));
    }
}

const NO_DEFAULT: &str = r#"type Shape = | Circle { r: Int } | Box { w: Int, h: Int }

fn dig(n: Int) -> Int = {
  var i = 0
  while i >= 0 { i = (i + n) % 1000003 }
  i
}
fn shape(n: Int) -> Shape = {
  let k = if n == 0 then dig(1) else n
  println("shape ${k}")
  Circle { r: k }
}
fn adder(n: Int) -> (Int) -> Int = {
  let k = if n == 0 then dig(1) else n
  println("adder ${k}")
  (x) => x + k
}
fn risky(n: Int) -> Result[Shape, String] = {
  let s = shape(n)
  if n > 5 then err("big") else ok(s)
}
fn show(r: Result[Shape, String]) -> String = match r {
  ok(Circle { r }) => "circle ${r}",
  ok(Box { w, h }) => "box ${w * h}",
  err(_) => "cut",
}
fn call(r: Result[(Int) -> Int, String]) -> Int = match r { ok(f) => f(1), err(_) => -2 }

effect fn main() -> Unit = {
  println(show(fan.bounded(compute.ms(2)) { shape(0) }))
  println(show(fan.bounded(compute.ms(2)) { shape(3) }))
  println(show(fan.timeout(duration.ms(20)) { shape(0) }))
  println(show(fan.timeout(duration.s(60)) { shape(4) }))
  println("${call(fan.bounded(compute.ms(2)) { adder(0) })} ${call(fan.bounded(compute.ms(2)) { adder(2) })}")
  println(show(fan.min(compute.ms(2)) { shape(0), shape(5) }))
  println(show(fan.min(compute.ms(2)) { shape(0), shape(0) }))
  println(show(fan.min(compute.ms(2)) { risky(0), risky(9), risky(2) }))
  println(show(fan.min(compute.ms(2), [0, 9], (n) => risky(n))))
  let none_won = fan.min(compute.ms(2)) { shape(0), shape(0) } ?? Box { w: 2, h: 3 }
  println(show(ok(none_won)))
  let one_won = fan.min(compute.ms(2)) { shape(0), shape(1) } ?? Box { w: 2, h: 3 }
  println(show(ok(one_won)))
}
"#;

const NO_DEFAULT_SAYS: &str = "cut
shape 3
circle 3
cut
shape 4
circle 4
adder 2
-2 3
shape 5
circle 5
cut
shape 9
shape 2
circle 2
shape 9
cut
box 6
shape 1
circle 1
";

#[test]
fn a_cut_value_without_a_default_is_not_made_up() {
    answers_on_the_other_routes(NO_DEFAULT, NO_DEFAULT_SAYS);
}

#[test]
fn a_cut_arm_loses_and_the_program_goes_on() {
    let source = format!("{HELPERS}\neffect fn main() -> Unit = {{\n  println(\"${{fan.min(compute.ms(2)) {{ pick([]), 7 }} ?? -2}}\")\n  println(\"${{fan.min(compute.ms(2), [1, 2], (x) => if x == 1 then ok(pick([])) else ok(x)) ?? -2}}\")\n  println(\"${{fan.min(compute.ms(2)) {{ pick([]), down(1) }} ?? -2}}\")\n}}\n");
    answers_everywhere(&source, "7\n2\n-2\n");
}

#[test]
fn a_window_inside_a_region_gives_its_memory_back() {
    let source = "type Tree = | Leaf | Node(Tree, Tree)\nfn make(d: Int) -> Tree = if d == 0 then Leaf else Node(make(d - 1), make(d - 1))\nfn count(t: Tree) -> Int = match t { Leaf => 1, Node(l, r) => 1 + count(l) + count(r) }\nfn work(d: Int) -> Int = count(make(d))\n\neffect fn main() -> Unit = {\n  println(\"${fan.bounded(compute.us(300)) { work(18) } ?? -1}\")\n}\n";
    let (rust, _) = almide_mir::pipeline::try_render_rust_source_certified(source).expect("the verified render");
    let window = rust.split("\nfn ").find(|f| f.starts_with("almd___fuel____rgn_window")).expect("the region's window");
    for part in ["almide_region_save()", "__AlmdOnLeave(", "almide_region_restore("] {
        assert!(window.contains(part), "{part} is missing:\n{window}");
    }
}

const IN_A_MODULE: &str = r#"fn dig(n: Int) -> Int = {
  var i = 0
  while i >= 0 { i = (i + n) % 1000003 }
  i
}
effect fn bounded() -> Int = fan.bounded(compute.ms(2)) { dig(1) } ?? -1
effect fn timed() -> Int = fan.timeout(duration.ms(20)) { dig(1) } ?? -2
effect fn first(n: Int) -> Int = fan.min(compute.ms(2)) { dig(1), n } ?? -3
"#;

#[test]
fn a_region_inside_an_imported_module_is_cut() {
    let dir = tempfile::tempdir().expect("scratch");
    let src = dir.path().join("src");
    std::fs::create_dir(&src).expect("src");
    std::fs::write(dir.path().join("almide.toml"), "[package]\nname = \"cut\"\nversion = \"0.1.0\"\n").expect("manifest");
    std::fs::write(src.join("lib1.almd"), IN_A_MODULE).expect("module");
    std::fs::write(
        src.join("main.almd"),
        "import self.lib1\neffect fn main() -> Unit = println(\"${lib1.bounded()!} ${lib1.timed()!} ${lib1.first(7)!}\")\n",
    )
    .expect("entry");
    for (args, env) in [(&[][..], None), (&[], Some("1")), (&["--target", "wasm"], None)] {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_almide"));
        cmd.arg("run").args(args).arg("src/main.almd").current_dir(dir.path());
        if let Some(on) = env {
            cmd.env("ALMIDE_FORCE_METER_CODEGEN", on);
        }
        let out = cmd.output().expect("almide");
        assert!(out.status.success(), "{args:?} {env:?}\n{}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout), "-1 -2 7\n", "{args:?} {env:?}");
    }
}

#[test]
fn a_bang_in_the_body_ends_the_body_only() {
    let source = r#"type Oops = | Bad(Int) | Lost

fn pick(n: Int) -> Result[Int, String] = if n > 1 then err("big ${n}") else ok(n)
fn typed(n: Int) -> Result[Int, Oops] = if n > 1 then err(Bad(n)) else ok(n)
fn spin(n: Int) -> Result[Int, String] = {
  var i = n
  while i >= 0 { i = (i + 1) % 1000003 }
  ok(i)
}
effect fn deadline() -> Result[Int, String] = err("no deadline")

effect fn run() -> Result[Int, String] = {
  match fan.timeout(duration.ms(deadline()!)) { pick(1)! } {
    ok(v) => println("ran ${v}"),
    err(e) => println("the body got ${e}"),
  }
  ok(1)
}
effect fn limits(n: Int) -> Result[Int, String] = if n > 1 then err("no limit") else ok(500)
effect fn least(n: Int) -> Result[Int, String] = {
  match fan.min(compute.us(limits(n)!)) { n, n + 1 } {
    ok(v) => println("least ${v}"),
    err(e) => println("the arms got ${e}"),
  }
  match fan.min(compute.us(limits(n)!), [n], (x) => ok(x + 5)) {
    ok(v) => ok(v),
    err(e) => err("the elements got ${e}"),
  }
}

effect fn main() -> Unit = {
  match fan.timeout(duration.s(60)) { typed(2) } {
    ok(v) => println("${v}"),
    err(e) => println(e),
  }
  println("${fan.timeout(duration.ms(50)) { spin(1)! + 1 } ?? 3}")
  println("${fan.bounded(compute.us(50)) { spin(1)! + 1 } ?? 4}")
  println("${fan.timeout(duration.ms(50)) { spin(1) } ?? 5}")
  println("${fan.min(compute.ms(5), [3, 1, 2], (x) => ok(pick(x)! * 10)) ?? 7}")
  let sum = fan.bounded(compute.ms(5)) {
    var t = 0
    for n in [1, 2, 3] { t = t + pick(1)! + n }
    t
  } ?? 0
  println("${sum}")
  match fan.timeout(duration.s(60)) { let _ = pick(2)! } {
    ok(_) => println("done"),
    err(e) => println(e),
  }
  for n in [1, 2] {
    match least(n) {
      ok(v) => println("least ${v}"),
      err(e) => println("left with ${e}"),
    }
  }
  match run() {
    ok(v) => println("went on ${v}"),
    err(e) => println("left with ${e}"),
  }
}
"#;
    answers_everywhere(source, "Bad(2)\n3\n4\n5\n10\n9\nbig 2\nleast 1\nleast 6\nleft with no limit\nleft with no deadline\n");
}

#[test]
fn a_failing_body_may_answer_a_tuple() {
    let source = r#"fn pair(n: Int) -> Result[(Int, String), String] = if n > 1 then err("p") else ok((n, "x"))

effect fn main() -> Unit = for n in [1, 2] {
  match fan.timeout(duration.s(60)) { pair(n)! } {
    ok((a, b)) => println("${a} ${b}"),
    err(e) => println(e),
  }
}
"#;
    answers_on_the_other_routes(source, "1 x\np\n");
}
