use std::process::Command;

fn almide() -> &'static str {
    env!("CARGO_BIN_EXE_almide")
}

fn check(dir: &std::path::Path, source: &str) -> String {
    let file = dir.join("reimpl.almd");
    std::fs::write(&file, source).expect("write fixture");
    let out = Command::new(almide())
        .arg("check")
        .arg(&file)
        .output()
        .expect("run almide check");
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

fn suggested_fn(output: &str) -> Option<String> {
    let line = output
        .lines()
        .find(|l| l.contains("has the same signature as stdlib"))?;
    let start = line.find('`')? + 1;
    let rest = &line[start..];
    let end = rest.find('`')?;
    Some(rest[..end].to_string())
}

const CASES: &[(&str, &str)] = &[
    (
        "fn atan(x: Float) -> Float = x\neffect fn main() -> Unit = {\n  println(float.to_string(atan(1.0)))\n}",
        "math.atan",
    ),
    (
        "fn window(xs: List[Int], size: Int) -> List[List[Int]] = [xs]\neffect fn main() -> Unit = {\n  println(\"ok\")\n}",
        "list.window",
    ),
];

#[test]
fn e015_names_the_closest_stdlib_fn() {
    let dir = std::env::temp_dir().join("almide-e015-best-match");
    std::fs::create_dir_all(&dir).expect("create scratch dir");
    for (source, expected) in CASES {
        let output = check(&dir, source);
        let got = suggested_fn(&output).unwrap_or_else(|| {
            panic!("no E015 warning for:\n{source}\n--- output ---\n{output}")
        });
        assert_eq!(
            &got, expected,
            "E015 named the wrong stdlib fn for:\n{source}"
        );
    }
}

#[test]
fn e015_suggestion_is_stable_across_runs() {
    let dir = std::env::temp_dir().join("almide-e015-stable");
    std::fs::create_dir_all(&dir).expect("create scratch dir");
    for (source, _) in CASES {
        let first = check(&dir, source);
        for run in 1..6 {
            let again = check(&dir, source);
            assert_eq!(
                suggested_fn(&first),
                suggested_fn(&again),
                "E015 suggestion changed on run {run} for:\n{source}"
            );
        }
    }
}

#[test]
fn e015_does_not_recommend_host_calls_or_near_names() {
    let dir = tempfile::tempdir().unwrap();
    for source in [
        "fn optional(s: String) -> Option[String] = if s == \"\" then none else some(s)",
        "fn option(s: String) -> Option[String] = if s == \"\" then none else some(s)",
        "fn get(s: String) -> Option[String] = some(s)",
        "fn trims(s: String) -> String = s",
        "fn read_text(path: String) -> Result[String, String] = ok(path)",
    ] {
        let output = check(dir.path(), source);
        assert!(!output.contains("E015"), "{source}\n{output}");
    }
}

#[test]
fn e015_states_its_evidence_without_a_replacement_edit() {
    let dir = tempfile::tempdir().unwrap();
    let output = check(dir.path(), CASES[0].0);
    assert!(output.contains("equivalent behaviour is not established"), "{output}");
    assert!(!output.contains("try:"), "{output}");
}

#[test]
fn ide_outline_recognizes_bundled_args_module() {
    let output = Command::new(almide()).args(["query", "outline", "@stdlib/args", "--json"])
        .output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let env: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let outline = if env["result"].get("decls").is_some() { &env["result"]["decls"] } else { &env["result"] };
    assert!(outline["functions"].as_array().unwrap().iter().any(|f| f["name"] == "option"));
}
