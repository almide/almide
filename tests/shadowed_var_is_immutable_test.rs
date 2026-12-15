use std::path::Path;
use std::process::{Command, Output};

fn almide(dir: &Path, args: &[&str]) -> Output {
    let bin = std::env::var("ALMIDE_BIN").unwrap_or_else(|_| format!("{}/target/release/almide", env!("CARGO_MANIFEST_DIR")));
    Command::new(bin).args(args).current_dir(dir).output().unwrap()
}

fn text(out: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

fn project(main: &str, m: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("src")).unwrap();
    std::fs::write(dir.path().join("almide.toml"), "[package]\nname = \"pk\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = [\"IO.stdout\"]\n").unwrap();
    std::fs::write(dir.path().join("src/main.almd"), main).unwrap();
    std::fs::write(dir.path().join("src/m.almd"), m).unwrap();
    dir
}

fn refuses(main: &str, m: &str, expected: &[(&str, &str, usize)]) {
    let out = text(&almide(project(main, m).path(), &["check", "src/main.almd"]));
    let lines: Vec<&str> = out.lines().collect();
    let found: Vec<String> = lines
        .windows(2)
        .filter(|w| w[0].starts_with("error["))
        .map(|w| format!("{} @{}", w[0], w[1].trim().trim_start_matches("--> src/main.almd:")))
        .collect();
    assert_eq!(found.len(), expected.len(), "{out}");
    for ((code, subject, line), got) in expected.iter().zip(&found) {
        assert!(got.starts_with(&format!("error[{code}]")) && got.contains(subject) && got.contains(&format!("@{line}:")), "want {code} {subject} line {line}, got {got}");
    }
}

fn prints(main: &str, m: &str, expected: &str) {
    let dir = project(main, m);
    for target in ["rust", "wasm"] {
        let out = almide(dir.path(), &["run", "src/main.almd", "--target", target]);
        assert!(out.status.success(), "{target}: {}", text(&out));
        assert_eq!(String::from_utf8_lossy(&out.stdout), expected, "{target}");
    }
}

#[test]
fn a_binding_that_hides_a_var_is_immutable() {
    refuses(
        r#"type P = { n: Int, l: List[Int] }
var xs: List[Int] = []
var p = P { n: 1, l: [] }
fn add(mut l: List[Int], v: Int) -> Unit = list.push(l, v)
fn viaparam(xs: List[Int]) -> Unit = list.push(xs, 1)
effect fn main() -> Unit = {
  let xs = [1]
  list.push(xs, 2)
  add(xs, 2)
  xs |> add(3)
  xs[0] = 3
  xs = [4]
  xs.push(4)
  let p = P { n: 2, l: [] }
  p.n = 3
  list.push(p.l, 1)
  for xs in [[1], [2]] { list.push(xs, 1) }
  match some([1]) { some(xs) => list.push(xs, 1), none => () }
  let f = (xs: List[Int]) => { list.push(xs, 1) }
  f([1])
  let b = [1]
  {
    var b = [2]
    list.push(b, 3)
  }
  list.push(b, 3)
  println("${xs} ${p.n} ${b}")
}
"#,
        "",
        &[
            ("E032", "'xs'", 5),
            ("E032", "'xs'", 8),
            ("E032", "'xs'", 9),
            ("E032", "'xs'", 10),
            ("E009", "'xs'", 11),
            ("E009", "'xs'", 12),
            ("E032", "'xs'", 13),
            ("E009", "'p'", 15),
            ("E032", "'p'", 16),
            ("E032", "'xs'", 17),
            ("E032", "'xs'", 18),
            ("E032", "'xs'", 19),
            ("E032", "'b'", 26),
        ],
    );
}

#[test]
fn another_modules_var_makes_no_let_mutable() {
    refuses(
        r#"import self.m

let count = [5]

effect fn main() -> Unit = {
  list.push(count, 9)
  println("${count} ${m.size()}")
}
"#,
        "var count = [1]\n\nfn size() -> Int = list.len(count)\n",
        &[("E032", "'count'", 6)],
    );
}

#[test]
fn a_selected_name_is_what_its_module_declares() {
    let m = "var count = [1]\n\nlet fixed = [2]\n\nvar other = [3]\n";
    prints(
        "import self.m.{count}\nimport self.m\n\nfn grow() -> Unit = count |> list.push(8)\n\neffect fn main() -> Unit = {\n  list.push(count, 9)\n  grow()\n  println(\"${count} ${m.count}\")\n}\n",
        m,
        "[1, 9, 8] [1, 9, 8]\n",
    );
    refuses(
        "import self.m.{count, fixed}\n\neffect fn main() -> Unit = {\n  list.push(fixed, 9)\n  let count = [5]\n  list.push(count, 9)\n  println(\"${fixed} ${count}\")\n}\n",
        m,
        &[("E032", "'fixed'", 4), ("E032", "'count'", 6)],
    );
}

#[test]
fn the_hidden_var_comes_back_after_the_scope() {
    prints(
        r#"type P = { n: Int }
var xs: List[Int] = []
var n = 1
fn add(mut l: List[Int], v: Int) -> Unit = list.push(l, v)
fn param(mut xs: List[Int]) -> Unit = {
  list.push(xs, 1)
  let n = 5
  for xs in [1, 2] { println("${xs}") }
  list.push(xs, n)
}
fn after() -> Unit = list.push(xs, 100)
effect fn main() -> Unit = {
  var a = [1]
  if n > 0 then {
    let a = [9]
    println("${a}")
  } else ()
  list.push(a, 2)
  match some(3) { some(a) => println("${a}"), none => () }
  a[0] = 7
  let f = (a: Int) => a + 1
  list.push(a, f(1))
  for n in 0..<2 { println("${n}") }
  n = n + 1
  {
    let xs = [5]
    println("${xs}")
  }
  list.push(xs, 3)
  param(a)
  after()
  let b = [1]
  {
    var b = [2]
    list.push(b, 3)
    println("${b}")
  }
  let c = [1]
  var c2 = c
  add(c2, 4)
  while n < 4 {
    let a = n
    n = a + 1
  }
  add(a, 8)
  println("${a} ${xs} ${n} ${b} ${c2}")
}
"#,
        "",
        "[9]\n3\n0\n1\n[5]\n1\n2\n[2, 3]\n[7, 2, 2, 1, 5, 8] [3, 100] 4 [1] [1, 4]\n",
    );
}

#[test]
fn a_var_declared_below_its_writer_in_each_module() {
    prints(
        r#"import self.m

fn mine() -> Unit = list.push(count, 9)

var count = [5]

effect fn main() -> Unit = {
  mine()
  m.grow()
  println("${count} ${m.size()}")
}
"#,
        "fn grow() -> Unit = list.push(count, 2)\n\nvar count = [1]\n\nfn size() -> Int = list.len(count)\n",
        "[5, 9] 2\n",
    );
}

#[test]
fn a_scalar_write_is_refused_rather_than_dropped() {
    refuses(
        "var n = 1\n\nfn f() -> Int = {\n  let n = 5\n  n = 6\n  n\n}\n\nfn g(n: Int) -> Int = {\n  n = 7\n  n\n}\n\neffect fn main() -> Unit = println(\"${f()} ${g(2)} ${n}\")\n",
        "",
        &[("E009", "'n'", 5), ("E009", "'n'", 10)],
    );
    prints(
        "var n = 1\n\nfn f() -> Int = {\n  var n = 5\n  n = 6\n  n\n}\n\nfn g() -> Int = {\n  n = 7\n  n\n}\n\neffect fn main() -> Unit = println(\"${f()} ${n} ${g()} ${n}\")\n",
        "",
        "6 1 7 7\n",
    );
}

#[test]
fn an_inner_binding_leaves_the_outer_mutability_as_it_was() {
    refuses(
        r#"fn from_let(n: Int) -> Int = {
  let x = n
  let r = { var x = 5; x = x + 1; x }
  x = x + r
  x
}
fn from_param(x: Int) -> Int = {
  let r = { var x = 5; x = x + 1; x }
  x = x + r
  x
}
fn from_pattern(p: (Int, Int)) -> Int = {
  let (x, y) = p
  let r = { var x = 5; x = x + 1; x }
  x = x + r
  x + y
}
fn inner_let(n: Int) -> Int = {
  var x = n
  let r = { let x = 5; x = x + 1; x }
  x = x + r
  x
}
effect fn main() -> Unit = println("${from_let(3)} ${from_param(3)} ${from_pattern((3, 4))} ${inner_let(3)}")
"#,
        "",
        &[("E009", "'x'", 4), ("E009", "'x'", 9), ("E009", "'x'", 15), ("E009", "'x'", 20)],
    );
    prints(
        r#"fn outer_var(n: Int) -> Int = {
  var x = n
  let r = { let x = 5; x + 1 }
  x = x + r
  x
}
effect fn main() -> Unit = println("${outer_var(3)}")
"#,
        "",
        "9\n",
    );
}
