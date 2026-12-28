use std::path::{Path, PathBuf};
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

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("spec/wasm_cross/{name}.almd"))
}

const FORCED: &str = "ALMIDE_FORCE_METER_SPLICE is set";

fn run_native(path: &Path, force_splice: bool) -> (Option<i32>, String, String, bool) {
    let mut cmd = Command::new(almide_bin());
    cmd.arg("run").arg(path);
    if force_splice {
        cmd.env("ALMIDE_FORCE_METER_SPLICE", "1");
    }
    let out = cmd.output().expect("failed to spawn almide");
    let stderr = String::from_utf8_lossy(&out.stderr);
    let announced = stderr.contains(FORCED);
    let stderr: Vec<&str> = stderr.lines().filter(|l| !l.contains(FORCED)).collect();
    (out.status.code(), String::from_utf8_lossy(&out.stdout).into_owned(), stderr.join("\n"), announced)
}

#[test]
fn the_region_splice_meters_like_the_whole_program_render() {
    let mut failures = Vec::new();
    for name in [
        "fuel_race_boundary",
        "fuel_bounded_boundary",
        "fuel_dyn_charge",
        "fuel_divergence_cut",
        "fuel_trap_window",
        "fuel_single_call_args",
    ] {
        let path = fixture(name);
        let (code, out, err, _) = run_native(&path, false);
        let (s_code, s_out, s_err, announced) = run_native(&path, true);
        if !announced {
            failures.push(format!("{name}: the forced run never reached the metered route decision"));
        }
        if (code, &out, &err) != (s_code, &s_out, &s_err) {
            failures.push(format!(
                "{name}: the splice route changed an observable\n  whole:  exit={code:?} stdout={out:?} stderr={err:?}\n  splice: exit={s_code:?} stdout={s_out:?} stderr={s_err:?}"
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn a_region_outside_the_v1_subset_is_metered_by_the_standard_codegen() {
    let dir = std::env::temp_dir().join(format!("almide-fan-meter-splice-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("split_in_arm.almd");
    std::fs::write(
        &path,
        "fn parts(s: String) -> Int = list.len(string.split(s, \",\")) + list.len(list.sort_by([0], (x) => x)) - 1\n\
         effect fn main() -> Unit = println(int.to_string(fan.min(compute.ms(100)) { parts(\"a,b\"), parts(\"c\") } ?? 0))\n",
    )
    .unwrap();
    let out = Command::new(almide_bin()).arg("run").arg(&path).env("ALMIDE_VERBOSE", "1").output().expect("spawn almide");
    let _ = std::fs::remove_dir_all(&dir);
    let (stdout, stderr) = (String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert_eq!(out.status.code(), Some(0), "stdout={stdout:?} stderr={stderr:?}");
    assert_eq!(stdout, "2\n");
    assert!(
        stderr.contains("its regions metered by the standard codegen") && stderr.contains("hands a callback on"),
        "the note must name the meter that ran, and why the region splice could not: {stderr}"
    );
}

#[test]
fn a_single_call_bodys_argument_is_charged_by_the_standard_codegen_meter() {
    let dir = std::env::temp_dir().join(format!("almide-fan-meter-args-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("args_in_codegen_meter.almd");
    let body = |ns: u32, n: u32| {
        format!("  println(int.to_string(fan.bounded(compute.ns({ns})) {{ pick(heavy({n}), two()) }} ?? -1))\n")
    };
    let src = format!(
        "fn heavy(n: Int) -> Int = {{\n  var i = 0\n  var acc = 0\n  while i < n {{\n    acc = (acc + i * 7) % 999983\n    i = i + 1\n  }}\n  acc\n}}\n\
         fn pick(a: Int, b: Int) -> Int = a + b\n\
         fn two() -> Int = list.len(list.sort_by([1, 1], (x) => x))\n\
         effect fn main() -> Unit = {{\n{}{}{}}}\n",
        body(30, 100000),
        body(3006, 1000),
        body(3003, 1000),
    );
    std::fs::write(&path, src).unwrap();
    let out = Command::new(almide_bin()).arg("run").arg(&path).env("ALMIDE_VERBOSE", "1").output().expect("spawn almide");
    let _ = std::fs::remove_dir_all(&dir);
    let (stdout, stderr) = (String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert_eq!(out.status.code(), Some(0), "stdout={stdout:?} stderr={stderr:?}");
    assert_eq!(stdout, "-1\n496553\n-1\n");
    assert!(
        stderr.contains("its regions metered by the standard codegen"),
        "the codegen meter must be the one that ran: {stderr}"
    );
}
