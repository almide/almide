use std::process::Command;

use almide_base::json_limits::{JSON_MAX_DEPTH, json_depth_error};

const SOURCE: &str = r#"import json

fn path_of(d: Int) -> value.Path = list.range(0, d) |> list.fold(value.root(), (acc, _i) => value.key(acc, "k"))

fn nest(d: Int) -> Value = list.range(0, d) |> list.fold(value.int(1), (acc, _i) => value.array([acc]))

fn show(r: Result[Value, String]) -> String = match r {
  ok(v) => "ok ${string.len(json.stringify(v))} ${json.parse(json.stringify(v)) |> result.is_ok}",
  err(e) => "err ${e}",
}

effect fn main() -> Unit = {
  let doc = json.parse("{\"a\": [1, 2]}")!
  println(show(value.set_path(doc, path_of(1000), value.int(1))))
  println(show(value.set_path(doc, path_of(1001), value.int(1))))
  println(show(value.set_path(doc, path_of(999), value.array([]))))
  println(show(value.set_path(doc, path_of(1000), value.array([]))))
  println(show(value.set_path(doc, path_of(1000), value.object([]))))
  println(show(value.set_path(doc, value.root(), nest(1000))))
  println(show(value.set_path(doc, value.root(), nest(1001))))
  println(show(value.set_path(doc, path_of(500), nest(500))))
  println(show(value.set_path(doc, path_of(500), nest(501))))
  println(show(value.set_path(doc, path_of(500), value.object([("x", nest(499)), ("y", value.int(2))]))))
  println(show(value.set_path(doc, path_of(500), value.object([("y", value.int(2)), ("x", nest(500))]))))
  println(show(value.set_path(doc, value.index(value.key(value.root(), "a"), 0), value.int(9))))
  println(show(value.set_path(doc, path_of(40000), value.int(1))))
}
"#;

const EXPECTED: &str = "ok 6011 true
err json: nesting deeper than 1000
ok 6006 true
err json: nesting deeper than 1000
err json: nesting deeper than 1000
ok 2001 true
err json: nesting deeper than 1000
ok 4011 true
err json: nesting deeper than 1000
ok 4021 true
err json: nesting deeper than 1000
ok 11 true
err json: nesting deeper than 1000
";

fn write_source() -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().expect("scratch");
    let file = dir.path().join("json_depth.almd");
    std::fs::write(&file, SOURCE).expect("write source");
    (dir, file)
}

fn run(file: &std::path::Path, wasm: bool) -> String {
    let mut c = Command::new(env!("CARGO_BIN_EXE_almide"));
    c.arg("run").arg(file);
    if wasm {
        c.args(["--target", "wasm"]);
    }
    let out = c.output().expect("almide run");
    assert!(out.status.success(), "wasm={wasm}: exit {:?}\n{}", out.status.code(), String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn set_path_refuses_past_the_parse_bound_on_both_legs() {
    let (_dir, file) = write_source();
    for wasm in [false, true] {
        assert_eq!(run(&file, wasm), EXPECTED, "wasm={wasm}: set_path's depth bound moved");
    }
}

const INTERP_SOURCE: &str = r#"import json

fn path_of(d: Int) -> value.Path = list.range(0, d) |> list.fold(value.root(), (acc, _i) => value.key(acc, "k"))

fn show(r: Result[Value, String]) -> String = match r {
  ok(v) => "ok ${json.stringify(v)}",
  err(e) => "err ${e}",
}

effect fn main() -> Unit = {
  let doc = json.parse("{\"a\": [1, 2]}")!
  println(show(value.set_path(doc, path_of(3), value.int(1))))
  println(show(value.set_path(doc, path_of(1001), value.int(1))))
  println(show(value.set_path(doc, path_of(40000), value.int(1))))
  println(show(value.set_path(doc, path_of(999), value.array([value.array([])]))))
  println(show(value.set_path(doc, path_of(1000), value.object([]))))
}
"#;

const INTERP_EXPECTED: &str = r#"ok {"a":[1,2],"k":{"k":{"k":1}}}
err json: nesting deeper than 1000
err json: nesting deeper than 1000
err json: nesting deeper than 1000
err json: nesting deeper than 1000
"#;

#[test]
fn the_interp_oracle_agrees() {
    let dir = tempfile::tempdir().expect("scratch");
    let file = dir.path().join("json_depth_interp.almd");
    std::fs::write(&file, INTERP_SOURCE).expect("write source");
    for wasm in [false, true] {
        assert_eq!(run(&file, wasm), INTERP_EXPECTED, "wasm={wasm}");
    }
    let path = file.to_str().unwrap().to_string();
    let out = std::thread::Builder::new()
        .stack_size(512 << 20)
        .spawn(move || {
            let ir = almide::wasm_leg::lower_to_ir(&path, INTERP_SOURCE).expect("front");
            almide_interp::Interpreter::new(&ir).run_main()
        })
        .unwrap()
        .join()
        .unwrap();
    assert_eq!(out.status, almide_interp::RunStatus::Ok, "interp: {}", out.stderr);
    assert_eq!(out.stdout, INTERP_EXPECTED, "interp: set_path's depth bound moved");
}

#[test]
fn the_self_hosted_bound_is_the_declared_one() {
    assert_eq!(json_depth_error(), format!("json: nesting deeper than {JSON_MAX_DEPTH}"));
    for (file, decl, text) in [
        ("json_parse.almd", "fn __json_max_depth() -> Int = ", "fn __json_depth_error() -> String = "),
    ] {
        let src = std::fs::read_to_string(format!("{}/stdlib/{file}", env!("CARGO_MANIFEST_DIR"))).expect("stdlib source");
        let line = src.lines().find(|l| l.starts_with(decl)).unwrap_or_else(|| panic!("{file}: no `{decl}…` declaration"));
        let lit: usize = line[decl.len()..].trim().parse().expect("a literal bound");
        assert_eq!(lit, JSON_MAX_DEPTH, "{file}'s bound drifted from crates/almide-base/src/json_limits.rs");
        let tline = src.lines().find(|l| l.starts_with(text)).unwrap_or_else(|| panic!("{file}: no `{text}…` declaration"));
        assert_eq!(tline[text.len()..].trim(), format!("{:?}", json_depth_error()), "{file}'s err text drifted from json_depth_error()");
        let second = src
            .lines()
            .filter(|l| !l.trim_start().starts_with("//") && !l.starts_with(decl) && !l.starts_with(text))
            .any(|l| l.contains(&JSON_MAX_DEPTH.to_string()));
        assert!(!second, "{file}: a second literal bound — read the declaring fn");
    }
}

#[test]
fn the_interp_oracle_runs_the_contract_fixture() {
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/spec/wasm_cross/json_set_path_depth_bound.almd");
    let src = std::fs::read_to_string(file).expect("fixture");
    let native = run(std::path::Path::new(file), false);
    let out = std::thread::Builder::new()
        .stack_size(512 << 20)
        .spawn(move || {
            let ir = almide::wasm_leg::lower_to_ir(file, &src).expect("front");
            almide_interp::Interpreter::new(&ir).run_main()
        })
        .unwrap()
        .join()
        .unwrap();
    assert_eq!(out.status, almide_interp::RunStatus::Ok, "interp: {}", out.stderr);
    assert_eq!(out.stdout, native, "interp vs native on the C-433 fixture");
}
