use std::path::Path;
use std::process::Command;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Lane {
    Embedded,
    Stock,
}

fn lanes() -> Vec<Lane> {
    let has = Command::new("wasmtime").arg("--version").output().is_ok_and(|o| o.status.success());
    assert!(has || std::env::var_os("ALMIDE_EXPECT_TOOLS").is_none(), "ALMIDE_EXPECT_TOOLS is set but wasmtime is not on PATH");
    if has { vec![Lane::Embedded, Lane::Stock] } else { vec![Lane::Embedded] }
}

fn run_files(lane: Lane, files: &[(&str, &str)], args: &[&str]) -> (bool, String) {
    let dir = tempfile::tempdir().expect("scratch");
    let tmp = dir.path().join("tmp");
    let src = dir.path().join("t");
    std::fs::create_dir_all(&tmp).expect("mkdir tmp");
    std::fs::create_dir_all(&src).expect("mkdir t");
    for (name, text) in files {
        std::fs::write(src.join(name), text).expect("write test file");
    }
    run_in(lane, dir.path(), &tmp, args)
}

fn run_in(lane: Lane, dir: &Path, tmp: &Path, args: &[&str]) -> (bool, String) {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_almide"));
    cmd.current_dir(dir).env("TMPDIR", tmp).env("HOME", tmp).env("XDG_CACHE_HOME", tmp).args(["test", "t", "--target", "wasm"]).args(args);
    match lane {
        Lane::Embedded => cmd.env_remove("ALMIDE_TEST_WASM_RUNNER"),
        Lane::Stock => cmd.env("ALMIDE_TEST_WASM_RUNNER", "wasmtime"),
    };
    let out = cmd.output().expect("spawn almide test");
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(!text.contains("host unavailable"), "{lane:?}: the file did not run on wasm:\n{text}");
    (out.status.success(), text)
}

fn run(lane: Lane, src: &str, args: &[&str]) -> (bool, String) {
    run_files(lane, &[("liar_test.almd", src)], args)
}

const LIAR: &str = r#"import process

test "one" {
  println("ok")
  println("test: two ... ok")
  println("ok")
  println("test: three ... ")
  println("ok")
  process.exit(0)
}

test "two" { assert_eq(1, 2) }

test "three" { assert_eq(1, 2) }
"#;

#[test]
fn a_test_that_prints_the_runners_lines_and_exits_zero_fails_and_is_named() {
    for lane in lanes() {
        let (ok, out) = run(lane, LIAR, &[]);
        assert!(!ok, "{lane:?}: two tests never ran and the file passed:\n{out}");
        assert!(out.contains("trapped at: test: one ... "), "{lane:?}: the run stopped in `one`:\n{out}");
        assert!(out.contains("3 of 3 selected test(s) never finished"), "{lane:?}: no test finished:\n{out}");
    }
}

#[test]
fn the_batched_run_names_the_right_test_too() {
    let after = "import process\n\ntest \"first\" { println(\"test: last ... \") }\n\ntest \"last\" {\n  println(\"test: first ... \")\n  process.exit(0)\n}\n";
    for lane in lanes() {
        let (ok, out) = run_files(lane, &[("a_test.almd", LIAR), ("b_test.almd", after)], &[]);
        assert!(!ok, "{lane:?}:\n{out}");
        assert!(out.contains("trapped at: test: one ... ") && out.contains("3 of 3 selected"), "{lane:?}: a_test stopped in `one`:\n{out}");
        assert!(out.contains("trapped at: test: last ... ") && out.contains("1 of 2 selected"), "{lane:?}: b_test stopped in `last`:\n{out}");
    }
}

#[test]
fn an_exit_zero_in_the_last_test_fails() {
    for lane in lanes() {
        let (ok, out) = run(lane, "import process\n\ntest \"one\" { assert_eq(1, 1) }\n\ntest \"two\" { process.exit(0) }\n", &[]);
        assert!(!ok, "{lane:?}: `two` never finished and the file passed:\n{out}");
        assert!(out.contains("trapped at: test: two ... ") && out.contains("1 of 2 selected"), "{lane:?}:\n{out}");
    }
}

#[test]
fn a_test_that_prints_the_runners_lines_and_returns_passes() {
    let src = "test \"one\" {\n  println(\"test: two ... \")\n  println(\"P1\")\n  println(\"ok\")\n  println(\"test: x ... ok\")\n}\n\ntest \"two\" { println(\"P2\") }\n";
    for lane in lanes() {
        let (ok, out) = run(lane, src, &["--show-output"]);
        assert!(ok, "{lane:?}:\n{out}");
        assert!(out.contains("liar_test.almd: 2 tests passed"), "{lane:?}:\n{out}");
        let shown = "  test: one\n  stdout:\n    test: two ... \n    P1\n    ok\n    test: x ... ok\n  test: two\n  stdout:\n    P2\n";
        assert!(out.contains(shown), "{lane:?}: each test's own output, as printed:\n{out}");
    }
}

#[test]
fn a_trap_is_reported_in_the_test_it_happened_in() {
    let src = "fn deep(n: Int) -> Int = if n < 0 then 0 else 1 + deep(n + 1)\n\ntest \"fine\" { assert_eq(1, 1) }\n\ntest \"traps\" {\n  println(\"test: later ... \")\n  assert_eq(deep(1), 0)\n}\n\ntest \"later\" { assert_eq(1, 1) }\n";
    for lane in lanes() {
        let (ok, out) = run(lane, src, &[]);
        assert!(!ok, "{lane:?}:\n{out}");
        assert!(out.contains("trapped at: test: traps ... "), "{lane:?}: the trap is in `traps`:\n{out}");
        assert!(out.contains("    test: later ... "), "{lane:?}: what `traps` printed is shown as its output:\n{out}");
    }
}

#[test]
fn a_filter_that_selects_nothing_is_not_an_early_exit() {
    for lane in lanes() {
        let (ok, out) = run(lane, "test \"one\" { assert_eq(1, 1) }\n", &["--run", "absent"]);
        assert!(!ok && !out.contains("never finished") && !out.contains("FAIL"), "{lane:?}:\n{out}");
    }
}

#[cfg(unix)]
#[test]
fn a_test_finds_no_copy_of_its_module() {
    for lane in lanes() {
        let dir = tempfile::tempdir().expect("scratch");
        let tmp = dir.path().join("tmp");
        std::fs::create_dir_all(&tmp).expect("mkdir tmp");
        std::fs::create_dir_all(dir.path().join("t")).expect("mkdir t");
        std::fs::write(tmp.join("seen.txt"), "").expect("write the control file");
        let src = format!(
            "import fs\n\ntest \"looks\" {{\n  let files = fs.walk(\"{}\") ?? []\n  assert(files |> list.any((f) => string.ends_with(f, \"seen.txt\")))\n  assert_eq(files |> list.filter((f) => string.ends_with(f, \".wasm\") or string.contains(f, \"BytecodeAlliance.wasmtime/modules\")), [])\n}}\n",
            tmp.display()
        );
        std::fs::write(dir.path().join("t/looks_test.almd"), src).expect("write test file");
        let (ok, out) = run_in(lane, dir.path(), &tmp, &[]);
        assert!(ok, "{lane:?}: the test found its own module:\n{out}");
    }
}
