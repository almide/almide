use std::path::Path;
use std::process::Command;

const TYPES: &[(&str, &str)] = &[
    ("Int", "2"),
    ("Int8", "2"),
    ("UInt64", "2"),
    ("Float", "1.5"),
    ("Float32", "1.5"),
    ("Age", "2"),
    ("Bool", "true"),
    ("String", "\"a\""),
    ("List[Int]", "[1]"),
    ("Int?", "some(1)"),
    ("Map[String, Int]", "[\"a\": 1]"),
    ("(Int, Int)", "(1, 2)"),
    ("Bytes", "bytes.from_list([1])"),
    ("Rec", "Rec { n: 1 }"),
    ("Col", "Red"),
];

const OPERATORS: &[&str] = &["+", "-", "*", "/", "%", "^", "<", ">=", "==", "..<", "..."];

const DECLS: &str = "type Age = Int\n\ntype Rec = { n: Int }\n\ntype Col = | Red | Blue\n\n";

struct Cell {
    function: String,
    call: String,
    label: String,
}

fn cells(op: &str) -> Vec<Cell> {
    let mut out = Vec::new();
    for (left, l) in TYPES {
        for (right, r) in TYPES {
            let name = format!("cell{}", out.len());
            out.push(Cell {
                function: format!("fn {name}(p: {left}, q: {right}) -> Int = list.len([p {op} q])"),
                call: format!("  println(\"${{{name}({l}, {r})}}\")"),
                label: format!("{left} {op} {right}"),
            });
        }
    }
    out
}

fn almide(args: &[&str], file: &Path) -> (bool, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_almide")).args(args).arg(file).output().expect("run almide");
    (out.status.success(), format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)))
}

fn program(kept: &[&Cell]) -> String {
    let functions: Vec<&str> = kept.iter().map(|c| c.function.as_str()).collect();
    let calls: Vec<&str> = kept.iter().map(|c| c.call.as_str()).collect();
    format!("{DECLS}{}\n\nfn main() -> Unit = {{\n  println(\"start\")\n{}\n}}\n", functions.join("\n"), calls.join("\n"))
}

#[test]
fn every_operator_the_checker_accepts_builds_on_both_targets() {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = dir.path().join("cells.almd");
    let mut accepted_total = 0;
    for op in OPERATORS {
        let all = cells(op);
        let accepted: Vec<&Cell> = all
            .iter()
            .filter(|cell| {
                std::fs::write(&file, program(&[cell])).expect("write");
                let (ok, text) = almide(&["check"], &file);
                assert!(!text.contains("internal compiler error"), "{}: {text}", cell.label);
                ok
            })
            .collect();
        accepted_total += accepted.len();
        std::fs::write(&file, program(&accepted)).expect("write");
        let mut outputs = Vec::new();
        for target in [&["run"][..], &["run", "--target", "wasm"][..]] {
            let (ok, text) = almide(target, &file);
            let labels: Vec<&str> = accepted.iter().map(|c| c.label.as_str()).collect();
            assert!(ok, "`{op}` accepted for {labels:?} but `{target:?}` failed:\n{text}");
            outputs.push(text.lines().filter(|l| l.parse::<i64>().is_ok()).map(str::to_string).collect::<Vec<_>>());
        }
        assert_eq!(outputs[0], outputs[1], "`{op}`: the targets disagree");
    }
    assert!(accepted_total > 60, "only {accepted_total} cells were accepted: the sweep tested nothing");
}

fn check(source: &str) -> (bool, String) {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = dir.path().join("main.almd");
    std::fs::write(&file, format!("{DECLS}{source}")).expect("write");
    almide(&["check"], &file)
}

#[test]
fn a_type_found_late_or_bound_at_a_call_is_judged() {
    for (code, source) in [
        ("E126", "fn main() -> Unit = {\n  let f = (x) => x + 1.5\n  println(\"${f(1)}\")\n}\n"),
        ("E126", "fn add[T](a: T, b: T) -> T = a + b\nfn twice[U](a: U) -> U = add(a, a)\nfn main() -> Unit = println(\"${twice(true)}\")\n"),
        ("E030", "fn big[T](a: T, b: T) -> Bool = a > b\nfn main() -> Unit = println(\"${big(Rec { n: 1 }, Rec { n: 2 })}\")\n"),
        ("E030", "fn big[T](a: T, b: T) -> Bool = a > b\nfn main() -> Unit = println(\"${big((x: Int) => x, (x: Int) => x)}\")\n"),
    ] {
        let (ok, text) = check(source);
        assert!(!ok && text.contains(&format!("error[{code}]")), "want {code} for:\n{source}\ngot:\n{text}");
    }
    for source in [
        "fn add[T](a: T, b: T) -> T = a + b\nfn main() -> Unit = println(\"${add(1, 2)} ${add(1.5, 2.5)} ${add(\"a\", \"b\")}\")\n",
        "fn big[T](a: T, b: T) -> T = if a > b then a else b\nfn main() -> Unit = println(\"${big(1, 2)} ${big(1.5, 2.5)} ${big(\"a\", \"b\")}\")\n",
        "fn next(a: Age) -> Age = a + 1\nfn main() -> Unit = println(\"${next(1)}\")\n",
    ] {
        let (ok, text) = check(source);
        assert!(ok, "want it accepted:\n{source}\ngot:\n{text}");
    }
}
