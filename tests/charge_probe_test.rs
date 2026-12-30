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

fn fixtures_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("research/spike/charge-probe/fixtures")
}

fn fixture_path(name: &str) -> PathBuf {
    let relocated = match name {
        "boundary" => Some("fuel_bounded_boundary"),
        "race_boundary" => Some("fuel_race_boundary"),
        "time_ops" => Some("time_ops_algebra"),
        "negative_trap" => Some("time_negative_trap"),
        "negative_scale" => Some("time_negative_scale"),
        "saturate" => Some("time_saturate"),
        "block_body" => Some("fuel_block_body"),
        "bare_result" => Some("fuel_bare_result"),
        "race_err_skip" => Some("fuel_race_err_skip"),
        "settle_tuple" => Some("fan_settle_tuple"),
        "divergence_cut" => Some("fuel_divergence_cut"),
        "trap_cut" => Some("fuel_trap_cut"),
        "trap_window" => Some("fuel_trap_window"),
        "cut_arm" => Some("fuel_cut_in_arm_loop"),
        "dyn_charge" => Some("fuel_dyn_charge"),
        "timeout_ends" => Some("fuel_timeout_ends"),
        _ => None,
    };
    match relocated {
        Some(n) => Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("spec/wasm_cross/{n}.almd")),
        None => fixtures_dir().join(format!("{name}.almd")),
    }
}

fn wasmtime_available() -> bool {
    Command::new("wasmtime").arg("--version").output().is_ok_and(|o| o.status.success())
}

fn probed_run(fixture: &Path, wasm: bool) -> (bool, String, Option<String>) {
    let mut cmd = Command::new(almide_bin());
    cmd.arg("run").arg(fixture);
    if wasm {
        cmd.args(["--target", "wasm"]);
    }
    cmd.env("ALMIDE_FUEL_PROBE", "1");
    let out = cmd.output().expect("failed to spawn almide");
    let stderr = String::from_utf8_lossy(&out.stderr);
    let probe = stderr
        .lines()
        .rev()
        .find(|l| l.starts_with("__ALMD_PROBE "))
        .map(|l| l.trim().to_string());
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).trim().to_string(),
        probe,
    )
}

const COMPARABLE: &[&str] =
    &["loop", "recursion", "branch", "strings", "mutual", "switch", "fusion", "nested", "bce", "list"];
const NATIVE_WALLED: &[&str] = &["region_callback"];

#[test]
fn charge_probe_gate() {
    // SAFETY: this is the only test in this binary, so no other thread is
    // reading the environment while it is written.
    unsafe { std::env::set_var("ALMIDE_FUEL_PROBE", "1") };
    cm1_divisor_single_sourced_in_both_artifacts();
    cm1_calibration_within_declared_band();
    native_wall_fails_loudly_under_probe();
    dynamic_three_point_comparison();
    bounded_deterministic_across_targets();
    cut_bookkeeping_pins_normative_values();
    race_deterministic_across_targets();
    time_ctor_guard_cross_target();
    time_report_prints_dual_time();
    time_report_keeps_the_programs_answer();
    library_callbacks_charge_alike_on_every_leg();
    interp_third_vote_on_metered_fixtures();
    metered_clones_keep_nonregion_paths_charge_free();
    timeout_deterministic_ends_and_replay();
}

fn timeout_deterministic_ends_and_replay() {
    if !wasmtime_available() {
        eprintln!("skip: wasmtime not on PATH");
        return;
    }
    let run_env = |name: &str, wasm: bool, envs: &[(&str, &str)]| {
        let mut cmd = Command::new(almide_bin());
        cmd.arg("run").arg(fixture_path(name));
        if wasm {
            cmd.args(["--target", "wasm"]);
        }
        cmd.env_remove("ALMIDE_FUEL_PROBE");
        cmd.env_remove("ALMIDE_OMEGA");
        cmd.env_remove("ALMIDE_OMEGA_RECORD");
        for (k, v) in envs {
            cmd.env(k, v);
        }
        let out = cmd.output().expect("spawn almide");
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stdout).trim().to_string(),
            String::from_utf8_lossy(&out.stderr).to_string(),
        )
    };
    for wasm in [false, true] {
        let leg = if wasm { "wasm" } else { "native" };
        let (code, stdout, _) = run_env("timeout_ends", wasm, &[]);
        assert_eq!(code, Some(0), "timeout_ends {leg}: must succeed");
        assert_eq!(
            stdout, "496551\n-1\n42",
            "timeout_ends {leg}: deterministic ends drifted"
        );
    }
    let (code, _, stderr) = run_env("omega_replay", false, &[("ALMIDE_OMEGA_RECORD", "1")]);
    assert_eq!(code, Some(0), "omega record run failed");
    let omega = stderr
        .lines()
        .find_map(|l| l.strip_prefix("__ALMD_OMEGA "))
        .and_then(|n| n.trim().parse::<i64>().ok())
        .expect("no __ALMD_OMEGA line recorded");
    let omega_s = omega.to_string();
    let envs: &[(&str, &str)] = &[("ALMIDE_OMEGA", omega_s.as_str())];
    let (c1, n1, _) = run_env("omega_replay", false, envs);
    let (c2, n2, _) = run_env("omega_replay", false, envs);
    let (c3, w1, _) = run_env("omega_replay", true, envs);
    assert_eq!(c1, Some(0));
    assert_eq!((c1, &n1), (c2, &n2), "native replay is not stable");
    assert_eq!((c1, &n1), (c3, &w1), "cross-target replay diverged (claim 4)");
}

fn metered_clones_keep_nonregion_paths_charge_free() {
    // combined-test SAFETY note).
    unsafe { std::env::remove_var("ALMIDE_FUEL_PROBE") };
    let source = std::fs::read_to_string(fixture_path("bounded")).unwrap();
    let metered_fn = |name: &str| name.contains("__almd_bounded_") || name.contains("__fuel__");

    let rs = almide_mir::pipeline::try_render_rust_source(&source)
        .expect("bounded: native render failed");
    assert!(
        rs.contains("__almd_charge("),
        "native: budget-only mode emitted no charges at all (vacuous check)"
    );
    for block in rs.split("\nfn ").skip(1) {
        let name = block.split(['(', '<']).next().unwrap_or("");
        if block.contains("__almd_charge(") && name != "__almd_charge" {
            assert!(
                metered_fn(name),
                "native: non-region fn `{name}` carries a charge in budget-only mode"
            );
        }
    }
    unsafe { std::env::set_var("ALMIDE_FUEL_PROBE", "1") };
}

fn interp_third_vote_on_metered_fixtures() {
    for name in ["bounded", "boundary", "race", "race_boundary", "saturate", "time_ops", "block_body", "bare_result", "race_err_skip", "divergence_cut", "trap_cut", "dyn_charge", "cut_arm"] {
        let source = std::fs::read_to_string(fixture_path(name)).unwrap();
        let ir = lower_for_interp(&source);
        let outcome = almide_interp::Interpreter::new(&ir).run_main();
        let interp_out = match &outcome.status {
            almide_interp::RunStatus::Ok => outcome.stdout.trim().to_string(),
            other => panic!("{name}: interp did not complete cleanly: {other:?}"),
        };
        let native = {
            let mut cmd = Command::new(almide_bin());
            cmd.arg("run").arg(fixture_path(name));
            cmd.env_remove("ALMIDE_FUEL_PROBE");
            let out = cmd.output().expect("spawn almide");
            assert!(out.status.success(), "{name}: native run failed");
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        };
        assert_eq!(
            interp_out, native,
            "{name}: the interp's third vote DISSENTS from the backends"
        );
    }
}

fn lower_for_interp(source: &str) -> almide_ir::IrProgram {
    let tokens = almide::lexer::Lexer::tokenize(source);
    let mut parser = almide::parser::Parser::new(tokens);
    let mut prog = parser.parse().expect("parse failed");
    assert!(parser.errors.is_empty(), "parse errors: {:?}", parser.errors);
    let canon = almide::canonicalize::canonicalize_program(&prog, std::iter::empty());
    let mut checker = almide::check::Checker::from_env(canon.env);
    let diags = checker.infer_program(&mut prog);
    let errs: Vec<_> = diags
        .iter()
        .filter(|d| d.level == almide::diagnostic::Level::Error)
        .map(|d| d.message.clone())
        .collect();
    assert!(errs.is_empty(), "type errors at interp cut point: {errs:?}");
    let mut ir = almide_frontend::lower::lower_program(&prog, &checker.env, &checker.type_map);
    almide_driver::link_ir(&mut ir);
    ir
}

const PROGRAMS_OWN_METER: &[(&str, &str)] = &[("ALMIDE_FORCE_METER_CODEGEN", "1")];

fn run_text(source: &str, flags: &[&str], envs: &[(&str, &str)]) -> (Option<i32>, String, String) {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = dir.path().join("p.almd");
    std::fs::write(&file, source).expect("write program");
    let out = Command::new(almide_bin())
        .arg("run")
        .args(flags)
        .arg(&file)
        .env_remove("ALMIDE_FUEL_PROBE")
        .envs(envs.iter().copied())
        .output()
        .expect("spawn almide");
    let text = |b: &[u8]| String::from_utf8_lossy(b).trim().to_string();
    (out.status.code(), text(&out.stdout), text(&out.stderr))
}

fn library_callbacks_charge_alike_on_every_leg() {
    let source = "fn twice(x: Int) -> Int = x * 2
fn folded(n: Int) -> Int = list.fold(list.range(0, n), 0, (s, x) => s + x)
fn named(n: Int) -> Int = list.sum(list.map(list.range(0, n), twice))
fn sorted(n: Int) -> Int = list.len(list.sort_by(list.range(0, n), (x) => 0 - x))
fn sum(n: Int) -> Result[Int, String] = ok(folded(n))
fn walked(n: Int) -> Int = {
  var total = 0
  for x in list.range(0, n) { total = total + x }
  total
}
fn inside(n: Int) -> Int = list.sum(list.map([1, 2], (x) => x * walked(n)))
effect fn main() -> Unit = {
  println(int.to_string(fan.bounded(compute.ns(0)) { folded(500) } ?? -1))
  println(int.to_string(fan.bounded(compute.ns(0)) { named(500) } ?? -1))
  println(int.to_string(fan.bounded(compute.ns(0)) { sorted(500) } ?? -1))
  println(int.to_string(fan.min(compute.ms(500)) { sum(500), sum(3) } ?? -1))
  println(int.to_string(fan.bounded(compute.ns(71)) { inside(10) } ?? -1))
  println(int.to_string(fan.bounded(compute.ns(72)) { inside(10) } ?? -1))
}
";
    let want = "124750\n249500\n500\n124750\n-1\n135";
    for (flags, envs) in [(&[][..], PROGRAMS_OWN_METER), (&["--target", "wasm"][..], &[][..])] {
        let (code, out, err) = run_text(source, flags, envs);
        assert_eq!((code, out.as_str()), (Some(0), want), "{flags:?}: {err}");
    }
    let ir = lower_for_interp(source);
    let outcome = almide_interp::Interpreter::new(&ir).run_main();
    assert!(matches!(outcome.status, almide_interp::RunStatus::Ok), "interp: {:?}", outcome.status);
    assert_eq!(outcome.stdout.trim(), want, "interp");
}

fn time_report_keeps_the_programs_answer() {
    let race = |body: &str| {
        format!(
            "fn sum(n: Int) -> Result[Int, String] = {{\n  let xs = list.range(0, n)\n  ok({body})\n}}\n\neffect fn main() -> Unit = {{\n  let v = fan.min(compute.ms(500)) {{ sum(500), sum(3) }} ?? -1\n  println(\"${{v}}\")\n}}\n"
        )
    };
    for (body, want) in [
        ("list.fold(xs, 0, (s, x) => s + x)", "124750"),
        ("list.len(xs)", "500"),
        ("list.len(list.map(xs, (x) => x + n))", "500"),
        ("list.sum(xs |> list.filter((x) => x > 1))", "124749"),
    ] {
        let source = race(body);
        let (code, plain, err) = run_text(&source, &[], PROGRAMS_OWN_METER);
        assert_eq!((code, plain.as_str()), (Some(0), want), "{body}: {err}");
        let (code, measured, err) = run_text(&source, &["--time-report"], &[]);
        assert_eq!((code, measured.as_str()), (Some(0), want), "{body} under --time-report: {err}");
        assert!(err.contains("deterministic (≈"), "{body}: no report: {err}");
    }
    let refused = std::fs::read_to_string(fixture_path("region_callback")).expect("fixture");
    let (code, out, err) = run_text(&refused, &["--time-report"], &[]);
    assert_eq!((code, out.as_str()), (Some(1), ""), "a callback the probe would charge must be refused: {err}");
    assert!(err.contains("calls a function value"), "the refusal names the cause: {err}");
}

fn time_report_prints_dual_time() {
    let fixture = fixtures_dir().join("loop.almd");
    let run = |wasm: bool| {
        let mut cmd = Command::new(almide_bin());
        cmd.arg("run").arg("--time-report");
        if wasm {
            cmd.args(["--target", "wasm"]);
        }
        cmd.arg(&fixture);
        cmd.env_remove("ALMIDE_FUEL_PROBE");
        cmd.output().expect("spawn almide")
    };
    let out = run(false);
    assert!(out.status.success(), "time-report run failed");
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    assert!(!stderr.contains("__ALMD_PROBE"), "raw probe line must be swallowed, got: {stderr}");
    let line = stderr
        .lines()
        .find(|l| l.starts_with("time: "))
        .unwrap_or_else(|| panic!("dual-time line missing, got: {stderr}"));
    assert!(line.contains("deterministic (≈"), "malformed report: {line}");
    assert!(line.contains("ms wall here)"), "malformed report: {line}");

    let out = run(true);
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    assert_eq!(out.status.code(), Some(2), "--time-report on wasm must be refused: {stderr}");
    assert!(stderr.contains("`--time-report`") && stderr.contains("native-only"), "the refusal names the flag: {stderr}");
    assert!(out.stdout.is_empty(), "a refused run prints nothing");
}

fn time_ctor_guard_cross_target() {
    if !wasmtime_available() {
        eprintln!("skip: wasmtime not on PATH");
        return;
    }
    let run = |name: &str, wasm: bool| {
        let mut cmd = Command::new(almide_bin());
        cmd.arg("run").arg(fixture_path(name));
        cmd.env_remove("ALMIDE_FUEL_PROBE");
        if wasm {
            cmd.args(["--target", "wasm"]);
        }
        let out = cmd.output().expect("spawn almide");
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stdout).trim().to_string(),
            String::from_utf8_lossy(&out.stderr).to_string(),
        )
    };
    for wasm in [false, true] {
        let leg = if wasm { "wasm" } else { "native" };
        let (code, stdout, stderr) = run("negative_trap", wasm);
        assert_eq!(code, Some(1), "negative_trap {leg}: must exit 1");
        assert!(stdout.is_empty(), "negative_trap {leg}: must die before printing");
        assert!(
            stderr.contains("Error: negative time: compute.us(-5)"),
            "negative_trap {leg}: §13 message missing, got: {stderr}"
        );
        let (code, stdout, _) = run("saturate", wasm);
        assert_eq!(code, Some(0), "saturate {leg}: must succeed");
        assert_eq!(stdout, "42\n42", "saturate {leg}: saturated budgets must admit the work");
        let (code, stdout, _) = run("block_body", wasm);
        assert_eq!(code, Some(0), "block_body {leg}: must succeed");
        assert_eq!(
            stdout, "11\n496551\n42\n873250",
            "block_body {leg}: block-body semantics drifted"
        );
        let (code, stdout, _) = run("bare_result", wasm);
        assert_eq!(code, Some(0), "bare_result {leg}: must succeed");
        assert_eq!(
            stdout, "496551\nfan.bounded: budget exhausted\n873250",
            "bare_result {leg}: bare-form semantics drifted"
        );
        let (code, stdout, _) = run("settle_tuple", wasm);
        assert_eq!(code, Some(0), "settle_tuple {leg}: must succeed");
        assert_eq!(
            stdout, "5\ndisk-7\ncfg failed\nnet degraded: net down",
            "settle_tuple {leg}: tuple-settle semantics drifted"
        );
        let (code, stdout, _) = run("divergence_cut", wasm);
        assert_eq!(code, Some(0), "divergence_cut {leg}: must terminate and succeed");
        assert_eq!(stdout, "-1\n42", "divergence_cut {leg}: cut semantics drifted");
        let (code, stdout, _) = run("trap_cut", wasm);
        assert_eq!(code, Some(0), "trap_cut {leg}: must succeed");
        assert_eq!(stdout, "873250", "trap_cut {leg}: window semantics drifted");
        let (code, _, stderr) = run("trap_window", wasm);
        assert_eq!(code, Some(1), "trap_window {leg}: must abort");
        assert!(
            stderr.contains("Error: division by zero"),
            "trap_window {leg}: §13 trap message missing, got: {stderr}"
        );
        let (code, stdout, _) = run("dyn_charge", wasm);
        assert_eq!(code, Some(0), "dyn_charge {leg}: must succeed");
        assert_eq!(stdout, "741\n751\n760\n770", "dyn_charge {leg}: dyn cost drifted");
        let (code, stdout, _) = run("race_err_skip", wasm);
        assert_eq!(code, Some(0), "race_err_skip {leg}: must succeed");
        assert_eq!(
            stdout, "873250\n-1\n873250",
            "race_err_skip {leg}: Err-skip semantics drifted"
        );
        let (code, stdout, _) = run("time_ops", wasm);
        assert_eq!(code, Some(0), "time_ops {leg}: must succeed");
        assert_eq!(
            stdout, "901011\n900100",
            "time_ops {leg}: S3 algebra verdicts drifted"
        );
        let (code, stdout, stderr) = run("negative_scale", wasm);
        assert_eq!(code, Some(1), "negative_scale {leg}: must exit 1");
        assert!(stdout.is_empty(), "negative_scale {leg}: must die before printing");
        assert!(
            stderr.contains("Error: negative time scale: -2"),
            "negative_scale {leg}: §13 message missing, got: {stderr}"
        );
    }
}

fn cm1_divisor_single_sourced_in_both_artifacts() {
    let cm1 = almide_mir::charge_probe::CM1_NS_PER_CHARGE;
    let source = std::fs::read_to_string(fixtures_dir().join("bounded.almd")).unwrap();
    let rs = almide_mir::pipeline::try_render_rust_source(&source)
        .expect("bounded: native render failed");
    assert!(
        rs.contains(&format!("budget_ns / {cm1}")),
        "native BUDGET_SHIM does not divide by CM1_NS_PER_CHARGE={cm1}"
    );
}

fn cm1_calibration_within_declared_band() {
    let fixture = fixtures_dir().join("calibrate.almd");
    let bin = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/tmp/calibrate_gate_bin");
    std::fs::create_dir_all(bin.parent().unwrap()).unwrap();
    let out = Command::new(almide_bin())
        .arg("build")
        .arg(&fixture)
        .arg("--release")
        .arg("-o")
        .arg(&bin)
        .env("ALMIDE_FUEL_PROBE", "1")
        .output()
        .expect("spawn almide build");
    assert!(
        out.status.success(),
        "calibrate: build failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let run_once = || {
        let t0 = std::time::Instant::now();
        let out = Command::new(&bin).output().expect("spawn calibrate bin");
        let wall_ns = t0.elapsed().as_nanos() as i64;
        assert!(out.status.success(), "calibrate: run failed");
        let stderr = String::from_utf8_lossy(&out.stderr);
        let consumed: i64 = stderr
            .lines()
            .rev()
            .find(|l| l.starts_with("__ALMD_PROBE "))
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|s| s.parse().ok())
            .expect("calibrate: probe line missing from built binary");
        (wall_ns, consumed)
    };
    run_once();
    let (mut wall_ns, mut consumed) = run_once();
    for _ in 0..2 {
        let (w, c) = run_once();
        if w < wall_ns {
            wall_ns = w;
            consumed = c;
        }
    }
    let declared_ns = consumed * almide_mir::charge_probe::CM1_NS_PER_CHARGE;
    let ratio = wall_ns as f64 / declared_ns as f64;
    assert!(
        ratio < 5.0 && ratio > 0.2,
        "D5 band violated: consumed={consumed} units, declared={declared_ns}ns, \
         wall={wall_ns}ns, ratio={ratio:.2} — CM1_NS_PER_CHARGE needs recalibration"
    );
}

fn race_deterministic_across_targets() {
    if !wasmtime_available() {
        eprintln!("skip: wasmtime not on PATH");
        return;
    }
    for name in ["race", "race_boundary"] {
        let fixture = fixture_path(name);
        let plain = |wasm: bool| {
            let mut cmd = Command::new(almide_bin());
            cmd.arg("run").arg(&fixture);
            cmd.env_remove("ALMIDE_FUEL_PROBE");
            if wasm {
                cmd.args(["--target", "wasm"]);
            }
            let out = cmd.output().expect("spawn almide");
            assert!(out.status.success(), "{name}: run failed ({})", if wasm { "wasm" } else { "native" });
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        };
        let n = plain(false);
        let w = plain(true);
        assert_eq!(n, w, "{name}: race outputs diverged across targets");
        let (n_ok, _, n_probe) = probed_run(&fixture, false);
        assert!(n_ok && n_probe.is_some(), "{name}: probed native run failed");
    }
    let out = {
        let mut cmd = Command::new(almide_bin());
        cmd.arg("run").arg(fixture_path("race_boundary"));
        cmd.env_remove("ALMIDE_FUEL_PROBE");
        String::from_utf8_lossy(&cmd.output().unwrap().stdout).to_string()
    };
    assert!(out.contains("15051"), "ns=1505 must have no winner (flag 1)");
    assert!(out.contains("15060"), "ns=1506 must produce the arm-1 winner (flag 0)");
    assert!(!out.contains("15061"), "ns=1506 must not be winnerless");
}

fn bounded_deterministic_across_targets() {
    if !wasmtime_available() {
        eprintln!("skip: wasmtime not on PATH");
        return;
    }
    for name in ["bounded", "boundary"] {
        let fixture = fixture_path(name);
        let plain = |wasm: bool| {
            let mut cmd = Command::new(almide_bin());
            cmd.arg("run").arg(&fixture);
            cmd.env_remove("ALMIDE_FUEL_PROBE");
            if wasm {
                cmd.args(["--target", "wasm"]);
            }
            let out = cmd.output().expect("spawn almide");
            assert!(out.status.success(), "{name}: run failed ({})", if wasm { "wasm" } else { "native" });
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        };
        let n = plain(false);
        let w = plain(true);
        assert_eq!(n, w, "{name}: bounded outputs diverged across targets");
        let (n_ok, _, n_probe) = probed_run(&fixture, false);
        assert!(n_ok && n_probe.is_some(), "{name}: probed native run failed");
    }
    let out = {
        let mut cmd = Command::new(almide_bin());
        cmd.arg("run").arg(fixture_path("boundary"));
        cmd.env_remove("ALMIDE_FUEL_PROBE");
        String::from_utf8_lossy(&cmd.output().unwrap().stdout).to_string()
    };
    assert!(out.contains("30051"), "ns=3005 must exhaust (flag 1)");
    assert!(out.contains("30060"), "ns=3006 must succeed (flag 0)");
    assert!(!out.contains("30061"), "ns=3006 must not exhaust");
}

fn cut_bookkeeping_pins_normative_values() {
    const NORMATIVE: &str = "6\n6\n-1\n-1\n6\n6\n-1\n6\n-1";
    let fixture = fixture_path("cut_arm");
    let plain = |wasm: bool| {
        let mut cmd = Command::new(almide_bin());
        cmd.arg("run").arg(&fixture);
        cmd.env_remove("ALMIDE_FUEL_PROBE");
        if wasm {
            cmd.args(["--target", "wasm"]);
        }
        let out = cmd.output().expect("spawn almide");
        assert!(
            out.status.success(),
            "cut_arm: run failed ({})",
            if wasm { "wasm" } else { "native" }
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };
    assert_eq!(plain(false), NORMATIVE, "cut_arm: native diverged from the C-320 normative values");
    if wasmtime_available() {
        assert_eq!(plain(true), NORMATIVE, "cut_arm: wasm diverged from the C-320 normative values");
    } else {
        eprintln!("skip: wasmtime not on PATH (cut_arm wasm leg)");
    }
}

fn dynamic_three_point_comparison() {
    for name in COMPARABLE {
        let fixture = fixture_path(name);
        let (n_ok, n_out, n_probe) = probed_run(&fixture, false);
        assert!(n_ok, "{name}: native run failed");
        assert!(n_probe.is_some(), "{name}: native probe line missing");
        let plain = Command::new(almide_bin())
            .arg("run")
            .arg(&fixture)
            .args(["--target", "wasm"])
            .env_remove("ALMIDE_FUEL_PROBE")
            .output()
            .expect("spawn almide");
        assert!(plain.status.success(), "{name}: wasm run failed");
        assert_eq!(n_out, String::from_utf8_lossy(&plain.stdout).trim(), "{name}: stdout diverged");
        let (w_ok, _, w_probe) = probed_run(&fixture, true);
        assert!(!w_ok && w_probe.is_none(), "{name}: a probed wasm run must be refused, not run unmetered");
    }
}

fn native_wall_fails_loudly_under_probe() {
    for name in NATIVE_WALLED {
        let fixture = fixture_path(name);
        let (ok, _out, probe) = probed_run(&fixture, false);
        assert!(
            !ok,
            "{name}: expected the probe to REFUSE the v0 fallback, but the run succeeded \
             (a silent unmeasured run is the exact miss the probe exists to prevent)"
        );
        assert!(probe.is_none(), "{name}: a walled run must not emit a probe line");
    }
}
