use std::process::Command;

const FNS: &str = "fn f(n: Int) -> Result[Int, String] = if n > 2 then err(\"big\") else ok(n)\nfn o(n: Int) -> Option[Int] = if n > 2 then none else some(n)\nfn rr(n: Int) -> Result[Result[Int, String], String] = if n > 2 then err(\"big\") else ok(f(n))\n";

fn prints(source: &str, expected: &str) {
    prints_on(&["rust", "wasm"], source, expected);
}

fn prints_on(targets: &[&str], source: &str, expected: &str) {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = dir.path().join("program.almd");
    std::fs::write(&file, format!("{FNS}{source}")).expect("write");
    for &target in targets {
        let out = Command::new(env!("CARGO_BIN_EXE_almide"))
            .args(["run", "--target", target])
            .args((target == "wasm").then_some("--allow-incomplete-verification"))
            .arg(&file)
            .output()
            .expect("run almide");
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{target}: {said}\n{source}");
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim_end(), expected, "{target}: {source}");
    }
}

#[test]
fn parentheses_around_a_callback_keep_the_first_error_form() {
    for (xs, call, expected) in [
        ("List[Int]", "list.map([1, 2], ((x: Int) => f(x)! + 1))", "[ok([2, 3])]"),
        ("List[Int]", "list.map([1, 3], ((x: Int) => f(x)!))", "[err(\"big\")]"),
        ("List[Int]", "list.filter([1, 2], (((x: Int) => f(x)! > 1)))", "[ok([2])]"),
        ("List[Int]", "[1, 2] |> list.map(((x: Int) => f(x)! + 1))", "[ok([2, 3])]"),
        ("Map[String, Int]", "map.map([\"a\": 1], ((x: Int) => f(x)! + 1))", "[ok([\"a\": 2])]"),
    ] {
        prints(
            &format!("fn t() -> Result[{xs}, String] = {call}\neffect fn main() -> Unit = println(\"${{[t()]}}\")\n"),
            expected,
        );
    }
}

#[test]
fn parentheses_around_a_callback_of_a_users_function_change_nothing() {
    prints(
        "fn h(g: (Int) -> Int) -> Int = g(1) + g(2)\nfn t() -> Result[Int, String] = h(((x: Int) => f(x)!))\neffect fn main() -> Unit = println(\"${[t()]}\")\n",
        "[ok(3)]",
    );
}

#[test]
fn a_parameter_that_returns_a_result_takes_a_propagating_callback() {
    for (types, slot) in [
        ("", "Result[Int, String]"),
        ("", "Int!"),
        ("type R = Result[Int, String]\n", "R"),
        ("type R[T] = Result[T, String]\ntype S = R[Int]\n", "S"),
    ] {
        for (call, expected) in [
            ("h((x: Int) => f(x)! + 1)", "[ok(2)]"),
            ("h((x: Int) => { let y = f(x + 2)!; ok(y) })", "[err(\"big\")]"),
            ("h(((x: Int) => f(x)!))", "[ok(1)]"),
        ] {
            prints(
                &format!("{types}fn h(g: (Int) -> {slot}) -> Result[Int, String] = g(1)\nfn t() -> Result[Int, String] = {call}\neffect fn main() -> Unit = println(\"${{[t()]}}\")\n"),
                expected,
            );
        }
    }
}

#[test]
fn a_failing_callback_leaves_the_callback_only() {
    let mut body = String::new();
    let calls = [
        "option.map(some(3), k)",
        "result.map(g, (x: Int) => f(x)!)",
        "list.sort_by([3, 1], (x: Int) => f(x)!)",
        "list.unique_by([3], (x: Int) => f(x)!)",
        "list.zip_with([3], [1], (x: Int, y: Int) => f(x)! + y)",
        "map.map([1: 3], if a then (x: Int) => f(x)! else (x: Int) => f(x)! + 1)",
        "map.map([1: 3], (x: Int) => f(x)!)",
        "list.map([3], (x: Int) => f(x)!)",
        "map.map([1: 3], { let z = 1; (x: Int) => f(x)! + z })",
    ];
    for (i, call) in calls.iter().enumerate() {
        body += &format!("fn t{i}(a: Bool) -> Result[Int, String] = {{\n  let g: Result[Int, String] = ok(3)\n  let k = (x: Int) => f(x)!\n  let _ = {call}\n  ok(7)\n}}\n");
    }
    let shown: Vec<String> = (0..calls.len()).map(|i| format!("t{i}(true)")).collect();
    let want = vec!["ok(7)"; calls.len()].join(", ");
    prints(&format!("{body}effect fn main() -> Unit = println(\"${{[{}]}}\")\n", shown.join(", ")), &format!("[{want}]"));
}

#[test]
fn a_callback_that_ends_in_a_propagation_reads_like_one_that_names_the_value() {
    for (call, expected) in [
        ("list.map([1, 2], (x: Int) => o(x)!)", "[ok([1, 2])]"),
        ("list.map([1, 3], (x: Int) => o(x)!)", "[err(\"none\")]"),
        ("list.map([1, 2], (x: Int) => rr(x)!)", "[ok([1, 2])]"),
        ("list.map([1, 2], (x: Int) => { let y = rr(x)!; y })", "[ok([1, 2])]"),
        ("list.map([1, 3], (x: Int) => rr(x)!!)", "[err(\"big\")]"),
        ("list.filter([1, 2], (x: Int) => { let y: Option[Bool] = some(x > 1); y }!)", "[ok([2])]"),
    ] {
        prints(
            &format!("fn t() -> Result[List[Int], String] = {call}\neffect fn main() -> Unit = println(\"${{[t()]}}\")\n"),
            expected,
        );
    }
}

#[test]
fn a_function_that_cannot_take_a_failing_callback_is_not_blamed_for_it() {
    for (body, answer) in [
        ("{ let k = (x: Int) => g(x); k(1) + 1 }", "Int"),
        ("option.map(some(3), (x) => g(x)) ?? 0", "Int"),
        ("list.sum(list.map([1, 2], (x) => g(x)))", "Int"),
        ("(x) => g(x)", "(Int) -> Int"),
        ("ok(g(1))", "Result[Int, String]"),
        ("{ var s = 0; for i in [1, 2] { s = s + g(i) }; s }", "Int"),
    ] {
        let source = format!("{FNS}fn h(g: (Int) -> Int) -> {answer} = {body}\nfn t() -> Unit = {{\n  let r = h((x: Int) => f(x)! + 1)\n  ()\n}}\nfn main() -> Unit = t()\n");
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("program.almd");
        std::fs::write(&file, &source).expect("write");
        let out = Command::new(env!("CARGO_BIN_EXE_almide")).arg("check").arg(&file).output().expect("run almide");
        let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        assert!(!out.status.success(), "{source}");
        assert!(said.contains("error[E005]: argument 'g' expects"), "{source}\n{said}");
        assert!(!said.contains("__fallible") && said.matches("error[").count() == 1, "{source}\n{said}");
    }
}

#[test]
fn every_spelling_of_a_call_stops_at_the_first_error() {
    for (call, expected) in [
        ("[1, 3].map((x) => f(x)!)", "[err(\"big\")]"),
        ("[1, 2].map((x: Int) => f(x)! + 1)", "[ok([2, 3])]"),
        ("[1, 2].filter(((x: Int) => f(x)! > 1))", "[ok([2])]"),
        ("[1, 3].map((x) => f(x)!) ?? [0]", "[[0]]"),
        ("[1, 2].map((x) => x + 1)", "[[2, 3]]"),
        ("some(1).map((x) => f(x)!)", "[ok(some(1))]"),
        ("[1: 3].map((x) => f(x)!)", "[err(\"big\")]"),
        ("1 |> h((x: Int) => f(x)!)", "[ok(2)]"),
        ("3 |> h((x: Int) => f(x)!)", "[err(\"big\")]"),
        ("1.h((x: Int) => f(x)!)", "[ok(2)]"),
        ("1.h((x: Int) => x)", "[2]"),
        ("1 |> h((x: Int) => x)", "[2]"),
        ("[1, 2].map((x) => f(x)!) |> result.is_ok", "[true]"),
    ] {
        prints(
            &format!("fn h(n: Int, g: (Int) -> Int) -> Int = g(n) + 1\neffect fn main() -> Unit = println(\"${{[{call}]}}\")\n"),
            expected,
        );
    }
}

#[test]
fn a_function_with_a_librarys_name_does_not_take_the_librarys_calls() {
    prints(
        "fn map(n: Int, g: (Int) -> Int) -> Int = g(n)\neffect fn main() -> Unit = println(\"${[list.map([1], (x) => f(x)!)]} ${[[1].map((x) => f(x)!)]} ${[map(1, (x: Int) => f(x)!)]}\")\n",
        "[ok([1])] [ok([1])] [ok(1)]",
    );
}

#[test]
fn a_failing_callback_inside_a_function_that_takes_one() {
    let fns = "fn h(g: (Int) -> Int) -> Int = g(1) + 1\nfn k(n: Int, g: (Int) -> Int) -> Int = g(n) + (h((x: Int) => f(x)!) ?? 0)\n";
    prints(
        &format!("{fns}effect fn main() -> Unit = println(\"${{[k(1, (x: Int) => f(x)!), k(3, (x: Int) => f(x)!)]}} ${{[k(1, (x: Int) => x)]}}\")\n"),
        "[ok(3), err(\"big\")] [3]",
    );
}

#[test]
fn a_function_that_leaves_early_takes_no_failing_callback() {
    for (body, ret) in [
        ("{ let b = o!; some(g(b)) }", "Option[Int]"),
        ("{ guard o != none else none; some(g(1)) }", "Option[Int]"),
        ("{ guard let b = o else 0; g(b) }", "Int"),
    ] {
        let source = format!("{FNS}fn h(g: (Int) -> Int, o: Option[Int]) -> {ret} = {body}\nfn main() -> Unit = {{\n  let r = h((x: Int) => f(x)!, none)\n  ()\n}}\n");
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("program.almd");
        std::fs::write(&file, &source).expect("write");
        let out = Command::new(env!("CARGO_BIN_EXE_almide")).arg("check").arg(&file).output().expect("run almide");
        let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        assert!(!out.status.success() && said.contains("error[E005]: argument 'g' expects"), "{source}\n{said}");
        assert!(!said.contains("__fallible"), "{source}\n{said}");
    }
}

const TAKERS: &str = "fn k[A, B](x: A, g: (A) -> B) -> B = g(x)\nfn twice(g: (Int) -> Int, n: Int) -> Int = g(g(n))\n";

#[test]
fn a_callback_passed_on_stops_at_the_first_error() {
    for (body, ret, n, expected) in [
        ("k(n, g)", "Int", 1, "[ok(1)]"),
        ("k(n, g)", "Int", 3, "[err(\"big\")]"),
        ("k(n, g) + g(n)", "Int", 2, "[ok(4)]"),
        ("k(n, (g))", "Int", 3, "[err(\"big\")]"),
        ("n |> k(g)", "Int", 3, "[err(\"big\")]"),
        ("n.k(g)", "Int", 3, "[err(\"big\")]"),
        ("twice(g, n) + 1", "Int", 2, "[ok(3)]"),
        ("if n > 5 then 0 else h(n + 4, g) + g(n)", "Int", 2, "[ok(2)]"),
        ("if n > 5 then 0 else h(n + 2, g) + g(n)", "Int", 1, "[err(\"big\")]"),
        ("list.map([1, n], g)", "List[Int]", 2, "[ok([1, 2])]"),
        ("list.map([1, n], g)", "List[Int]", 3, "[err(\"big\")]"),
        ("[1, n] |> list.map(g) |> list.map((x) => x + 1)", "List[Int]", 2, "[ok([2, 3])]"),
        ("option.map(some(n), g) ?? 0", "Int", 3, "[err(\"big\")]"),
        ("map.map([\"a\": n], g)", "Map[String, Int]", 2, "[ok([\"a\": 2])]"),
        ("list.map(list.map([n], g), g)", "List[Int]", 2, "[ok([2])]"),
        ("{ let a = k(n, g); let b = list.map([a], g); list.len(b) + a }", "Int", 1, "[ok(2)]"),
    ] {
        prints(
            &format!("{TAKERS}fn h(n: Int, g: (Int) -> Int) -> {ret} = {body}\neffect fn main() -> Unit = println(\"${{[h({n}, (x: Int) => f(x)!)]}}\")\n"),
            expected,
        );
    }
}

#[test]
fn a_callback_of_two_values_is_passed_on_to_a_fold() {
    for (n, expected) in [(2, "[ok(3)]"), (3, "[err(\"big\")]")] {
        prints(
            &format!("fn h(xs: List[Int], g: (Int, Int) -> Int) -> Int = list.fold(xs, 0, g)\neffect fn main() -> Unit = println(\"${{[h([1, {n}], (a: Int, x: Int) => a + f(x)!)]}}\")\n"),
            expected,
        );
        prints(
            &format!("fn h(xs: List[Int], g: (Int) -> Int) -> List[Int] = xs.map(g)\neffect fn main() -> Unit = println(\"${{[h([3, {n}], (x: Int) => f(x - 1)! + 1)]}}\")\n"),
            "[ok([3, 2])]".replace('2', &n.to_string()).as_str(),
        );
    }
}

#[test]
fn functions_that_pass_a_callback_to_each_other() {
    let fns = "fn even(n: Int, g: (Int) -> Int) -> Int = if n < 1 then 0 else g(n) + odd(n - 1, g)\nfn odd(n: Int, g: (Int) -> Int) -> Int = if n < 1 then 0 else even(n - 1, g)\n";
    for (n, expected) in [(2, "[ok(2)]"), (3, "[err(\"big\")]"), (4, "[err(\"big\")]")] {
        prints(
            &format!("{fns}effect fn main() -> Unit = println(\"${{[even({n}, (x: Int) => f(x)!)]}} ${{even({n}, (x: Int) => x)}}\")\n"),
            &format!("{expected} {}", if n == 3 { 4 } else { n * (n + 2) / 4 }),
        );
    }
}

#[test]
fn a_callback_passed_where_it_cannot_stop_is_refused_by_name() {
    for (extra, body) in [
        ("", "{ let k = g; k(1) }"),
        ("", "{ var s = 0; for i in [1, 2] { s = s + k(i, g) }; s }"),
        ("", "list.sum(list.map([1, 2], (x) => k(x, g)))"),
        ("fn later(g: (Int) -> Int) -> Int = { let z = (x: Int) => g(x); z(1) }\n", "later(g)"),
        ("", "{ let a = g(1); let g = (x: Int) => x; g(a) }"),
    ] {
        let source = format!("{FNS}{TAKERS}{extra}fn h(g: (Int) -> Int) -> Int = {body}\nfn t() -> Unit = {{\n  let r = h((x: Int) => f(x)! + 1)\n  ()\n}}\nfn main() -> Unit = t()\n");
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("program.almd");
        std::fs::write(&file, &source).expect("write");
        let out = Command::new(env!("CARGO_BIN_EXE_almide")).arg("check").arg(&file).output().expect("run almide");
        let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        assert!(!out.status.success() && said.contains("error[E005]: argument 'g' expects"), "{source}\n{said}");
        assert!(!said.contains("__fallible") && !said.contains("__given"), "{source}\n{said}");
    }
}

#[test]
fn a_parameter_named_like_a_failing_function_is_the_parameter() {
    prints(
        "fn bad(n: Int) -> Int! = err(\"bad\")\nfn k(x: Int, g: (Int) -> Int) -> Int = g(x)\nfn h(x: Int, bad: (Int) -> Int) -> Int = k(x, bad)\neffect fn main() -> Unit = println(\"${h(1, (x: Int) => x + 1)} ${[h(1, (x: Int) => f(x)!)]}\")\n",
        "2 [ok(1)]",
    );
}

#[test]
fn a_callback_no_closure_of_the_program_fits_still_builds() {
    for types in ["(Int, Int) -> Int", "(Int, Int) -> Int, n: Int"] {
        prints(
            &format!("fn h(xs: List[Int], g: {types}) -> Int = list.fold(xs, 0, g)\neffect fn main() -> Unit = println(\"a\")\n"),
            "a",
        );
    }
    prints(
        "fn h(xs: List[String], g: (String, String) -> String) -> String = list.fold(xs, \"\", g)\neffect fn main() -> Unit = println(\"a\")\n",
        "a",
    );
}

#[test]
fn a_fold_that_starts_from_a_failing_closure_takes_its_callback_as_written() {
    prints_on(
        &["wasm"],
        "fn keep(xs: List[Int]) -> (Int) -> Result[Int, String] = list.fold(xs, (x: Int) => f(x)! + 1, (g: (Int) -> Result[Int, String], x: Int) => g)\nfn pipe(xs: List[Int]) -> (Int) -> Result[Int, String] = xs |> list.fold((x: Int) => f(x)! + 1, (g: (Int) -> Result[Int, String], x: Int) => g)\nfn method(xs: List[Int]) -> (Int) -> Result[Int, String] = xs.fold((x: Int) => f(x)! + 1, (g: (Int) -> Result[Int, String], x: Int) => g)\neffect fn main() -> Unit = println(\"${[keep([1])(2), pipe([1])(3), method([1])(1)]}\")\n",
        "[ok(3), err(\"big\"), ok(2)]",
    );
}

#[test]
fn a_callback_kept_as_the_start_of_a_fold_is_not_passed_on() {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = dir.path().join("program.almd");
    let source = "fn h(xs: List[Int], g: (Int) -> Int) -> Int = list.fold(xs, g, (a: (Int) -> Int, x: Int) => a)(1)\nfn t() -> Result[Int, String] = h([1], (x: Int) => f(x)!)\neffect fn main() -> Unit = println(\"${[t()]}\")\n";
    std::fs::write(&file, format!("{FNS}{source}")).expect("write");
    let out = Command::new(env!("CARGO_BIN_EXE_almide")).arg("check").arg(&file).output().expect("run almide");
    assert!(!out.status.success(), "{source}");
    let said = [out.stdout, out.stderr].concat();
    assert!(String::from_utf8_lossy(&said).contains("E005"), "{}", String::from_utf8_lossy(&said));
}

#[test]
fn a_computed_callee_fails_before_its_arguments() {
    let fails = "fn no() -> Result[Int, String] = err(\"callee\")\nfn no1() -> Result[(List[Int]) -> Int, String] = err(\"callee\")\nfn no2() -> Result[(List[Int], Int) -> Int, String] = err(\"callee\")\nfn xs() -> Result[List[Int], String] = err(\"argument\")\nfn n() -> Result[Int, String] = err(\"argument\")\n";
    for call in [
        "(no1()!)(xs()!)",
        "(no2()!)(xs()!, 1)",
        "(no2()!)([1], n()!)",
        "(no1()!)((1, xs()!).1)",
        "(no1()!)([n()!])",
        "(match no()! { _ => ((x: Int, y: Int) => x) })(1, n()!)",
        "(match no()! { _ => ((x: Map[String, Int], y: Int) => y) })([\"a\": n()!], (1, n()!).1)",
    ] {
        prints(
            &format!("{fails}fn t() -> Result[Int, String] = ok({call})\neffect fn main() -> Unit = println(\"${{[t()]}}\")\n"),
            "[err(\"callee\")]",
        );
    }
}
