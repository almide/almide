#[path = "support/cpu_time.rs"]
mod cpu_time;
use cpu_time::reap_cpu_time;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const SOURCE: &str = r#"import bigint
import env

effect fn main() -> Unit = {
  let args = env.args()
  let n = int.parse(list.last(args) ?? "0") ?? 0
  match list.get(args, list.len(args) - 2) ?? "" {
    "hex" => {
      let b = bigint.parse_radix(string.repeat("f7", n / 2), 16) ?? bigint.from(0)
      let t = bigint.to_string_radix(b, 16)
      println("${string.len(t)} ${string.slice(t, 0, 4)} ${(bigint.parse_radix(t, 16) ?? bigint.from(0)) == b}")
    },
    "bin" => {
      let b = bigint.parse_radix(string.repeat("10", n / 2), 2) ?? bigint.from(0)
      println("${string.len(bigint.to_string_radix(b, 2))} ${bigint.bit_length(b)}")
    },
    "dec" => match bigint.parse(string.repeat("7", n)) {
      ok(b) => println(int.to_string(bigint.bit_length(b))),
      err(e) => println(e),
    },
    "decout" => println(bigint.to_string(bigint.bshl(bigint.from(1), n))),
    "pow" => println(int.to_string(bigint.bit_length(bigint.pow(bigint.from(7), n)))),
    _ => println("usage"),
  }
}
"#;

const LIMIT_TEXT: &str = "integer string conversion exceeds the limit of 4300 digits";

fn expected(mode: &str, n: u64) -> String {
    match mode {
        "hex" => format!("{n} f7f7 true\n"),
        "bin" => format!("{n} {n}\n"),
        "dec" => format!("{LIMIT_TEXT}\n"),
        _ => unreachable!(),
    }
}

fn build(tag: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("almide-bigint-linear-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("mkdir");
    std::fs::write(dir.join("lin.almd"), SOURCE).expect("write");
    for args in [
        &["build", "lin.almd", "-o", "lin"][..],
        &["build", "lin.almd", "--target", "wasm", "-o", "lin.wasm"][..],
    ] {
        let o = Command::new(env!("CARGO_BIN_EXE_almide"))
            .args(args)
            .current_dir(&dir)
            .output()
            .expect("almide");
        assert!(
            o.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&o.stderr)
        );
    }
    dir
}

fn run_within(mut cmd: Command, limit: Duration) -> Option<(Duration, i32, String, String)> {
    let start = Instant::now();
    let mut child = cmd
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn");
    let drain = |mut r: Box<dyn Read + Send>| {
        std::thread::spawn(move || {
            let mut b = Vec::new();
            let _ = r.read_to_end(&mut b);
            String::from_utf8_lossy(&b).into_owned()
        })
    };
    let out = drain(Box::new(child.stdout.take().expect("piped")));
    let err = drain(Box::new(child.stderr.take().expect("piped")));
    let (code, took) = reap_cpu_time(child, start, limit)?;
    Some((took, code, out.join().expect("stdout"), err.join().expect("stderr")))
}

fn native_time(dir: &Path, mode: &str, n: u64) -> Duration {
    let mut cmd = Command::new(dir.join("lin"));
    cmd.args([mode, &n.to_string()]);
    let (took, code, out, err) = run_within(cmd, Duration::from_secs(20))
        .unwrap_or_else(|| panic!("native {mode} {n} ran past 20 s — quadratic again?"));
    assert_eq!(
        (code, out.as_str()),
        (0, expected(mode, n).as_str()),
        "native {mode} {n}: {err}"
    );
    took
}

fn native_pair(dir: &Path, mode: &str, n: u64) -> (Duration, Duration) {
    (0..5).fold((Duration::MAX, Duration::MAX), |(a, b), _| {
        (a.min(native_time(dir, mode, n)), b.min(native_time(dir, mode, 2 * n)))
    })
}

fn has_wasmtime() -> bool {
    let ok = Command::new("wasmtime").arg("--version").output().is_ok();
    if !ok {
        assert!(
            std::env::var_os("ALMIDE_EXPECT_TOOLS").is_none(),
            "ALMIDE_EXPECT_TOOLS: wasmtime is not on PATH"
        );
        eprintln!("skipping the wasm leg: wasmtime is not on PATH");
    }
    ok
}

fn fueled(dir: &Path, mode: &str, n: u64, fuel: u64) -> Option<(i32, String, String)> {
    let o = Command::new("wasmtime")
        .args([
            "run",
            "-W",
            &format!("fuel={fuel}"),
            "lin.wasm",
            mode,
            &n.to_string(),
        ])
        .current_dir(dir)
        .output()
        .expect("wasmtime");
    let err = String::from_utf8_lossy(&o.stderr).into_owned();
    if !o.status.success() && err.contains("fuel") {
        return None;
    }
    Some((
        o.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&o.stdout).into_owned(),
        err,
    ))
}

const FUEL_CAP: u64 = 2_000_000_000;

fn fuel_needed(dir: &Path, mode: &str, n: u64) -> u64 {
    let (code, out, err) = fueled(dir, mode, n, FUEL_CAP).unwrap_or_else(|| {
        panic!("wasm {mode} {n} needs more than {FUEL_CAP} instructions — quadratic again?")
    });
    assert_eq!(
        (code, out.as_str()),
        (0, expected(mode, n).as_str()),
        "wasm {mode} {n}: {err}"
    );
    let (mut lo, mut hi) = (0, FUEL_CAP);
    while hi - lo > hi / 64 {
        let mid = lo + (hi - lo) / 2;
        if fueled(dir, mode, n, mid).is_some() {
            hi = mid
        } else {
            lo = mid
        }
    }
    hi
}

#[test]
fn power_of_two_text_and_the_decimal_refusal_scale_linearly() {
    let dir = build("ratio");
    for mode in ["hex", "bin", "dec"] {
        let (a, b) = native_pair(&dir, mode, 1_000_000);
        let ratio = b.as_secs_f64() / a.as_secs_f64().max(1e-3);
        eprintln!("native {mode}: {b:?} of CPU at 2M digits, {a:?} at 1M (ratio {ratio:.2})");
        assert!(
            ratio < 3.0,
            "native {mode}: 2M digits took {b:?} of CPU, 1M took {a:?} (ratio {ratio:.2}) — quadratic again?"
        );
    }
    if has_wasmtime() {
        for mode in ["hex", "bin", "dec"] {
            let (a, b) = (
                fuel_needed(&dir, mode, 100_000),
                fuel_needed(&dir, mode, 200_000),
            );
            let ratio = b as f64 / a as f64;
            assert!(
                ratio < 2.6,
                "wasm {mode}: {b} instructions at 200k digits, {a} at 100k (ratio {ratio:.2}) — quadratic again?"
            );
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn decimal_print_and_pow_refuse_before_computing() {
    let dir = build("refuse");
    let cases = [
        ("decout", 4_000_000u64, LIMIT_TEXT),
        ("pow", i64::MAX as u64, "pow result too large"),
    ];
    for (mode, n, text) in cases {
        let mut cmd = Command::new(dir.join("lin"));
        cmd.args([mode, &n.to_string()]);
        let (_, code, out, err) = run_within(cmd, Duration::from_secs(20))
            .unwrap_or_else(|| panic!("native {mode} ran past 20 s"));
        assert!(
            code == 1 && out.is_empty() && err.contains(text),
            "native {mode}: exit {code}, {out:.80} / {err:.200}"
        );
        if has_wasmtime() {
            let (code, out, err) = fueled(&dir, mode, n, 200_000_000)
                .unwrap_or_else(|| panic!("wasm {mode} needs more than 200M instructions"));
            assert!(
                code == 1 && out.is_empty() && err.contains(text),
                "wasm {mode}: exit {code}, {out:.80} / {err:.200}"
            );
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}
