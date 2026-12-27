use std::process::{Command, Output};

const MARK: &str = "note[E143]: this fan runs its elements one at a time";

fn check(source: &str, args: &[&str]) -> Output {
    let dir = tempfile::tempdir().expect("scratch");
    std::fs::write(dir.path().join("main.almd"), source).expect("source");
    Command::new(env!("CARGO_BIN_EXE_almide")).arg("check").args(args).arg("main.almd").current_dir(dir.path()).output().expect("almide")
}

fn said(source: &str) -> String {
    let out = check(source, &[]);
    let err = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "{err}");
    err
}

fn notes(source: &str, reason: &str) {
    let err = said(source);
    assert_eq!(err.matches(MARK).count(), 1, "{source}\n{err}");
    assert!(err.contains(reason), "{source}\n{err}");
    for word in ["Send", "Sync", "thread", "lifetime", "async"] {
        assert!(!err.contains(word), "`{word}` in {err}");
    }
}

fn is_silent(source: &str) {
    let err = said(source);
    assert!(!err.contains("E143"), "{source}\n{err}");
}

const SAVES: &str = "import env\nimport fs\n\neffect fn save(n: Int) -> Result[Int, String] = {\n  fs.write_text(\"out-${n}\", \"x\")!\n  ok(n)\n}\n\neffect fn sync(n: Int) -> Result[Int, String] = save(n)\n\n";

fn main_with(helpers: &str, body: &str) -> String {
    format!("{helpers}effect fn main() -> Unit = {{\n{body}\n}}\n")
}

#[test]
fn every_form_of_fan_says_why_it_runs_in_order() {
    let why = "`save` writes to the file system (fs.write_text, line 5), and another element could see it";
    notes(&main_with(SAVES, "  println(\"${fan.map([1, 2], (n) => save(n))!}\")\n  env.sleep_ms(0)"), why);
    notes(&main_with(SAVES, "  println(\"${fan.settle([1, 2], (n) => save(n))}\")\n  env.sleep_ms(0)"), why);
    notes(&main_with(SAVES, "  let (a, b) = fan { save(1), save(2) }\n  println(\"${a} ${b}\")\n  env.sleep_ms(0)"), why);
    notes(&main_with(SAVES, "  println(\"${fan.map([1, 2], sync)!}\")\n  env.sleep_ms(0)"), "`sync` reaches `save`, which writes to the file system");
}

#[test]
fn a_function_value_is_named() {
    let waits = "import env\n\n";
    notes("effect fn all(f: (Int) -> Int) -> Unit = println(\"${fan.settle([1, 2], (n) => ok(f(n)))}\")\n\neffect fn main() -> Unit = all((n) => n + 1)!\n", "calls `f`, a function value");
    notes(&main_with(waits, "  let k = 2\n  let bump = (n: Int) => n + k\n  println(\"${fan.settle([1, 2], (n) => {\n    env.sleep_ms(1)\n    ok(list.map([n], bump))\n  })}\")"), "uses `bump`, which holds a function value");
    notes(&main_with("import env\n\ntype Rule = { run: (Int) -> Int }\n\n", "  let r = Rule { run: (n) => n + 1 }\n  println(\"${fan.settle([1, 2], (n) => {\n    env.sleep_ms(1)\n    ok((r.run)(n))\n  })}\")"), "uses `r`, which holds a function value");
}

#[test]
fn a_method_that_writes_is_followed() {
    let source = "import fs\n\nprotocol Keep {\n  effect fn keep(s: Self) -> Result[Unit, String]\n}\ntype Box: Keep = { n: Int }\n\neffect fn Box.keep(b: Box) -> Result[Unit, String] = fs.write_text(\"out\", \"${b.n}\")\n\neffect fn put[T: Keep](t: T) -> Result[Unit, String] = t.keep()\n\neffect fn one(n: Int) -> Result[Unit, String] = put(Box { n: n })\n\n";
    notes(&main_with(source, "  println(\"${fan.map([1, 2], one)!}\")"), "`one` reaches `Box.keep`, which writes to the file system");
}

#[test]
fn a_fan_that_overlaps_is_silent() {
    let waits = "import env\nimport http\n\nfn double(n: Int) -> Int = n * 2\n\n";
    is_silent(&main_with(waits, "  println(\"${fan.map([1, 2], (n) => http.get(\"http://127.0.0.1:1/${n}\"))!}\")\n  env.sleep_ms(double(0))"));
    is_silent(&main_with(waits, "  println(\"${fan.settle([1, 2], (n) => {\n    println(\"${n}\")\n    env.sleep_ms(1)\n    ok(float.from(double(n)) * 1.5)\n  })}\")\n  println(http.get(\"http://127.0.0.1:1/\") ?? \"\")"));
    is_silent(&main_with(waits, "  println(\"${fan.settle([1, 2], (n) => ok(list.map([n], double)))}\")\n  env.sleep_ms(0)\n  println(http.get(\"http://127.0.0.1:1/\") ?? \"\")"));
}

#[test]
fn a_note_fails_nothing() {
    let source = main_with(SAVES, "  println(\"${fan.map([1, 2], sync)!}\")\n  env.sleep_ms(0)");
    let denied = check(&source, &["--deny-warnings"]);
    assert!(denied.status.success(), "{}", String::from_utf8_lossy(&denied.stderr));
    let json = check(&source, &["--json"]);
    assert!(json.status.success());
    let rows: serde_json::Value = serde_json::from_slice(&json.stdout).expect("json");
    let row = &rows["diagnostics"][0];
    assert_eq!((row["level"].as_str(), row["code"].as_str()), (Some("note"), Some("E143")), "{rows}");
}
