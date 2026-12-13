use std::process::Command;

fn almide_bin() -> String {
    std::env::var("ALMIDE_BIN").unwrap_or_else(|_| env!("CARGO_BIN_EXE_almide").to_string())
}

fn almide_test(name: &str, source: &str, extra: &[&str]) -> (i32, String) {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("almide.toml"), "[package]\nname = \"z\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = [\"IO.stdout\"]\n").expect("manifest");
    std::fs::write(dir.path().join(name), source).expect("write fixture");
    let out = Command::new(almide_bin())
        .arg("test")
        .arg(name)
        .args(extra)
        .current_dir(dir.path())
        .output()
        .expect("spawn almide");
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    (out.status.code().unwrap_or(-1), text)
}

const LANES: [(&str, &str, &[&str]); 3] = [
    ("default", "", &[]),
    ("wasm", "", &["--target", "wasm"]),
    ("native", "// wasm:skip\n", &[]),
];

const EXIT_ZERO_FIRST: &str = "import process\n\n\
test \"a: exits zero midway\" {\n  process.exit(0)\n}\n\n\
test \"b: plainly fails\" {\n  assert_eq(1, 2)\n}\n";

const EXIT_ZERO_LAST: &str = "import process\n\n\
test \"a passes\" {\n  assert_eq(1, 1)\n}\n\n\
test \"b exits zero\" {\n  process.exit(0)\n}\n";

#[test]
fn process_exit_zero_inside_a_test_fails_the_file_on_every_lane() {
    for (lane, prefix, extra) in LANES {
        for (case, body, unfinished) in [
            ("first", EXIT_ZERO_FIRST, "a: exits zero midway"),
            ("last", EXIT_ZERO_LAST, "b exits zero"),
        ] {
            let src = format!("{prefix}{body}");
            let (code, out) = almide_test(&format!("exit0_{case}_test.almd"), &src, extra);
            assert_ne!(code, 0, "[{lane}/{case}] an exit(0) mid-run must not pass the file:\n{out}");
            assert!(!out.contains("All 1 test file(s) passed"), "[{lane}/{case}]\n{out}");
            assert!(out.contains(unfinished), "[{lane}/{case}] the report names `{unfinished}`:\n{out}");
        }
    }
}

#[test]
fn a_file_that_runs_to_its_end_still_passes() {
    let src = "test \"a passes\" {\n  assert_eq(1, 1)\n}\n\ntest \"b passes\" {\n  assert_eq(2, 2)\n}\n";
    for (lane, prefix, extra) in LANES {
        let (code, out) = almide_test("plain_test.almd", &format!("{prefix}{src}"), extra);
        assert_eq!(code, 0, "[{lane}]\n{out}");
        assert!(out.contains("2 tests in 1 file"), "[{lane}]\n{out}");
    }
}

const NAMED: &str = "test \"record with secret fails\" {\n  assert_eq(1, 2)\n}\n\n\
test \"other passes\" {\n  assert_eq(1, 1)\n}\n\n\
test \"値を取る旗に値が無ければ断る\" {\n  assert_eq(3, 3)\n}\n";

#[test]
fn run_selects_a_test_by_its_own_name_on_every_lane() {
    for (lane, prefix, extra) in LANES {
        let src = format!("{prefix}{NAMED}");
        let with = |pattern: &str| {
            let args: Vec<&str> = ["--run", pattern].into_iter().chain(extra.iter().copied()).collect();
            almide_test("named_test.almd", &src, &args)
        };
        let (code, out) = with("record with secret");
        assert_eq!(code, 1, "[{lane}] the selected test fails:\n{out}");
        assert!(out.contains("record with secret fails"), "[{lane}]\n{out}");
        let (code, out) = with("値が無ければ");
        assert_eq!(code, 0, "[{lane}]\n{out}");
        assert!(out.contains("1 test in 1 file (2 filtered out)"), "[{lane}]\n{out}");
        let (code, out) = with("zzz-nomatch");
        assert_eq!(code, 5, "[{lane}] a pattern selecting nothing is not a pass:\n{out}");
        assert!(out.contains("matched no test"), "[{lane}]\n{out}");
    }
}

#[test]
fn json_selects_by_the_source_name() {
    let (code, out) = almide_test("named_test.almd", NAMED, &["--json", "--run", "値が無ければ"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("\"tests\":1"), "{out}");
    assert!(out.contains("\"filtered_out\":2"), "{out}");
}
