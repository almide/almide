#![allow(dead_code)]
use std::process::Command;

include!("wasm_runtime_test_parts/interp_leg.rs");

const SHAPES: &str = include_str!("guard_let_else_leaves_fn/shapes.almd");
const SHAPES_STDOUT: &str = include_str!("guard_let_else_leaves_fn/shapes.stdout");

fn run(extra: &[&str]) -> (Option<i32>, String, String) {
    let dir = tempfile::tempdir().expect("scratch");
    let file = dir.path().join("shapes.almd");
    std::fs::write(&file, SHAPES).expect("source");
    let out = Command::new(env!("CARGO_BIN_EXE_almide")).arg("run").arg(&file).args(extra)
        .current_dir(dir.path()).output().expect("almide run");
    (out.status.code(), String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned())
}

#[test]
fn every_else_shape_leaves_the_fn_on_wasm() {
    let (code, stdout, stderr) = run(&["--target", "wasm"]);
    assert_eq!(code, Some(0), "{stderr}");
    assert_eq!(stdout, SHAPES_STDOUT);
}

#[test]
fn every_else_shape_leaves_the_fn_on_native() {
    let (code, stdout, stderr) = run(&[]);
    assert_eq!(code, Some(0), "{stderr}");
    assert_eq!(stdout, SHAPES_STDOUT);
}

#[test]
fn every_else_shape_leaves_the_fn_in_the_interpreter() {
    match run_interp_capture(SHAPES) {
        InterpLeg::Ran(code, stdout, stderr) => {
            assert_eq!(code, 0, "{stderr}");
            assert_eq!(stdout, SHAPES_STDOUT.trim());
        }
        InterpLeg::Skip(why) => panic!("the interpreter did not run the program: {why}"),
    }
}

fn certified_shapes() -> String {
    let mut replaced = 0;
    let lines: Vec<String> = SHAPES
        .lines()
        .map(|l| match l.trim().strip_prefix("println(show_unit(unit_arm_ok(").and_then(|r| r.strip_suffix(")))")) {
            Some(args) => {
                replaced += 1;
                format!("  unit_arm_ok({args})!\n  println(\"ok\")")
            }
            None => l.to_string(),
        })
        .collect();
    assert_eq!(replaced, 3, "the three unit_arm_ok lines of main");
    lines.join("\n") + "\n"
}

#[test]
fn every_else_shape_renders_on_the_certified_native_render() {
    let dir = tempfile::tempdir().expect("scratch");
    let file = dir.path().join("shapes.almd");
    std::fs::write(&file, certified_shapes()).expect("source");
    for extra in [&[][..], &["--target", "wasm"][..]] {
        let out = Command::new(env!("CARGO_BIN_EXE_almide")).arg("run").arg(&file).args(extra)
            .env("ALMIDE_CERTIFY_OWNERSHIP", "fail").env("ALMIDE_VERBOSE", "1")
            .current_dir(dir.path()).output().expect("almide run");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(0), "{extra:?}: {stderr}");
        assert!(!stderr.contains("walled"), "{extra:?} fell back to the standard codegen: {stderr}");
        assert_eq!(String::from_utf8_lossy(&out.stdout), SHAPES_STDOUT, "{extra:?}");
    }
}
