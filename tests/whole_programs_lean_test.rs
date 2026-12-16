use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const HELPER: &str = "fn okay[T](x: T) -> Result[T, String] = ok(x)\n";
const ROWS: usize = 600;
const BATCH: usize = 40;

#[derive(Clone)]
struct Row {
    seed: String,
    slip: String,
    verdict: String,
    value: String,
    functions: String,
}

fn table() -> Vec<Row> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("proofs/whole-programs.tsv");
    let text = std::fs::read_to_string(&path).expect("read the table written by `lake exe wholeprograms 0 600`");
    let rows: Vec<Row> = text
        .lines()
        .map(|line| {
            let cells: Vec<&str> = line.split('\t').collect();
            let [seed, slip, verdict, value, functions] = cells[..] else { panic!("bad row: {line}") };
            assert!(matches!(verdict, "value" | "abort" | "refuse"), "bad row: {line}");
            Row {
                seed: seed.into(),
                slip: slip.into(),
                verdict: verdict.into(),
                value: value.into(),
                functions: functions.replace("\\n", "\n"),
            }
        })
        .collect();
    assert_eq!(rows.len(), ROWS);
    rows
}

fn walls(target: &str) -> BTreeMap<String, String> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("proofs/whole-programs-walls.tsv");
    let text = std::fs::read_to_string(&path).expect("read the programs a target does not build yet");
    let mut found = BTreeMap::new();
    for line in text.lines() {
        let cells: Vec<&str> = line.split('\t').collect();
        let [seed, on, issue] = cells[..] else { panic!("bad row: {line}") };
        assert!(matches!(on, "check" | "rust" | "wasm") && issue.starts_with('#'), "bad row: {line}");
        if on == target {
            assert!(found.insert(seed.to_string(), issue.to_string()).is_none(), "twice: {line}");
        }
    }
    found
}

fn almide(args: &[&str], file: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_almide")).arg(args[0]).arg(file).args(&args[1..]).env("ALMIDE_CERTIFY_OWNERSHIP", "off").output().expect("run almide")
}

fn text(out: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

fn program(rows: &[Row]) -> String {
    let functions: Vec<&str> = rows.iter().map(|r| r.functions.as_str()).collect();
    let prints: Vec<String> = rows.iter().map(|r| format!("  println(\"{0}=\" + p{0}show())", r.seed)).collect();
    format!("{HELPER}{}\neffect fn main() -> Unit = {{\n{}\n}}\n", functions.join("\n"), prints.join("\n"))
}

fn written(source: &str) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = dir.path().join("program.almd");
    std::fs::write(&file, source).expect("write");
    (dir, file)
}

fn wrong_verdicts(rows: &[Row]) -> Vec<String> {
    let mut wrong = Vec::new();
    for row in rows {
        let source = program(std::slice::from_ref(row));
        let (_dir, file) = written(&source);
        let out = almide(&["check"], &file);
        let said = text(&out);
        assert!(matches!(out.status.code(), Some(0 | 1)) && !said.contains("internal compiler error"), "{said}\n{source}");
        let accepted = out.status.success();
        if accepted != (row.verdict != "refuse") {
            let verdict = if accepted { "accepts" } else { "refuses" };
            wrong.push(format!("seed {} ({}): the checker {verdict} it\n{source}\n{said}", row.seed, row.slip));
        }
    }
    wrong
}

fn judged_batch(batch: &[Row], target: &str, wrong: &mut Vec<String>) {
    let (_dir, file) = written(&program(batch));
    let mut args = vec!["run", "--target", target];
    if target == "wasm" {
        args.push("--allow-incomplete-verification");
    }
    let out = almide(&args, &file);
    if !out.status.success() {
        if let [row] = batch {
            wrong.push(format!("seed {} on {target} does not run:\n{}\n{}", row.seed, text(&out), row.functions));
        } else {
            let (left, right) = batch.split_at(batch.len() / 2);
            judged_batch(left, target, wrong);
            judged_batch(right, target, wrong);
        }
        return;
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    let printed: HashMap<&str, &str> = stdout.lines().filter_map(|l| l.split_once('=')).collect();
    for row in batch {
        let got = printed.get(row.seed.as_str()).copied();
        if got != Some(row.value.as_str()) {
            wrong.push(format!("seed {} on {target}: the model answers {:?}, the program printed {got:?}\n{}", row.seed, row.value, row.functions));
        }
    }
}

fn wrong_values(rows: &[Row], target: &str) -> Vec<String> {
    let mut wrong = Vec::new();
    for batch in rows.chunks(BATCH) {
        judged_batch(batch, target, &mut wrong);
    }
    wrong
}

fn of(rows: &[Row], verdict: &str) -> Vec<Row> {
    rows.iter().filter(|r| r.verdict == verdict).cloned().collect()
}

#[test]
fn the_checker_accepts_exactly_what_the_proved_model_accepts() {
    let rows = table();
    assert!(of(&rows, "refuse").len() > 120);
    assert!(of(&rows, "value").len() > 350);
    for slip in ["pattern-of-another-type", "missing-arm", "dead-arm", "value-of-another-type", "assign-to-let", "propagate-outside-result", "fallible-callback-as-plain", "fallible-callback-to-a-plain-function", "compare-functions", "key-without-equality"] {
        assert!(rows.iter().any(|r| r.slip == slip && r.verdict == "refuse"), "no refused row for {slip}");
    }
    let walls = walls("check");
    let judged: Vec<Row> = rows.into_iter().filter(|r| !walls.contains_key(&r.seed)).collect();
    assert!(judged.len() > 560);
    let wrong = wrong_verdicts(&judged);
    assert!(wrong.is_empty(), "{} program(s) disagree:\n{}", wrong.len(), wrong.join("\n\n"));
}

#[test]
fn an_accepted_program_prints_the_model_value_on_both_targets() {
    let rows = of(&table(), "value");
    let refused = walls("check");
    let mut wrong = Vec::new();
    for target in ["rust", "wasm"] {
        let walls = walls(target);
        let built: Vec<Row> = rows.iter().filter(|r| !walls.contains_key(&r.seed) && !refused.contains_key(&r.seed)).cloned().collect();
        assert!(built.len() > 380);
        wrong.extend(wrong_values(&built, target));
    }
    assert!(wrong.is_empty(), "{} program(s) disagree:\n{}", wrong.len(), wrong.join("\n\n"));
}

#[test]
fn a_program_on_the_wall_list_still_does_not_build() {
    let rows = of(&table(), "value");
    let mut built = Vec::new();
    for target in ["rust", "wasm"] {
        for (seed, issue) in walls(target) {
            let row = rows.iter().find(|r| r.seed == seed).unwrap_or_else(|| panic!("seed {seed} is not an accepted program"));
            let (_dir, file) = written(&program(std::slice::from_ref(row)));
            let mut args = vec!["run", "--target", target];
            if target == "wasm" {
                args.push("--allow-incomplete-verification");
            }
            let out = almide(&args, &file);
            assert!(out.stdout.is_empty() || out.status.success(), "seed {seed} on {target} ran and failed: {}", text(&out));
            if out.status.success() {
                built.push(format!("{seed}\t{target}\t{issue}"));
            }
        }
    }
    assert!(built.is_empty(), "these build now; delete their rows from proofs/whole-programs-walls.tsv:\n{}", built.join("\n"));
}

#[test]
fn a_program_on_the_checker_list_is_still_judged_wrong() {
    let rows = table();
    let agreed: Vec<String> = walls("check")
        .into_iter()
        .filter(|(seed, _)| {
            let row = rows.iter().find(|r| r.seed == *seed).unwrap_or_else(|| panic!("no seed {seed}"));
            wrong_verdicts(std::slice::from_ref(row)).is_empty()
        })
        .map(|(seed, issue)| format!("{seed}\tcheck\t{issue}"))
        .collect();
    assert!(agreed.is_empty(), "the checker is right on these now; delete their rows from proofs/whole-programs-walls.tsv:\n{}", agreed.join("\n"));
}

#[test]
fn a_program_the_model_aborts_exits_1_on_both_targets() {
    for row in of(&table(), "abort") {
        let (_dir, file) = written(&program(std::slice::from_ref(&row)));
        for target in ["rust", "wasm"] {
            let out = almide(&["run", "--target", target, "--allow-incomplete-verification"], &file);
            assert_eq!(out.status.code(), Some(1), "seed {} on {target}: {}", row.seed, text(&out));
        }
    }
}

#[test]
fn a_changed_row_is_reported() {
    let rows = table();
    let mut verdicts = vec![of(&rows, "value")[0].clone(), of(&rows, "refuse")[0].clone()];
    verdicts[0].verdict = "refuse".into();
    verdicts[1].verdict = "value".into();
    assert_eq!(wrong_verdicts(&verdicts).len(), 2);
    let mut values: Vec<Row> = of(&rows, "value").into_iter().filter(|r| r.seed.len() == 1).take(3).collect();
    values[1].value.push('?');
    for target in ["rust", "wasm"] {
        assert_eq!(wrong_values(&values, target).len(), 1);
    }
}

fn check(source: &str) -> String {
    let (_dir, file) = written(source);
    text(&almide(&["check"], &file))
}

#[test]
fn a_grown_argument_leaves_the_parameter_to_the_later_ones() {
    for (body, seed, expected) in [
        ("fn f(n: Int, k: String, m: Map[String, Int]) -> String = if n < 1 then \"${m} ${k}\" else f(n - 1, k + \"a\", map.set(m, k, n))", "\"b\", [:]", "[\"b\": 3, \"ba\": 2, \"baa\": 1] baaa"),
        ("fn f(n: Int, j: String, k: String) -> String = if n < 1 then \"${j} ${k}\" else f(n - 1, j + k, k + j)", "\"x\", \"b\"", "xbbxbxxb bxxbxbbx"),
        ("fn f(n: Int, k: List[Int], j: Int) -> String = if n < 1 then \"${k} ${j}\" else f(n - 1, k + [list.len(k)], j + list.len(k))", "[1], 0", "[1, 1, 2, 3] 6"),
        ("fn f(n: Int, k: List[Int], j: Int) -> String = if n < 1 then \"${k} ${j}\" else f(n - 1, [j] + k, j + list.len(k))", "[1], 0", "[3, 1, 0, 1] 6"),
    ] {
        let (_dir, file) = written(&format!("{body}\neffect fn main() -> Unit = println(f(3, {seed}))\n"));
        for target in ["rust", "wasm"] {
            let out = almide(&["run", "--target", target, "--allow-incomplete-verification"], &file);
            assert_eq!(String::from_utf8_lossy(&out.stdout).trim_end(), expected, "{target}: {}\n{body}", text(&out));
        }
    }
}

#[test]
fn a_record_written_in_place_is_matched_and_unwrapped() {
    let types = "type T = | L | N(Int, T)\ntype R = { a: T, b: Bool }\ntype Box = { r: R }\ntype O = { a: Option[Int], b: (Int) -> Int }\n";
    for (body, expected) in [
        ("match R { a: N(1, N(7, L)), b: true } { R { a: N(_, t), b: _ } => match t { N(x, _) => x, L => 0 }, _ => 9 }", "7"),
        ("match R { a: N(1, N(7, L)), b: true } { R { a: N(_, t), b: _ } => match t { N(7, _) => 3, N(x, _) => x, L => 0 }, _ => 9 }", "3"),
        ("match Box { r: R { a: N(1, N(8, L)), b: true } } { Box { r: R { a: N(_, t), .. } } => match t { N(x, _) => x, L => 0 }, _ => 9 }", "8"),
        ("match some(R { a: N(1, N(7, L)), b: true }) { some(R { a: N(_, t), .. }) => match t { N(x, _) => x, L => 0 }, _ => 9 }", "7"),
        ("(O { a: { let t: Option[Int] = none; t }, b: (k: Int) => k }).a ?? ((k: Int) => k + 1)(4)", "5"),
    ] {
        let (_dir, file) = written(&format!("{types}fn f() -> Int = {body}\neffect fn main() -> Unit = println(\"${{f()}}\")\n"));
        for target in ["rust", "wasm"] {
            let out = almide(&["run", "--target", target, "--allow-incomplete-verification"], &file);
            assert_eq!(String::from_utf8_lossy(&out.stdout).trim_end(), expected, "{target}: {}\n{body}", text(&out));
        }
    }
}

#[test]
fn both_targets_build_deep_calls_and_a_map_type_named_by_a_function_type() {
    let pick = "fn pick[A](a: A, b: List[Int], c: (A) -> List[Int], d: List[Int]) -> A = a\n";
    let mut deep = "[1, 2]".to_string();
    for _ in 0..5 {
        deep = format!("pick({deep}, [3] + [4], (x: List[Int]) => [5], [6] + [7])");
    }
    let mut late = "[8] + [9]".to_string();
    for _ in 0..5 {
        late = format!("pick([1] + [2], [3] + [4], (x: List[Int]) => [5], {late})");
    }
    for (source, expected) in [
        (format!("{pick}effect fn main() -> Unit = println(\"${{{deep}}} ${{{late}}}\")\n"), "[1, 2] [1, 2]"),
        (
            "fn f[A](x: A) -> Int = {\n  let g: (Map[A, Bool]) -> Int = (m: Map[A, Bool]) => map.len(m) + 2\n  g([:])\n}\neffect fn main() -> Unit = println(\"${f((x: Int) => x)}\")\n".to_string(),
            "2",
        ),
    ] {
        let (_dir, file) = written(&source);
        for target in ["rust", "wasm"] {
            let out = almide(&["run", "--target", target, "--allow-incomplete-verification"], &file);
            assert_eq!(String::from_utf8_lossy(&out.stdout).trim_end(), expected, "{target}: {}\n{source}", text(&out));
        }
    }
}

#[test]
fn an_inner_var_leaves_the_outer_name_unassignable() {
    let inner = "let r = { var x = 5; x = x + 1; x }";
    for body in [
        format!("fn f(n: Int) -> Int = {{ let x = n; {inner}; x = x + r; x }}"),
        format!("fn f(x: Int) -> Int = {{ {inner}; x = x + r; x }}"),
        format!("fn f(n: Int) -> Int = match n {{ x => {{ {inner}; x = x + r; x }} }}"),
        "fn f(n: Int) -> Int = { let x = n; if n > 0 then { var x = 5; x = x + 1 } else (); x = 100; x }".to_string(),
        "fn f(n: Int) -> Int = { let r = { var x = n; x = x + 1; x }; match r { x => { x = x + 10; x } } }".to_string(),
        "fn f(xs: List[Int]) -> Int = { let n = { var xs: List[Int] = []; list.push(xs, 1); list.len(xs) }; list.push(xs, n); list.len(xs) }".to_string(),
        "fn f(n: Int) -> Int = { var x = n; let r = { let x = 5; x = 6; x }; x + r }".to_string(),
    ] {
        let said = check(&format!("{body}\nfn main() -> Unit = ()\n"));
        assert!(said.contains("error["), "{body}\n{said}");
    }
}

#[test]
fn an_outer_var_is_assignable_again_after_an_inner_name() {
    for body in [
        "fn f(n: Int) -> Int = { var x = n; let r = { let x = 5; x }; x = x + r; x }",
        "fn f(n: Int) -> Int = { var x = n; let r = { var x = 5; x = 6; x }; x = x + r; x }",
        "fn f(n: Int) -> Int = { var x = n; let r = match n { x => x + 1 }; x = x + r; x }",
        "fn f(n: Int) -> Int = { var x = n; for x in [1, 2] { println(\"${x}\") }; x = x + 1; x }",
        "fn f(n: Int) -> Int = { let x = n; var x = x + 1; x = x + 1; x }",
    ] {
        let effect = if body.contains("println") { "effect " } else { "" };
        let said = check(&format!("{effect}{body}\nfn main() -> Unit = ()\n"));
        assert!(!said.contains("error["), "{body}\n{said}");
    }
}
