use std::process::Command;

fn check(source: &str) -> (bool, String) {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = dir.path().join("program.almd");
    std::fs::write(&file, format!("{source}\nfn main() -> Unit = ()\n")).expect("write");
    let out = Command::new(env!("CARGO_BIN_EXE_almide")).arg("check").arg(&file).output().expect("run almide");
    (out.status.success(), format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)))
}

#[test]
fn a_list_pattern_takes_only_a_list() {
    for (ty, pattern) in [
        ("Int", "[]"),
        ("String", "[x]"),
        ("Map[Int, Int]", "[x, ..r]"),
        ("(List[Int]) -> Bool", "[_, ..r]"),
        ("(Int, Int)", "[a, b]"),
        ("Option[Int]", "some([])"),
        ("(Int, List[Int])", "([], _)"),
    ] {
        let (passed, said) = check(&format!("fn f(v: {ty}) -> Int = match v {{ {pattern} => 1, _ => 2 }}"));
        assert!(!passed && said.contains("list pattern requires a List value"), "{ty} {pattern}: {said}");
    }
    let (passed, said) = check("fn f[A](v: A) -> Int = match v { [] => 1, _ => 2 }");
    assert!(!passed, "{said}");
    for source in [
        "fn f[A](v: List[A]) -> Int = match v { [] => 0, [_, ..r] => f(r) }",
        "type L = List[Int]\nfn f(v: L) -> Int = match v { [x] => x, _ => 0 }",
        "fn f(v: Option[List[Int]]) -> Int = match v { some([x, ..]) => x, _ => 0 }",
        "fn f() -> List[Int] = list.map([[1], []], (v) => match v { [x] => x, _ => 0 })",
    ] {
        let (passed, said) = check(source);
        assert!(passed, "{source}: {said}");
    }
}

#[test]
fn a_recursive_call_binds_a_type_parameter_once() {
    for source in [
        "fn f[B](a: B, b: B) -> Int = f(a, 1)",
        "fn f[B](a: B, b: B) -> Int = f(1, a)",
        "fn f[A, B](a: A, b: B, c: B) -> Int = f(1, b, \"s\")",
        "fn f[B](a: List[B], b: B) -> Int = f(a, 1)",
    ] {
        let (passed, said) = check(source);
        assert!(!passed && said.contains("error["), "{source}: {said}");
    }
    for source in [
        "fn f[B](n: Int, a: B, b: B) -> B = if n < 1 then a else f(n - 1, b, a)",
        "fn f[A, B](n: Int, a: A, b: B) -> Int = if n < 1 then 0 else f(n - 1, b, a)",
        "fn f[A](xs: List[A], d: A) -> A = match xs { [] => d, [x, ..r] => f(r, x) }",
        "fn f[A](n: Int, a: A) -> Int = if n < 1 then 0 else f(n - 1, 1)",
    ] {
        let (passed, said) = check(source);
        assert!(passed, "{source}: {said}");
    }
}
