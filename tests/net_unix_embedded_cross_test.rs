#![cfg(unix)]

use std::path::Path;
use std::process::Command;
use std::time::Duration;

#[path = "support/capped_run.rs"]
mod capped_run;

fn fixture(name: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("spec/embedded_cross/{name}.almd"))
}

fn run(path: &Path, wasm: bool) -> (String, Option<i32>, String) {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_almide"));
    cmd.arg("run").arg(path);
    if wasm {
        cmd.args(["--target", "wasm"]);
    }
    let leg = if wasm { "embedded" } else { "native" };
    let out = capped_run::output_capped(cmd, Duration::from_secs(120))
        .unwrap_or_else(|e| panic!("{} ({leg}): {e}", path.display()));
    (
        String::from_utf8_lossy(&out.stdout).into_owned(),
        out.status.code(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn cross(name: &str) {
    let src = fixture(name);
    let native = run(&src, false);
    assert!(native.0.ends_with("done\n"), "{name}: native did not finish:\n{}\n{}", native.0, native.2);
    let wasm = run(&src, true);
    assert!(wasm.0.ends_with("done\n"), "{name}: the embedded lane did not finish:\n{}\n{}", wasm.0, wasm.2);
    assert_eq!((&wasm.0, wasm.1), (&native.0, native.1), "{name}: the embedded lane diverged");
}

#[test]
fn unix_and_shm_success_paths_agree_on_native_and_the_embedded_lane() {
    cross("net_unix_loopback");
}

#[test]
fn unix_and_shm_error_paths_agree_on_native_and_the_embedded_lane() {
    cross("net_unix_errors");
}

#[test]
fn an_unheld_descriptor_is_refused_before_any_system_call() {
    let src = fixture("net_unix_errors");
    let (out, code, err) = run(&src, false);
    assert_eq!(code, Some(0), "{out}\n{err}");
    for want in [
        "err unix_connect(<path>): No such file or directory",
        "err unix_listen(<path>): Address already in use",
        "fd closed\n  err unix_accept: descriptor ",
        "err shm_create: negative size -1\n",
        "err shm_resize: negative size -1\n",
        "err shm_read: negative offset or length (-1, 1)\n",
        "err shm_read: negative offset or length (0, -1)\n",
        "err unix_send: 29 descriptors in one message (at most 28)\n",
        "  err shm_read: descriptor closed is not open in this program\n",
        "err unix_send: descriptor closed is not open in this program\n",
        "take 0\nok false\n",
        "err unix_close: descriptor <listener> is not open in this program\n",
    ] {
        assert!(out.contains(want), "missing {want:?} in:\n{out}");
    }
}
