use std::process::Command;

const WALLS_THE_INCUMBENT: &str = r#"
type T = | A(String) | B

fn make(s: String) -> T = if s == "" then B else A(s)

pub fn f(s: String) -> String = match make(s) { A(x) => x, B => "b" }

test "f returns the payload" {
  assert_eq(f("x"), "x")
}
"#;

const RUNS_ON_THE_LANE: &str = r#"
fn double(n: Int) -> Int = n * 2

test "double doubles" {
  assert_eq(double(21), 42)
}
"#;

fn almide_bin() -> &'static str {
    env!("CARGO_BIN_EXE_almide")
}

fn wasmtime_available() -> bool {
    Command::new("wasmtime").arg("--version").output().is_ok_and(|o| o.status.success())
}

fn test_on_wasm(dir: &std::path::Path, source: &str) -> (Option<i32>, String) {
    let file = dir.join("t_test.almd");
    std::fs::write(&file, source).expect("source");
    let out = Command::new(almide_bin())
        .args(["test", file.to_str().expect("path"), "--target", "wasm"])
        .current_dir(dir)
        .output()
        .expect("run");
    let report =
        String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
    (out.status.code(), report)
}

#[test]
fn the_file_the_incumbent_walls_runs_on_the_structural_leg() {
    if !wasmtime_available() {
        eprintln!("wasmtime unavailable — skipping");
        return;
    }
    let dir = tempfile::tempdir().expect("tempdir");
    let (code, report) = test_on_wasm(dir.path(), WALLS_THE_INCUMBENT);
    assert_eq!(code, Some(0), "the lane must run this file:\n{report}");
    assert!(report.contains("1 tests passed"), "and report its test:\n{report}");
    assert!(
        !report.contains("WALL ") && !report.contains("SKIP"),
        "neither a wall nor a skip — the structural leg rendered it:\n{report}"
    );
}

const WALLS_THE_LEG: &str = r#"
fn later(n: Int) -> Int = todo("later")

test "an unreachable typed hole" {
  let n = 1
  if n > 5 then assert_eq(later(n), 0) else ()
  assert_eq(n, 1)
}
"#;

#[test]
fn a_renderer_wall_is_reported_as_a_wall_not_as_a_plain_skip() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (_, report) = test_on_wasm(dir.path(), WALLS_THE_LEG);
    assert!(
        report.contains("WALL ") && report.contains("tests did not run on wasm"),
        "a renderer wall must be reported under its own greppable verdict — the register's \
         gate reads these lines, and a wall that looked like every other skip is how five \
         files stopped running on wasm unnoticed:\n{report}"
    );
    assert!(
        !report.contains("no verified wasm rendering"),
        "the reason must name the leg that declined, not claim the product has no wasm \
         rendering:\n{report}"
    );
    assert!(
        report.contains("structural leg declined") && !report.contains("incumbent"),
        "and must name the one wasm leg:\n{report}"
    );
}

const TEST_LANE_WALLS: &[(&str, &str)] = &[];

#[test]
fn the_wall_register_lists_exactly_the_specs_that_wall() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let selected: Option<Vec<String>> = (!almide_corpus::full_run()).then(|| {
        almide_corpus::select(lane_test_files(&root.join("spec"), root), "wasm_test_lane_wall", |f| f.clone())
    });
    let report = match &selected {
        None => {
            let out = Command::new(almide_bin())
                .args(["test", "spec/", "--target", "wasm"])
                .current_dir(root)
                .output()
                .expect("run the lane");
            String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr)
        }
        Some(files) => run_lane_per_file(root, files),
    };
    let observed: std::collections::BTreeSet<&str> = report
        .lines()
        .filter_map(|l| l.strip_prefix("WALL "))
        .filter_map(|l| l.split_whitespace().next())
        .collect();
    let registered: std::collections::BTreeSet<&str> = TEST_LANE_WALLS
        .iter()
        .map(|(f, _)| *f)
        .filter(|f| selected.as_ref().is_none_or(|sel| sel.iter().any(|s| s.as_str() == *f)))
        .collect();

    let new: Vec<&&str> = observed.difference(&registered).collect();
    assert!(
        new.is_empty(),
        "these files' tests did not run on wasm and are not in TEST_LANE_WALLS: {new:?}\n\
         Fix the wall, or add a row naming the issue that removes it. A `// wasm:skip` is NOT \
         the place — that says wasm CANNOT run the file, and its ledger refuses subset debt \
         (#812)."
    );
    let stale: Vec<&&str> = registered.difference(&observed).collect();
    assert!(
        stale.is_empty(),
        "TEST_LANE_WALLS lists files that now run on wasm: {stale:?}\nDelete the row — the \
         register only shrinks."
    );

    for (f, issue) in TEST_LANE_WALLS {
        assert!(root.join(f).exists(), "the register names a file that does not exist: {f}");
        assert!(!issue.is_empty(), "{f}: a row must name the issue that removes it");
        assert!(
            !std::fs::read_to_string(root.join(f))
                .unwrap_or_default()
                .lines()
                .any(|l| l.trim_start().starts_with("// wasm:skip")),
            "{f} is registered as subset debt AND carries a platform-limit marker — it must \
             be one or the other (#812)"
        );
    }
}

fn lane_test_files(dir: &std::path::Path, root: &std::path::Path) -> Vec<String> {
    fn walk(dir: &std::path::Path, root: &std::path::Path, out: &mut Vec<String>) {
        let name = dir.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if name.starts_with('.') || name == "target" || name == "node_modules" {
            return;
        }
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        for e in entries.flatten() {
            let p = e.path();
            let link = e.file_type().is_ok_and(|t| t.is_symlink());
            if p.is_dir() {
                if !link && !p.join(".almideignore").is_file() {
                    walk(&p, root, out);
                }
            } else if p.extension().is_some_and(|x| x == "almd") {
                let text = std::fs::read_to_string(&p).unwrap_or_default();
                if text.contains("\ntest ") || text.starts_with("test ") {
                    out.push(p.strip_prefix(root).expect("under root").to_string_lossy().into_owned());
                }
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, root, &mut out);
    out.sort();
    out
}

fn run_lane_per_file(root: &std::path::Path, files: &[String]) -> String {
    let workers = std::thread::available_parallelism().map_or(4, |n| n.get()).min(8);
    let chunk = files.len().div_ceil(workers).max(1);
    std::thread::scope(|s| {
        let handles: Vec<_> = files
            .chunks(chunk)
            .map(|part| {
                s.spawn(move || {
                    part.iter()
                        .map(|f| {
                            let out = Command::new(almide_bin())
                                .args(["test", f.as_str(), "--target", "wasm"])
                                .current_dir(root)
                                .output()
                                .expect("run the lane");
                            String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr)
                        })
                        .collect::<String>()
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().expect("lane worker")).collect()
    })
}

#[test]
fn the_same_file_with_a_declared_skip_is_a_skip() {
    let dir = tempfile::tempdir().expect("tempdir");
    let declared = format!("// wasm:skip — pinned by tests/wasm_test_lane_wall_test.rs\n{WALLS_THE_INCUMBENT}");
    let (code, report) = test_on_wasm(dir.path(), &declared);
    assert!(
        report.contains("SKIP") && report.contains("wasm:skip"),
        "the declared skip must still be reported as a skip:\n{report}"
    );
    assert_eq!(code, Some(5), "a run whose only file was skipped ran nothing:\n{report}");
    std::fs::write(dir.path().join("runs_test.almd"), RUNS_ON_THE_LANE).expect("control");
    let out = Command::new(almide_bin())
        .args(["test", ".", "--target", "wasm"])
        .current_dir(dir.path())
        .output()
        .expect("run");
    let report = String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
    assert_eq!(
        out.status.code(),
        Some(0),
        "a skip the author DECLARED, with its reason in the file, stays benign beside a test that ran:\n{report}"
    );
    assert!(report.contains("1 skipped: 1 declared"), "the summary names the kind of skip:\n{report}");
}

#[test]
fn a_file_whose_tests_run_on_the_lane_still_passes() {
    if !wasmtime_available() {
        eprintln!("wasmtime unavailable — skipping");
        return;
    }
    let dir = tempfile::tempdir().expect("tempdir");
    let (code, report) = test_on_wasm(dir.path(), RUNS_ON_THE_LANE);
    assert_eq!(code, Some(0), "an ordinary passing file must still pass:\n{report}");
    assert!(report.contains("1 tests passed"), "and must report its test:\n{report}");
}

#[test]
fn the_build_lane_renders_the_file_the_test_lane_walls() {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = dir.path().join("t_test.almd");
    std::fs::write(&file, WALLS_THE_INCUMBENT).expect("source");
    let out = Command::new(almide_bin())
        .args([
            "build",
            file.to_str().expect("path"),
            "--target",
            "wasm",
            "-o",
            dir.path().join("m.wasm").to_str().expect("path"),
        ])
        .output()
        .expect("build");
    let report =
        String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "the build lane must render this file:\n{report}");
    assert!(
        report.contains("structural leg") && report.contains("trusted, certificate pending"),
        "and must render it on the structural leg — that is the leg the test lane never \
         asks (#2179) — under that leg's own trust label (#2184):\n{report}"
    );
}
