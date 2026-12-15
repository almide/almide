use std::process::Command;

const PRELUDE: &str = "type R = { xs: List[Int], ys: List[Int] }\n\
type Box = { r: R, n: Int }\n\
fn two(mut a: List[Int], mut b: List[Int]) -> Unit = {\n  list.push(a, 1)\n  list.push(b, 2)\n}\n\
fn one(mut a: List[Int], b: List[Int]) -> Unit = list.push(a, list.len(b))\n\
fn whole(mut r: R, mut xs: List[Int]) -> Unit = {\n  r.ys = [9]\n  list.push(xs, 1)\n}\n\
fn part_first(mut xs: List[Int], mut r: R) -> Unit = {\n  r.ys = [9]\n  list.push(xs, 1)\n}\n\
fn spread(mut a: List[Int], n: List[Int], mut b: List[Int]) -> Unit = {\n  list.push(a, list.len(n))\n  list.push(b, 2)\n}\n\
protocol Merge {\n  fn merge(mut self, mut other: Self) -> Unit\n  fn bump(mut self, by: Int) -> Unit\n}\n\
type Acc: Merge = { n: Int }\n\
fn Acc.merge(mut self: Acc, mut other: Acc) -> Unit = {\n  self.n = self.n + other.n\n  other.n = 0\n}\n\
fn Acc.bump(mut self: Acc, by: Int) -> Unit = {\n  self.n = self.n + by\n}\n";

fn check(decls: &str, body: &str) -> (bool, String) {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = dir.path().join("main.almd");
    let main = format!(
        "{PRELUDE}{decls}fn main() -> Unit = {{\n  var x: List[Int] = []\n  var y: List[Int] = []\n  var r: R = R {{ xs: [], ys: [] }}\n  var b: Box = Box {{ r: R {{ xs: [], ys: [] }}, n: 0 }}\n  {body}\n  println(\"${{x}} ${{y}} ${{r.xs}} ${{b.n}}\")\n}}\n"
    );
    std::fs::write(&file, main).expect("write");
    let out = Command::new(env!("CARGO_BIN_EXE_almide")).arg("check").arg(&file).output().expect("run almide");
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    (out.status.success(), text)
}

fn refused(code: &str, decls: &str, body: &str) {
    let (ok, text) = check(decls, body);
    let errors = text.matches("error[").count();
    assert!(!ok && errors == 1 && text.contains(&format!("error[{code}]")), "`{decls}{body}`: want one {code}, got:\n{text}");
}

fn accepted(decls: &str, body: &str) {
    let (ok, text) = check(decls, body);
    assert!(ok, "`{decls}{body}`: want it accepted, got:\n{text}");
}

#[test]
fn one_place_given_to_two_mut_parameters_is_e125() {
    for body in [
        "two(x, x)",
        "two(a: x, b: x)",
        "two(b: x, a: x)",
        "x |> two(x)",
        "x.two(x)",
        "two(r.xs, r.xs)",
        "whole(r, r.xs)",
        "part_first(r.xs, r)",
        "whole(b.r, b.r.xs)",
        "spread(x, y, x)",
    ] {
        refused("E125", "", body);
    }
}

#[test]
fn a_protocol_bound_call_is_judged_as_the_direct_one() {
    refused("E125", "fn both[T: Merge](mut t: T) -> Unit = t.merge(t)\n", "");
    refused("E032", "fn lose[T: Merge](t: T) -> Unit = t.bump(1)\n", "");
    accepted("fn join[T: Merge](mut t: T, mut u: T) -> Unit = t.merge(u)\n", "");
    accepted("fn keep[T: Merge](mut t: T) -> Unit = t.bump(1)\n", "");
}

#[test]
fn separate_places_and_plain_parameters_are_accepted() {
    for body in [
        "two(x, y)",
        "two(r.xs, r.ys)",
        "two(r.xs, b.r.xs)",
        "one(x, x)",
        "x |> one(x)",
        "spread(x, x, y)",
        "spread(n: x, a: y, b: x)",
        "one(b: x, a: y)",
        "x |> two(y)",
    ] {
        accepted("", body);
    }
}

#[test]
fn a_pipe_into_a_mut_parameter_is_checked_where_it_is_written() {
    refused("E032", "", "let k = [1]\n  k |> one(x)");
    refused("E032", "", "let k = [1]\n  k |> list.push(2)");
    refused("E032", "", "[1] |> one(x)");
    refused("E032", "fn inner(p: List[Int]) -> Unit = p |> list.push(1)\n", "");
    accepted("", "x |> list.push(2)");
    accepted("", "x |> list.push(2)\n  let k = [1]\n  println(\"${k}\")");
}
