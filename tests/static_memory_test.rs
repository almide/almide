use std::path::Path;
use std::process::Command;

const APP: &str = "spec/wasm_cross/flight_pid_control.almd";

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

fn wasmtime_available() -> bool {
    Command::new("wasmtime").arg("--version").output().is_ok_and(|o| o.status.success())
}

fn fn_body<'a>(code: &'a str, name: &str) -> &'a str {
    let start = code
        .find(&format!("pub fn {name}"))
        .unwrap_or_else(|| panic!("emitted Rust lost fn {name}"));
    let rest = &code[start..];
    let end = rest.find("\n}\n").map(|i| i + 3).unwrap_or(rest.len());
    &rest[..end]
}

#[test]
fn reference_app_is_critical_clean() {
    if Command::new(almide_bin()).arg("--version").output().is_err() {
        return;
    }
    let out = Command::new(almide_bin())
        .args(["check", APP, "--profile", "critical"])
        .output()
        .expect("spawn almide check");
    assert!(
        out.status.success(),
        "the flight reference app fell out of the critical profile:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn kernel_fns_emit_allocation_free_rust() {
    if Command::new(almide_bin()).arg("--version").output().is_err() {
        return;
    }
    let out = Command::new(almide_bin())
        .args([APP, "--target", "rust"])
        .output()
        .expect("spawn almide");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let code = String::from_utf8_lossy(&out.stdout).to_string();
    for name in ["fmul", "pid_step"] {
        let body = fn_body(&code, name);
        for forbidden in ["Vec", "Box<", "String", "format!", ".clone()", "RcCow"] {
            assert!(
                !body.contains(forbidden),
                "{name}'s emitted body grew `{forbidden}` — the static-memory shape broke:\n{body}"
            );
        }
    }
}

#[test]
fn fixed_heap_budget_suffices_and_is_enforced() {
    if Command::new(almide_bin()).arg("--version").output().is_err() {
        return;
    }
    if !wasmtime_available() {
        return;
    }
    let dir = std::env::temp_dir().join("almide-static-memory");
    std::fs::create_dir_all(&dir).expect("mkdir");

    let app_wasm = dir.join("pid-cap.wasm");
    let out = Command::new(almide_bin())
        .args([
            "build",
            APP,
            "--target",
            "wasm",
            "--heap-cap",
            "1048576",
            "-o",
            app_wasm.to_str().unwrap(),
        ])
        .output()
        .expect("spawn almide build");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let run = Command::new("wasmtime")
        .args(["run", app_wasm.to_str().unwrap()])
        .output()
        .expect("spawn wasmtime");
    assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
    let stdout = String::from_utf8_lossy(&run.stdout);
    assert_eq!(stdout.lines().count(), 16, "the 16-step trace lost lines:\n{stdout}");

    let glutton = dir.join("glutton.almd");
    std::fs::write(
        &glutton,
        "effect fn main() -> Unit = {\n  var xs: List[Int] = []\n  for i in 0..<1000000 {\n    xs = xs + [i]\n  }\n  println(int.to_string(list.len(xs)))\n}\n",
    )
    .expect("write");
    let glutton_wasm = dir.join("glutton-cap.wasm");
    let out = Command::new(almide_bin())
        .args([
            "build",
            glutton.to_str().unwrap(),
            "--target",
            "wasm",
            "--heap-cap",
            "1048576",
            "-o",
            glutton_wasm.to_str().unwrap(),
        ])
        .output()
        .expect("spawn almide build");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let run = Command::new("wasmtime")
        .args(["run", glutton_wasm.to_str().unwrap()])
        .output()
        .expect("spawn wasmtime");
    assert_eq!(run.status.code(), Some(1), "the OOM abort must answer exit 1");
    assert!(
        String::from_utf8_lossy(&run.stderr).contains("out of memory"),
        "the OOM abort must be the defined message:\n{}",
        String::from_utf8_lossy(&run.stderr)
    );
}

#[test]
fn flat_map_chunks_recycle_under_fixed_budget() {
    if Command::new(almide_bin()).arg("--version").output().is_err() {
        return;
    }
    if !wasmtime_available() {
        return;
    }
    let dir = std::env::temp_dir().join("almide-static-memory");
    std::fs::create_dir_all(&dir).expect("mkdir");

    let fm = dir.join("flatmap-recycle.almd");
    std::fs::write(
        &fm,
        "import int\n\neffect fn main() -> Unit = {\n  let shared = [7, 8, 9]\n  let big = list.range(0, 50000) |> list.flat_map((i) => [i, i + 1])\n  let echo = list.range(0, 50000) |> list.flat_map((i) => shared)\n  println(int.to_string(list.len(big)))\n  println(int.to_string(list.len(echo)))\n  println(int.to_string(list.sum(shared)))\n}\n",
    )
    .expect("write");
    let fm_wasm = dir.join("flatmap-recycle.wasm");
    let out = Command::new(almide_bin())
        .args([
            "build",
            fm.to_str().unwrap(),
            "--target",
            "wasm",
            "--heap-cap",
            "8388608",
            "-o",
            fm_wasm.to_str().unwrap(),
        ])
        .output()
        .expect("spawn almide build");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let run = Command::new("wasmtime")
        .args(["run", fm_wasm.to_str().unwrap()])
        .output()
        .expect("spawn wasmtime");
    assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
    assert_eq!(
        String::from_utf8_lossy(&run.stdout),
        "100000\n150000\n24\n",
        "flat_map under the budget must answer the native trace"
    );
}

#[test]
fn index_writes_stay_in_place_under_fixed_budget() {
    if Command::new(almide_bin()).arg("--version").output().is_err() {
        return;
    }
    if !wasmtime_available() {
        return;
    }
    let dir = std::env::temp_dir().join("almide-static-memory");
    std::fs::create_dir_all(&dir).expect("mkdir");

    let iw = dir.join("index-writes.almd");
    std::fs::write(
        &iw,
        "import int\n\neffect fn main() -> Unit = {\n  var data: List[Int] = list.repeat(0, 100000)\n  let snap = data\n  for i in 0..<100000 {\n    data[i] = 1\n  }\n  println(int.to_string(list.sum(snap)))\n  println(int.to_string(list.sum(data)))\n}\n",
    )
    .expect("write");
    let iw_wasm = dir.join("index-writes.wasm");
    let out = Command::new(almide_bin())
        .args([
            "build",
            iw.to_str().unwrap(),
            "--target",
            "wasm",
            "--heap-cap",
            "8388608",
            "-o",
            iw_wasm.to_str().unwrap(),
        ])
        .output()
        .expect("spawn almide build");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let run = Command::new("wasmtime")
        .args(["run", iw_wasm.to_str().unwrap()])
        .output()
        .expect("spawn wasmtime");
    assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
    assert_eq!(
        String::from_utf8_lossy(&run.stdout),
        "0\n100000\n",
        "the snapshot must keep its zeros and the writes must land"
    );
}

#[test]
fn join_allocates_one_result_under_fixed_budget() {
    if Command::new(almide_bin()).arg("--version").output().is_err() {
        return;
    }
    if !wasmtime_available() {
        return;
    }
    let dir = std::env::temp_dir().join("almide-static-memory");
    std::fs::create_dir_all(&dir).expect("mkdir");

    let jn = dir.join("join-budget.almd");
    std::fs::write(
        &jn,
        "import int\n\neffect fn main() -> Unit = {\n  let n = 50000\n  let parts = list.range(0, n) |> list.map((i) => int.to_string(i))\n  let joined = list.join(parts, \",\")\n  let back = string.split(joined, \",\")\n  println(int.to_string(string.len(joined)))\n  println(int.to_string(list.len(back)))\n}\n",
    )
    .expect("write");
    let jn_wasm = dir.join("join-budget.wasm");
    let out = Command::new(almide_bin())
        .args([
            "build",
            jn.to_str().unwrap(),
            "--target",
            "wasm",
            "--heap-cap",
            "8388608",
            "-o",
            jn_wasm.to_str().unwrap(),
        ])
        .output()
        .expect("spawn almide build");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let run = Command::new("wasmtime")
        .args(["run", jn_wasm.to_str().unwrap()])
        .output()
        .expect("spawn wasmtime");
    assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
    assert_eq!(
        String::from_utf8_lossy(&run.stdout),
        "288889\n50000\n",
        "join then split must round-trip under the budget"
    );
}

#[test]
fn artifact_is_partition_shaped() {
    if Command::new(almide_bin()).arg("--version").output().is_err() {
        return;
    }
    let dir = std::env::temp_dir().join("almide-static-memory");
    std::fs::create_dir_all(&dir).expect("mkdir");
    let app_wasm = dir.join("pid-shape.wasm");
    let out = Command::new(almide_bin())
        .args([
            "build",
            APP,
            "--target",
            "wasm",
            "--heap-cap",
            "1048576",
            "-o",
            app_wasm.to_str().unwrap(),
        ])
        .output()
        .expect("spawn almide build");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let bytes = std::fs::read(&app_wasm).expect("read wasm");

    let mut memories = 0;
    for payload in wasmparser::Parser::new(0).parse_all(&bytes) {
        match payload.expect("parse wasm") {
            wasmparser::Payload::MemorySection(rdr) => {
                for m in rdr {
                    let m = m.expect("memory");
                    assert!(!m.shared, "the artifact grew a SHARED memory");
                    memories += 1;
                }
            }
            wasmparser::Payload::ImportSection(rdr) => {
                for group in rdr {
                    for item in group.expect("imports") {
                        let (_, imp) = item.expect("import");
                        assert!(
                            !imp.module.contains("thread") && !imp.name.contains("thread"),
                            "the artifact grew a thread import: {}::{}",
                            imp.module,
                            imp.name
                        );
                    }
                }
            }
            _ => {}
        }
    }
    assert_eq!(memories, 1, "expected exactly one linear memory");
}
