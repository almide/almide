use std::process::Command;

const PROGRAM: &str = r#"fn has_digit(s: String) -> Bool = {
  var out = false
  for c in string.to_list(s) {
    let hit = c >= "0" and c <= "9"
    if hit then { out = true } else ()
  }
  out
}

fn count_above(xs: List[String], floor: String) -> Int = {
  var n = 0
  for x in xs {
    if x > floor then { n = n + 1 } else ()
  }
  n
}

fn classify(xs: List[String]) -> Int = {
  var n = 0
  for x in xs {
    n = n + match x { "a" => 1, "b" => 10, _ => 100 }
  }
  n
}

fn starts_upper(xs: List[String]) -> Int = {
  var n = 0
  for x in xs {
    if string.starts_with(x, "A") then { n = n + 1 } else ()
  }
  n
}

fn keep(lit: String) -> String = {
  var model = ""
  if lit.len() > 0 then { model = lit } else ()
  model
}

fn keep_list(xs: List[Int]) -> List[Int] = {
  var out: List[Int] = []
  if list.len(xs) > 0 then { out = xs } else ()
  out
}

fn first_upper(s: String) -> String = {
  var found = ""
  for c in string.to_list(s) {
    if found == "" and c >= "A" and c <= "Z" then { found = c } else ()
  }
  found
}

effect fn main() -> Unit = {
  println(if has_digit("a1b") then "digit" else "none")
  println(if has_digit("abc") then "digit" else "none")
  println(int.to_string(count_above(["b", "z", "a"], "m")))
  println(int.to_string(classify(["a", "b", "c"])))
  println(int.to_string(starts_upper(["Ab", "cd", "Ax"])))
  println(keep("openai/gpt-4o"))
  println(keep(""))
  println(int.to_string(list.len(keep_list([1, 2, 3]))))
  println(first_upper("abCdE"))
}
"#;

const EXPECTED: &str = "digit\nnone\n1\n111\n2\nopenai/gpt-4o\n\n3\nC";

const LIFTED_PROGRAM: &str = r#"fn kinds_of_literal() -> List[String] = {
  var out: List[String] = []
  for key in ["tools", "context", "agents", "tasks"] {
    let child_kind = if key == "agents" then "agent" else "task"
    out = out + [child_kind]
  }
  out
}

fn kinds_of(keys: List[String]) -> List[String] = {
  var out: List[String] = []
  for key in keys {
    var relation = "uses"
    if key == "context" then { relation = "context" } else ()
    let child_kind = if key == "agents" then "agent" else "task"
    out = out + [child_kind + ":" + relation]
  }
  out
}

effect fn main() -> Unit = {
  println(kinds_of_literal() |> list.join(","))
  println(kinds_of(["tools", "context", "agents"]) |> list.join(","))
}
"#;

const LIFTED_EXPECTED: &str = "task,task,agent,task\ntask:uses,task:context,agent:uses";

fn almide_bin() -> String {
    std::env::var("ALMIDE_BIN").unwrap_or_else(|_| format!("{}/target/release/almide", env!("CARGO_MANIFEST_DIR")))
}

fn fn_body<'a>(rust: &'a str, name: &str) -> &'a str {
    rust.split(&format!("pub fn {name}(")).nth(1).unwrap_or_else(|| panic!("no fn {name}")).split("\n}").next().unwrap()
}

#[test]
fn borrowed_loop_binder_compares_as_str_and_borrowed_param_stores_owned() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("main.almd");
    std::fs::write(&source, PROGRAM).unwrap();
    let bin = almide_bin();

    let emitted = Command::new(&bin).arg("emit").arg(&source).output().unwrap();
    assert!(emitted.status.success(), "{}", String::from_utf8_lossy(&emitted.stderr));
    let rust = String::from_utf8(emitted.stdout).unwrap();
    for name in ["has_digit", "count_above", "classify", "starts_upper"] {
        let body = fn_body(&rust, name);
        assert!(body.contains(".iter()") && !body.contains(".cloned()"), "{name} lost its borrowed binder: {body}");
        assert!(!body.contains(".clone()") && !body.contains(".to_string()") && !body.contains(".to_almide()"), "{name} clones: {body}");
    }
    assert!(fn_body(&rust, "classify").starts_with("xs: &[AlmideString])"), "{}", fn_body(&rust, "classify"));
    assert!(fn_body(&rust, "keep").contains("model = lit.to_almide();"), "{}", fn_body(&rust, "keep"));
    assert!(fn_body(&rust, "keep_list").contains("out = xs.to_list();"), "{}", fn_body(&rust, "keep_list"));

    run_on_every_leg(&bin, &source, EXPECTED);
}

fn run_on_every_leg(bin: &str, source: &std::path::Path, expected: &str) {
    let runs: [(&str, &[&str], &[(&str, &str)]); 3] = [
        ("native", &[], &[]),
        ("native v0", &["--no-verified"], &[("ALMIDE_NO_VERIFIED_OK", "1")]),
        ("wasm", &["--target", "wasm"], &[]),
    ];
    for (label, args, envs) in runs {
        let mut cmd = Command::new(bin);
        cmd.arg("run").arg(source).args(args);
        for (k, v) in envs { cmd.env(k, v); }
        let out = cmd.output().unwrap();
        assert!(out.status.success(), "{label}: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim_end(), expected, "{label}");
    }
}

#[test]
fn borrowed_loop_binder_lifted_into_branch_helper_compares_without_as_str() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("main.almd");
    std::fs::write(&source, LIFTED_PROGRAM).unwrap();
    run_on_every_leg(&almide_bin(), &source, LIFTED_EXPECTED);
}
