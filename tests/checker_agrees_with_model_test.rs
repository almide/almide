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

#[test]
fn a_value_of_a_type_parameter_takes_no_operation_of_another_type() {
    let uses = [
        "{ let _ = x ?? y; 1 }",
        "{ let _ = x ?? 1; 1 }",
        "{ let _ = x?; 1 }",
        "match x { some(_) => 1, none => 2 }",
        "match x { none => 1, _ => 2 }",
        "match x { ok(_) => 1, err(_) => 2 }",
        "match x { (a, b) => 1, _ => 2 }",
        "match x { [a, ..r] => 1, _ => 2 }",
        "match x { true => 1, _ => 2 }",
        "{ for i in x { let _ = i }; 1 }",
        "if x then 1 else 2",
        "if not x then 1 else 2",
        "if x and true then 1 else 2",
        "if true or x then 1 else 2",
        "{ while x { () }; 1 }",
        "{ guard x else 3; 1 }",
        "{ let _ = x(1); 1 }",
        "{ let _ = x.name; 1 }",
        "{ let _ = x[0]; 1 }",
        "{ let { a } = x; 1 }",
        "{ let (a, b) = x; 1 }",
        "{ let _ = [x, 1]; 1 }",
        "{ let _ = if true then x else 1; 1 }",
        "{ let _ = 0..<x; 1 }",
        "{ let _ = list.len(x); 1 }",
        "{ let _ = x |> int.abs; 1 }",
        "{ let _ = [x: 1, 2: 2]; 1 }",
        "{ let z: Int = x; 1 }",
        "{ var z = x; z = 1; 1 }",
        "{ let _ = \"a\" + x; 1 }",
        "{ let _ = [\"a\"] + [x]; 1 }",
        "{ let _ = some(x) ?? 1; 1 }",
        "{ let z: Option[Int] = some(x); 1 }",
        "{ let z: Result[A, Int] = err(x); 1 }",
        "{ let _ = list.map([1], (k: A) => 1); 1 }",
    ];
    let passed: Vec<&str> = uses
        .iter()
        .filter(|body| check(&format!("fn f[A: Eq](x: A, y: A) -> Int = {body}")).0)
        .copied()
        .collect();
    assert!(passed.is_empty(), "check passes:\n{}", passed.join("\n"));
    for source in [
        "fn f[A](x: Option[A], y: A) -> A = x ?? y",
        "fn f[A](x: Result[A, String], y: A) -> A = match x { ok(v) => v, err(_) => y }",
        "fn f[A](x: A) -> List[A] = { var r: List[A] = []; for i in [x] { r = r + [i] }; r }",
        "fn f[A](g: () -> Option[A], y: A) -> A = g() ?? y",
        "fn f[T: { name: String, .. }](x: T) -> String = x.name",
    ] {
        let (passed, said) = check(source);
        assert!(passed, "{source}: {said}");
    }
}

#[test]
fn a_field_read_on_a_type_parameter_is_not_taken_from_another_type() {
    for source in [
        "type R = { name: String }\nfn f[A](x: A) -> String = x.name",
        "type R = { name: String }\ntype S = { name: String, age: Int }\nfn f[A](x: A) -> String = x.name",
        "fn f[T: { name: String, .. }](x: T) -> Int = x.age",
        "fn f[A](x: List[(A, Int)]) -> Int = list.sum(list.map(x, (p) => p.count))",
    ] {
        let (passed, said) = check(source);
        assert!(!passed && said.contains("no field"), "{source}: {said}");
    }
}

#[test]
fn every_arm_is_compared_when_the_first_is_an_error() {
    for (ret, arms) in [
        ("Result[Int, String]", "1 => err(\"b\"), 2 => ok(1), _ => ok(\"a\")"),
        ("Result[Int, String]", "1 => err(\"b\"), 2 => ok(1), _ => \"a\""),
        ("Result[Int, String]", "1 => err(\"b\"), 2 => err(\"c\"), 3 => ok(1), _ => ok(true)"),
    ] {
        let (passed, said) = check(&format!("fn f(x: Int) -> {ret} = match x {{ {arms} }}"));
        assert!(!passed && said.contains("error[E001]"), "{arms}: {said}");
    }
    for (ret, arms) in [
        ("Result[Int, String]", "1 => err(\"b\"), 2 => ok(1), _ => ok(2)"),
        ("Result[List[Int], String]", "1 => err(\"b\"), 2 => ok([1]), _ => ok([])"),
        ("Result[List[Int], String]", "1 => err(\"b\"), 2 => ok([]), _ => ok([])"),
        ("Result[Map[Int, Int], String]", "1 => err(\"b\"), 2 => err(\"c\"), 3 => ok([:]), _ => ok([:])"),
        ("Result[Int, String]", "1 => err(\"b\"), _ => err(\"c\")"),
    ] {
        let (passed, said) = check(&format!("fn f(x: Int) -> {ret} = match x {{ {arms} }}"));
        assert!(passed, "{arms}: {said}");
    }
}

#[test]
fn a_case_binds_a_type_parameter_once() {
    const TYPES: &str = "type P[A] = | P2(A, A)\ntype T[A] = | L | N(A, T[A])\n";
    for source in [
        "fn f() -> P[Int] = P2(1, \"a\")",
        "fn f() -> Int = { let _ = P2(1, true); 1 }",
        "fn f(t: T[String]) -> T[Int] = N(1, t)",
        "fn f(t: T[String]) -> T[String] = N(\"a\", N(1, t))",
        "fn f() -> T[String] = N(\"a\", N(1, L))",
        "fn f[B](b: B) -> P[B] = P2(b, 1)",
    ] {
        let (passed, said) = check(&format!("{TYPES}{source}"));
        assert!(!passed && said.contains("error["), "{source}: {said}");
    }
    for source in [
        "fn f() -> P[Int] = P2(1, 2)",
        "fn f() -> P[Float] = P2(1.0, 2.5)",
        "fn f(a: Int8) -> P[Int8] = P2(1, a)",
        "fn f() -> P[List[Int]] = P2([], [1])",
        "fn f() -> P[(Int) -> Int] = P2((x) => x, (x) => x + 1)",
        "fn f() -> T[String] = N(\"a\", N(\"b\", L))",
        "fn f[B](b: B) -> T[B] = N(b, N(b, L))",
        "fn f() -> List[P[Int]] = list.map([1, 2], (x) => P2(x, x))",
    ] {
        let (passed, said) = check(&format!("{TYPES}{source}"));
        assert!(passed, "{source}: {said}");
    }
}

#[test]
fn a_record_pattern_takes_its_own_type() {
    const TYPES: &str = "type R = { a: Int }\ntype S = { a: Int, b: Int }\ntype Same = { a: Int }\ntype V = | K { a: Int } | L\ntype G[A] = { a: A }\ntype Also = R\n";
    for (ty, pattern) in [("S", "R { a: y }"), ("Same", "R { a: y }"), ("V", "R { a: y }"), ("G[Int]", "R { a: y }"), ("R", "S { a: y, .. }")] {
        let (passed, said) = check(&format!("{TYPES}fn f(x: {ty}) -> Int = match x {{ {pattern} => y, _ => 2 }}"));
        assert!(!passed && said.contains("error[E0"), "{ty} {pattern}: {said}");
    }
    for (ty, pattern) in [("R", "R { a: y }"), ("Also", "R { a: y }"), ("R", "Also { a: y }"), ("G[Int]", "G { a: y }"), ("S", "S { a: y, .. }")] {
        let (passed, said) = check(&format!("{TYPES}fn f(x: {ty}) -> Int = match x {{ {pattern} => y }}"));
        assert!(passed, "{ty} {pattern}: {said}");
    }
    let (passed, said) = check(&format!("{TYPES}fn f(x: V) -> Int = match x {{ K {{ a: y }} => y, L => 2 }}"));
    assert!(passed, "{said}");
}

#[test]
fn a_record_pattern_takes_no_option_and_no_result() {
    for ty in ["Option[Int]", "Result[Int, String]", "Option[R]", "Result[R, String]", "Int", "List[R]", "R2"] {
        let (passed, said) = check(&format!(
            "type R = {{ a: Int }}\ntype R2 = | K(Int) | L\nfn f(x: {ty}) -> Int = match x {{ R {{ a: y }} => y, _ => 2 }}"
        ));
        assert!(!passed && said.contains("error[E0"), "{ty}: {said}");
    }
    let (passed, said) = check("type R = { a: Int }\nfn f(x: Option[R]) -> Int = match x { some(R { a: y }) => y, none => 2 }");
    assert!(passed, "{said}");
}
