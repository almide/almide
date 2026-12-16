use std::path::Path;
use std::process::Command;

#[path = "support/verifier.rs"]
mod support_verifier;
use support_verifier::path_with_verifier;

const REASSIGNED: &str = r#"type P = { n: Int, s: String }

type Shape = | Dot | Line(String, Int)

var shelf: List[List[Int]] = [[1], [2]]
var names: List[List[String]] = [["a"], ["b", "c"]]
var best: Option[String] = none
var who: P = P { n: 1, s: "x" }
var pairs: List[(Int, String)] = [(1, "one")]
var shape: Shape = Line("a", 1)
var outcome: Result[Int, String] = ok(1)
var folk: List[P] = []

let base: List[List[Int]] = [[1], [2]]
let start: P = P { n: 1, s: "x" }
let nobody: Option[String] = none
let crowd: List[P] = [P { n: 1, s: "x" }, P { n: 2, s: "y" }]

fn matches(x: List[List[Int]]) -> Bool = x == base

fn same_start(p: P) -> Bool = if p.n > 0 then p == start else start == p

effect fn step(i: Int) -> Unit = {
  shelf = shelf + [[i]]
  who = P { n: i, s: "w${i}" }
  best = some("b${i}")
  folk = folk + [P { n: i, s: "f" }]
}

effect fn main() -> Unit = {
  println("${shelf == base} ${who == start} ${best == nobody} ${folk == crowd}")
  shelf = [[1], [3]]
  println("${shelf == base} ${shelf != base} ${base == shelf}")
  shelf = [[1], [2]]
  println("${shelf == base} ${matches(shelf)} ${same_start(who)}")
  for i in 1...3 {
    if shelf == base then println("at the start") else println("moved on ${i}")
    if best == some("b1") and who != start then println("b1") else ()
    step(i)!
  }
  println("${shelf == [[1], [2], [1], [2], [3]]} ${shelf} ${who} ${best}")
  println("${best == some("b3")} ${best == nobody} ${who == P { n: 3, s: "w3" }}")
  println("${names == [["a"], ["b", "c"]]} ${names == [["a"], ["b"]]} ${pairs == [(1, "one")]} ${pairs != []}")
  println("${shape == Line("a", 1)} ${shape == Dot} ${outcome == ok(1)} ${outcome == err("no")}")
  let kept = shelf
  shelf = []
  println("${shelf == kept} ${kept == shelf} ${shelf == []} ${list.len(kept)} ${crowd == crowd}")
}
"#;

const REASSIGNED_OUTPUT: &str = r#"true true true false
false true false
true true true
at the start
moved on 2
b1
moved on 3
true [[1], [2], [1], [2], [3]] P { n: 3, s: "w3" } some("b3")
true false true
true false true true
true false true false
false false true 5 true
"#;

const BRANCHES: &str = r#"type P = { n: Int, s: String }
let base: List[P] = [P { n: 1, s: "x" }]
var cur: List[P] = [P { n: 1, s: "x" }]
let empty: Option[P] = none
fn pick(flag: Bool, xs: List[P]) -> String = {
  let first = if flag then { if xs == base then "t" else "f" } else { if base == xs then "T" else "F" }
  var i = 0
  var seen = ""
  while i < list.len(xs) {
    seen = seen + (if xs == base and i == 0 then "!" else ".")
    i = i + 1
  }
  first + seen + (if base == xs then "=" else "/")
}
fn lazy(a: Bool, o: Option[P]) -> Bool = a and o == empty or o != empty
effect fn main() -> Unit = {
  println(pick(true, cur) + pick(false, cur) + pick(true, []) + pick(false, cur + cur))
  println("${lazy(true, none)} ${lazy(false, none)} ${lazy(false, some(P { n: 1, s: "" }))}")
  let same = (xs: List[P]) => xs == base and xs == cur
  println("${same(cur)} ${same([])} ${list.filter([base, [], cur], (x) => x == base) |> list.len}")
  match cur == base { true => println("yes"), false => println("no") }
}
"#;

const BRANCHES_OUTPUT: &str = r#"t!=T!=f/F../
true false true
true false 2
yes
"#;

fn almide(args: &[&str], file: &Path) -> (bool, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_almide"))
        .arg(args[0])
        .arg(file)
        .args(&args[1..])
        .env("PATH", path_with_verifier(None))
        .output()
        .expect("run almide");
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn certified_and_equal_on_both_targets(name: &str, source: &str, expected: &str) {
    let dir = tempfile::tempdir().expect("scratch");
    let file = dir.path().join(name);
    std::fs::write(&file, source).expect("write source");
    let (ok, out, err) = almide(&["verify", "--mir"], &file);
    assert!(ok, "{name} is not certified:\n{out}{err}");
    for target in [&["run"][..], &["run", "--target", "wasm"][..]] {
        let (ok, out, err) = almide(target, &file);
        assert!(ok, "{name} {target:?}:\n{err}");
        assert_eq!(out, expected, "{name} {target:?}");
    }
}

#[test]
fn a_module_level_value_is_compared_after_it_is_reassigned() {
    certified_and_equal_on_both_targets("reassigned.almd", REASSIGNED, REASSIGNED_OUTPUT);
}

#[test]
fn a_module_level_value_is_compared_in_every_branch() {
    certified_and_equal_on_both_targets("branches.almd", BRANCHES, BRANCHES_OUTPUT);
}
