use std::process::Command;
use std::time::{Duration, Instant};

const SOURCE: &str = r#"effect fn main() -> Unit = {
  println("${list.unique([3, 1, 3, 2, 1])} ${list.unique(["b", "a", "b"])} ${list.unique([true, false, true])}")
  let z = 0.0
  let nan = z / z
  println("${list.unique([0.0, -0.0, 1.5, 1.5])} ${list.len(list.unique([nan, nan]))}")
  println("${list.unique([(1, "p"), (2, "q"), (1, "p")])} ${list.unique([[1], [2], [1]])}")
  println("${list.unique_by([1, 2, 3, 4, 5, 6], (x) => x % 3)} ${list.unique_by(["aa", "b", "cc", "d"], (s) => string.len(s))}")
  let s = "sh" + "ared"
  let xs = [s, "x", s, "y"]
  let u = list.unique(xs)
  println("${u} ${xs} ${list.unique(list.range(0, 40) |> list.map((i) => i % 17))}")
  let big = list.range(0, 300000) |> list.map((i) => i % 200000)
  let bu = list.unique(big)
  let bb = list.unique_by(big, (x) => x % 150000)
  let bs = list.range(0, 100000) |> list.map((i) => "k${i % 70000}")
  println("${list.len(bu)} ${list.len(bb)} ${list.first(bu) ?? -1} ${list.last(bu) ?? -1} ${list.len(list.unique(bs))}")
}
"#;

const EXPECTED: &str = r#"[3, 1, 2] ["b", "a"] [true, false]
[0, 1.5] 2
[(1, "p"), (2, "q")] [[1], [2]]
[1, 2, 3] ["aa", "b"]
["shared", "x", "y"] ["shared", "x", "shared", "y"] [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16]
200000 150000 0 199999 70000
"#;

#[test]
fn list_unique_is_linear_on_wasm_and_keeps_its_answers() {
    let dir = tempfile::tempdir().expect("scratch");
    let file = dir.path().join("unique.almd");
    std::fs::write(&file, SOURCE).expect("source");
    let native = Command::new(env!("CARGO_BIN_EXE_almide")).arg("run").arg(&file).output().expect("native run");
    assert!(native.status.success(), "{}", String::from_utf8_lossy(&native.stderr));
    assert_eq!(String::from_utf8_lossy(&native.stdout), EXPECTED, "native");
    let run_wasm = |f: &std::path::Path, alloc_count: bool| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_almide"));
        cmd.arg("run").arg(f).args(["--target", "wasm"]);
        if alloc_count {
            cmd.env("ALMIDE_WASM_ALLOC_COUNT", "1");
        }
        let out = cmd.output().expect("wasm run");
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        out
    };
    let run = run_wasm(&file, true);
    assert_eq!(String::from_utf8_lossy(&run.stdout), EXPECTED, "wasm");
    let counts = String::from_utf8_lossy(&run.stderr);
    assert!(counts.contains("live=0"), "wasm must free everything: {counts}");
    let quarter = dir.path().join("unique_quarter.almd");
    std::fs::write(&quarter, quarter_source()).expect("quarter source");
    run_wasm(&file, false);
    run_wasm(&quarter, false);
    let time = |f: &std::path::Path| {
        let t = Instant::now();
        run_wasm(f, false);
        t.elapsed()
    };
    let (mut full, mut small) = (Duration::MAX, Duration::MAX);
    for _ in 0..3 {
        small = small.min(time(&quarter));
        full = full.min(time(&file));
    }
    assert!(
        full < small * 8,
        "wasm list.unique / unique_by at 300,000 elements took {full:?} against {small:?} at a quarter of the size — quadratic again?"
    );
}

fn quarter_source() -> String {
    SOURCE
        .replace("300000", "75000")
        .replace("200000", "50000")
        .replace("150000", "37500")
        .replace("100000", "25000")
        .replace("70000", "17500")
}
