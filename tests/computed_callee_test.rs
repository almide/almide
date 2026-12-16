use std::process::Command;

fn prints(body: &str, expected: &str) {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = dir.path().join("callee.almd");
    std::fs::write(&file, format!("{body}\n")).expect("write");
    for target in ["rust", "wasm"] {
        let out = Command::new(env!("CARGO_BIN_EXE_almide"))
            .args(["run", "--target", target, "--allow-incomplete-verification"])
            .arg(&file)
            .output()
            .expect("run almide");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{target}: {body}\n{stderr}");
        assert_eq!(String::from_utf8_lossy(&out.stdout), format!("{expected}\n"), "{target}: {body}");
    }
}

#[test]
fn a_list_pattern_chooses_the_function_to_call() {
    prints(
        "fn f(xs: List[Int]) -> Int = (match xs { [] => ((x: Int) => x), [a, ..] => ((x: Int) => x + a) })(7)\nfn main() -> Unit = println(\"${f([])} ${f([3])}\")",
        "7 10",
    );
}

#[test]
fn a_list_pattern_below_the_called_expression_is_lowered() {
    prints(
        "fn f(xs: List[Bool]) -> Int = (match (match xs { [] => \"\", _ => \"b\" }) { \"b\" => ((x: Int) => x), _ => ((x: Int) => 0 - x) })(7)\nfn main() -> Unit = println(\"${f([])} ${f([true])}\")",
        "-7 7",
    );
}

#[test]
fn a_name_bound_by_the_called_match_has_a_local() {
    prints(
        "fn f(n: Int) -> Int = (match n { 0 => ((x: Int) => x), k => ((x: Int) => x + k) })(7)\nfn main() -> Unit = println(\"${f(0)} ${f(3)}\")",
        "7 10",
    );
}

#[test]
fn a_name_bound_in_an_argument_of_the_called_call_has_a_local() {
    prints(
        "fn adder(n: Int) -> (Int) -> Int = (x: Int) => x + n\nfn f(o: Option[Int]) -> Int = adder(match o { some(k) => k, none => 0 })(7)\nfn main() -> Unit = println(\"${f(none)} ${f(some(3))}\")",
        "7 10",
    );
}
