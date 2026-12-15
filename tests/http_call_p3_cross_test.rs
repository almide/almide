use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

#[path = "support/capped_run.rs"]
mod capped_run;

fn almide_bin() -> String {
    std::env::var("ALMIDE_BIN").unwrap_or_else(|_| env!("CARGO_BIN_EXE_almide").to_string())
}

fn wasmtime_runs_p3() -> bool {
    let Ok(o) = Command::new("wasmtime").arg("--version").output() else {
        assert!(std::env::var_os("ALMIDE_EXPECT_TOOLS").is_none(), "ALMIDE_EXPECT_TOOLS: wasmtime is not on PATH");
        return false;
    };
    let v = String::from_utf8_lossy(&o.stdout).to_string();
    let major = v.split_whitespace().nth(1).and_then(|ver| ver.split('.').next()).and_then(|m| m.parse::<u32>().ok()).unwrap_or(0);
    if major < 46 {
        assert!(std::env::var_os("ALMIDE_EXPECT_TOOLS").is_none(), "ALMIDE_EXPECT_TOOLS: {} is below the p3 floor (46)", v.trim());
        eprintln!("skipping: {} is below the p3 floor (46)", v.trim());
        return false;
    }
    true
}

fn observe(mut cmd: Command, what: &str) -> (String, Option<i32>, String) {
    cmd.stdin(Stdio::null());
    let out = capped_run::output_capped(cmd, Duration::from_secs(120)).unwrap_or_else(|e| panic!("{what}: {e}"));
    (
        String::from_utf8_lossy(&out.stdout).into_owned(),
        out.status.code(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn the_call_handle_fixture_runs_alike_on_native_and_the_p3_component() {
    if !wasmtime_runs_p3() {
        return;
    }
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("spec/embedded_cross/http_call_handle_errs.almd");
    let scratch = tempfile::tempdir().expect("tempdir");
    let mut native = Command::new(almide_bin());
    native.arg("run").arg(&src);
    let native = observe(native, "almide run");
    assert!(native.0.contains("stream-limits:"), "native did not finish:\n{}\n{}", native.0, native.2);
    let wasm = scratch.path().join("calls.wasm");
    let built = Command::new(almide_bin())
        .args(["build", src.to_str().expect("utf8"), "--target", "wasm", "-o", wasm.to_str().expect("utf8")])
        .env_remove("ALMIDE_COMPONENT_P3")
        .stdin(Stdio::null())
        .output()
        .expect("almide build");
    assert!(built.status.success(), "the default build failed:\n{}", String::from_utf8_lossy(&built.stderr));
    let mut run = Command::new("wasmtime");
    run.args(["run", "-S", "http"]).arg(&wasm);
    let p3 = observe(run, "wasmtime run");
    assert_eq!((&p3.0, p3.1), (&native.0, native.1), "the p3 component diverged from native\n--- p3 stderr\n{}", p3.2);
}

const FAN_HTTP: &str = r#"import http

effect fn main() -> Unit = {
  let urls = ["http://127.0.0.1:1/a", "http://127.0.0.1:1/b"]
  println(int.to_string(list.len(fan.settle(urls, (u) => http.get(u)))))
  let r = fan.map(urls, (u) => http.get(u))
  println(match r { ok(xs) => "ok ${list.len(xs)}", err(e) => e })
}
"#;

#[test]
fn an_http_bodied_fan_mapper_runs_alike_on_native_and_the_p3_component() {
    if !wasmtime_runs_p3() {
        return;
    }
    let scratch = tempfile::tempdir().expect("tempdir");
    let src = scratch.path().join("fan_http.almd");
    std::fs::write(&src, FAN_HTTP).expect("write");
    let mut native = Command::new(almide_bin());
    native.arg("run").arg(&src);
    let native = observe(native, "almide run");
    assert_eq!(native.0.lines().count(), 2, "native: {native:?}");
    let wasm = scratch.path().join("fan_http.wasm");
    let built = Command::new(almide_bin())
        .args(["build", src.to_str().expect("utf8"), "--target", "wasm", "-o", wasm.to_str().expect("utf8")])
        .env_remove("ALMIDE_COMPONENT_P3")
        .stdin(Stdio::null())
        .output()
        .expect("almide build");
    assert!(built.status.success(), "the default build failed:\n{}", String::from_utf8_lossy(&built.stderr));
    let mut run = Command::new("wasmtime");
    run.args(["run", "-S", "http"]).arg(&wasm);
    let p3 = observe(run, "wasmtime run");
    assert_eq!((&p3.0, p3.1), (&native.0, native.1), "the p3 component diverged from native\n--- p3 stderr\n{}", p3.2);
}
