#![allow(clippy::approx_constant)]
use std::path::Path;
use std::process::Command;

fn almide_bin() -> String {
    if let Ok(bin) = std::env::var("ALMIDE_BIN") {
        return bin;
    }
    let cargo_bin = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/release/almide");
    if cargo_bin.exists() {
        return cargo_bin.to_str().unwrap().to_string();
    }
    "almide".to_string()
}

fn tools_available() -> bool {
    let bin = almide_bin();
    if Command::new(&bin).arg("--version").output().is_err() {
        return false;
    }
    let has_wasmtime = Command::new("wasmtime").arg("--version").output().is_ok();
    let has_node = Command::new("node").arg("--version").output().is_ok();
    has_wasmtime || has_node
}

fn run_native(source: &str, dir: &Path) -> String {
    let src_path = dir.join("trig.almd");
    std::fs::write(&src_path, source).unwrap();
    let output = Command::new(almide_bin())
        .args(["run", src_path.to_str().unwrap()])
        .output()
        .expect("failed to run almide");
    if !output.status.success() {
        panic!(
            "native compile/run failed:\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    String::from_utf8_lossy(&output.stdout).trim_end().to_string()
}

fn run_wasm(source: &str, dir: &Path) -> String {
    let src_path = dir.join("trig.almd");
    let wasm_path = dir.join("trig.wasm");
    std::fs::write(&src_path, source).unwrap();
    let output = Command::new(almide_bin())
        .args([
            "build",
            src_path.to_str().unwrap(),
            "--target",
            "wasm",
            "-o",
            wasm_path.to_str().unwrap(),
        ])
        .output()
        .expect("failed to build WASM");
    if !output.status.success() {
        panic!(
            "WASM compile failed:\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let wt = Command::new("wasmtime")
        .arg(wasm_path.to_str().unwrap())
        .output();
    let output = match wt {
        Ok(o) if o.status.code() != Some(127) => o,
        _ => {
            let js = format!(
                r#"
const {{ readFileSync }} = require('fs');
const {{ WASI }} = require('wasi');
const wasi = new WASI({{ version: 'preview1', args: [], env: {{}} }});
const buf = readFileSync('{}');
const mod = new WebAssembly.Module(buf);
const inst = new WebAssembly.Instance(mod, wasi.getImportObject());
wasi.start(inst);
"#,
                wasm_path.to_str().unwrap().replace('\\', "/")
            );
            let js_path = dir.join("run.cjs");
            std::fs::write(&js_path, &js).unwrap();
            Command::new("node")
                .arg(js_path.to_str().unwrap())
                .output()
                .expect("failed to run node or wasmtime")
        }
    };
    if !output.status.success() {
        panic!(
            "WASM run failed:\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    String::from_utf8_lossy(&output.stdout).trim_end().to_string()
}

fn lit(x: f64) -> String {
    debug_assert!(x.is_finite());
    let s = format!("{:?}", x);
    if s.contains('.') || s.contains('e') || s.contains('E') || s.contains("inf") || s.contains("NaN") {
        s
    } else {
        format!("{}.0", s)
    }
}

fn build_program(points: &[f64]) -> String {
    let mut body = String::new();
    body.push_str("import math\n");
    body.push_str("fn main() -> Unit = {\n");
    body.push_str("  let pinf = 1.0 / 0.0\n");
    body.push_str("  let ninf = -1.0 / 0.0\n");
    body.push_str("  let nan = 0.0 / 0.0\n");
    body.push_str("  let nzero = -1.0 * 0.0\n");
    for kind in ["sin", "cos", "tan"] {
        for v in ["pinf", "ninf", "nan", "nzero"] {
            body.push_str(&format!(
                "  println(float.to_string(math.{}({})))\n",
                kind, v
            ));
        }
    }
    for &x in points {
        if !x.is_finite() {
            continue;
        }
        let l = lit(x);
        body.push_str(&format!("  let x = {}\n", l));
        body.push_str("  println(float.to_string(math.sin(x)))\n");
        body.push_str("  println(float.to_string(math.cos(x)))\n");
        body.push_str("  println(float.to_string(math.tan(x)))\n");
    }
    body.push_str("}\n");
    body
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
}

fn boundary_points() -> Vec<f64> {
    use std::f64::consts::PI;
    let mut v = vec![
        0.0, 1.0, -1.0, 0.5, -0.5, 2.0, 10.0, 100.0, 1000.0,
        PI / 4.0, PI / 2.0, PI, 1.5 * PI, 2.0 * PI, 3.0 * PI, 100.0 * PI,
        0.6743, 0.6744, 0.6745, -0.6744,
        6.283185307179586, 1.5707963267948966, 3.141592653589793,
        1e6, 1e8, 1e10, 1e12, 1e15, 1e18, 1e100, 1e200, 1e300,
        1e-6, 1e-8, 1e-300, 5e-324, f64::MIN_POSITIVE, 1e-20,
        f64::MAX, -f64::MAX, 4503599627370496.0, 9223372036854775807.0,
        -3054214.5490637687, 917340800458.2274,
        f64::from_bits(0x400921fb000FD5DD),
        3.141592025756836, 3.141592033207416, 3.141592144966125, 3.141592979431152,
    ];
    for k in 0..40i32 {
        let base = (k as f64) * (PI / 2.0);
        v.push(base);
        v.push(base + 1e-9);
        v.push(base - 1e-9);
        v.push(-base);
    }
    v
}

fn random_finite(rng: &mut Rng, n: usize) -> Vec<f64> {
    let mut out = Vec::with_capacity(n);
    while out.len() < n {
        let x = f64::from_bits(rng.next());
        if x.is_finite() {
            out.push(x);
        }
    }
    out
}

fn assert_battery(points: &[f64]) {
    let dir = tempfile::tempdir().unwrap();
    let prog = build_program(points);
    let native = run_native(&prog, dir.path());
    let wasm = run_wasm(&prog, dir.path());
    if native != wasm {
        let nl: Vec<&str> = native.lines().collect();
        let wl: Vec<&str> = wasm.lines().collect();
        let mut first = String::new();
        for i in 0..nl.len().max(wl.len()) {
            let a = nl.get(i).copied().unwrap_or("<missing>");
            let b = wl.get(i).copied().unwrap_or("<missing>");
            if a != b {
                first = format!("\nfirst diff at line {}: native={:?} wasm={:?}", i, a, b);
                break;
            }
        }
        panic!(
            "trig cross-target mismatch ({} native lines, {} wasm lines){}",
            nl.len(),
            wl.len(),
            first
        );
    }
}

#[test]
fn trig_cross_target_boundary() {
    if !tools_available() {
        eprintln!("skipping: almide or wasm runtime unavailable");
        return;
    }
    assert_battery(&boundary_points());
}

#[test]
fn trig_cross_target_random_fuzz() {
    if !tools_available() {
        eprintln!("skipping: almide or wasm runtime unavailable");
        return;
    }
    let mut rng = Rng(0x243F6A8885A308D3);
    let total = 4000;
    let batch = 1000;
    let mut done = 0;
    while done < total {
        let n = batch.min(total - done);
        let pts = random_finite(&mut rng, n);
        assert_battery(&pts);
        done += n;
    }
}

fn expected_decimal(bits: u64) -> String {
    format!("{}", f64::from_bits(bits))
}

#[test]
fn trig_native_matches_libm_published_vectors() {
    if !tools_available() {
        eprintln!("skipping: almide unavailable");
        return;
    }
    let x = f64::from_bits(0x400921fb000FD5DD);
    let want_sin = expected_decimal(0x3ea50d15ced1a4a2);

    let prog = format!(
        "import math\nfn main() -> Unit = {{\n  let x = {}\n  println(float.to_string(math.sin(x)))\n}}\n",
        lit(x)
    );
    let dir = tempfile::tempdir().unwrap();
    let native = run_native(&prog, dir.path());
    assert_eq!(
        native.trim(),
        want_sin,
        "vendored native sin diverged from libm 0.2.16 sin::test_near_pi vector"
    );
}
