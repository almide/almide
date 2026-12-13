use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn almide_bin() -> String {
    if let Ok(bin) = std::env::var("ALMIDE_BIN") {
        return bin;
    }
    let cargo_bin = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/release/almide");
    if cargo_bin.exists() {
        return cargo_bin.to_str().expect("utf8 path").to_string();
    }
    "almide".to_string()
}

fn wasmtime_runs_p3() -> bool {
    let Ok(o) = Command::new("wasmtime").arg("--version").output() else {
        assert!(std::env::var_os("ALMIDE_EXPECT_TOOLS").is_none(), "ALMIDE_EXPECT_TOOLS: wasmtime is not on PATH");
        return false;
    };
    let v = String::from_utf8_lossy(&o.stdout).to_string();
    let major = v
        .split_whitespace()
        .nth(1)
        .and_then(|ver| ver.split('.').next())
        .and_then(|m| m.parse::<u32>().ok())
        .unwrap_or(0);
    if major < 46 {
        assert!(
            std::env::var_os("ALMIDE_EXPECT_TOOLS").is_none(),
            "ALMIDE_EXPECT_TOOLS: {} is below the p3 floor (46)",
            v.trim()
        );
        eprintln!("skipping: {} is below the p3 floor (46)", v.trim());
        return false;
    }
    true
}

type Seen = (String, String, Option<i32>);

fn observe(mut cmd: Command, what: &str) -> Seen {
    let mut child = cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().expect(what);
    let deadline = Instant::now() + Duration::from_secs(120);
    while child.try_wait().expect("try_wait").is_none() {
        if Instant::now() > deadline {
            let _ = child.kill();
            panic!("{what}: still running after 120 s");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let out = child.wait_with_output().expect(what);
    (
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
        out.status.code(),
    )
}

fn imports_process(p: &Path) -> bool {
    std::fs::read_to_string(p).is_ok_and(|s| s.lines().any(|l| l.trim() == "import process"))
}

fn fixtures() -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("spec");
    let mut out = Vec::new();
    for lane in ["wasm_cross", "embedded_cross"] {
        let mut names: Vec<PathBuf> = std::fs::read_dir(root.join(lane))
            .expect("fixture dir")
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| {
                p.extension().is_some_and(|x| x == "almd")
                    && p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("fs_"))
                    && !imports_process(p)
            })
            .collect();
        names.sort();
        out.extend(names);
    }
    for extra in ["fan_prefetch_fs.almd", "env_platform_reporting.almd", "line_endings_bare_cr.almd"] {
        out.push(root.join("wasm_cross").join(extra));
    }
    out
}

fn both_legs(src: &Path, cwd: &Path, scratch: &Path) -> Result<(Seen, Seen), String> {
    let name = src.file_name().expect("name").to_string_lossy().into_owned();
    let mut native = Command::new(almide_bin());
    native.arg("run").arg(src).current_dir(cwd).env("PWD", cwd);
    let native = observe(native, "almide run");
    let wasm = scratch.join(format!("{name}.wasm"));
    let built = Command::new(almide_bin())
        .args(["build", src.to_str().expect("utf8"), "--target", "wasm", "--component", "-o", wasm.to_str().expect("utf8")])
        .env("ALMIDE_COMPONENT_P3", "1")
        .output()
        .expect("almide build");
    if !built.status.success() {
        return Err(format!("{name}: the p3 build failed:\n{}", String::from_utf8_lossy(&built.stderr)));
    }
    let mut p3 = Command::new("wasmtime");
    p3.args(["run", "--dir=/", "-S", "inherit-env=y"]).arg(&wasm).current_dir(cwd).env("PWD", cwd);
    Ok((native, observe(p3, "wasmtime run")))
}

#[test]
fn p3_component_fs_fixtures_match_native() {
    if Command::new(almide_bin()).arg("--version").output().is_err() || !wasmtime_runs_p3() {
        return;
    }
    let scratch = tempfile::tempdir().expect("tempdir");
    let cwd = scratch.path().join("cwd");
    std::fs::create_dir_all(&cwd).expect("cwd");
    let fixtures = fixtures();
    assert!(fixtures.len() >= 19, "the fs fixture set shrank to {}", fixtures.len());
    let mut problems = Vec::new();
    for src in &fixtures {
        let name = src.file_name().expect("name").to_string_lossy().into_owned();
        match both_legs(src, &cwd, scratch.path()) {
            Err(e) => problems.push(e),
            Ok((native, p3)) if p3 != native => {
                problems.push(format!("{name}: the p3 component differs from native\n  native: {native:?}\n  p3:     {p3:?}"))
            }
            Ok(_) => {}
        }
    }
    assert!(problems.is_empty(), "{} fixture(s) diverge:\n\n{}", problems.len(), problems.join("\n\n"));
}

const LARGE: &str = r#"import fs

effect fn main() -> Unit = {
  let d = fs.create_temp_dir("almide_p3_large")!
  let p = d + "/big.txt"
  let s = string.repeat("0123456789abcdef", 40000)
  fs.write_text(p, s)!
  let t = fs.read_text(p)!
  println("len=${string.len(t)} same=${t == s}")
  fs.append_text(p, s)!
  println("size=${fs.stat(p)!.size}")
  println("bytes=${bytes.len(fs.read_bytes(p)!)}")
  fs.copy(p, d + "/c.txt")!
  println("copy=${fs.stat(d + "/c.txt")!.size}")
  let parts = fan.map([p, d + "/c.txt"], (q) => fs.read_text(q)!)!
  println("fan=${list.len(parts)} ${string.len(list.get(parts, 1) ?? "")}")
  fs.remove_all(d)!
}
"#;

#[test]
fn p3_component_reads_and_writes_past_the_host_per_call_bound() {
    if Command::new(almide_bin()).arg("--version").output().is_err() || !wasmtime_runs_p3() {
        return;
    }
    let scratch = tempfile::tempdir().expect("tempdir");
    let src = scratch.path().join("large.almd");
    std::fs::write(&src, LARGE).expect("write");
    let (native, p3) = both_legs(&src, scratch.path(), scratch.path()).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(native.0, "len=640000 same=true\nsize=1280000\nbytes=1280000\ncopy=1280000\nfan=2 1280000\n", "native: {native:?}");
    assert_eq!(p3, native, "the p3 component differs from native past the per-call bound");
}

fn wasm_legs(src: &Path, cwd: &Path, scratch: &Path, envs: &[(&str, &str)]) -> (Seen, Seen) {
    let name = src.file_name().expect("name").to_string_lossy().into_owned();
    let mut seen = Vec::new();
    for (leg, p3) in [("p1", false), ("p3", true)] {
        let wasm = scratch.join(format!("{name}.{leg}.wasm"));
        let mut build = Command::new(almide_bin());
        build.args(["build", src.to_str().expect("utf8"), "--target", "wasm", "-o", wasm.to_str().expect("utf8")]);
        if p3 {
            build.arg("--component").env("ALMIDE_COMPONENT_P3", "1");
        } else {
            build.env_remove("ALMIDE_COMPONENT_P3");
        }
        let built = build.output().expect("almide build");
        assert!(built.status.success(), "{name}: the {leg} build failed:\n{}", String::from_utf8_lossy(&built.stderr));
        let mut run = Command::new("wasmtime");
        run.args(["run", "--dir=/", "-S", "inherit-env=y"]).arg(&wasm).current_dir(cwd).env("PWD", cwd).envs(envs.iter().copied());
        seen.push(observe(run, "wasmtime run"));
    }
    let p3 = seen.pop().expect("p3");
    (seen.pop().expect("p1"), p3)
}

const ENV_OVER_HOST: &str = r#"import env

effect fn main() -> Unit = {
  println(env.get("ENVSET_3223_HOST") ?? "unset")
  env.set("ENVSET_3223_HOST", "guest")!
  println(env.get("ENVSET_3223_HOST") ?? "unset")
  env.set("ENVSET_3223_HOST", "")!
  println("[${env.get("ENVSET_3223_HOST") ?? "unset"}]")
}
"#;

const ENV_LOG_GROWS: &str = r#"import env

effect fn main() -> Unit = {
  let v = string.repeat("x", 1000)
  for k in list.range(0, 100) {
    env.set("ENVSET_3223_K${k}", "${k}${v}")!
  }
  println("${string.len(env.get("ENVSET_3223_K0") ?? "")}")
  println("${string.len(env.get("ENVSET_3223_K99") ?? "")}")
  println(env.get("ENVSET_3223_K100") ?? "unset")
}
"#;

#[test]
fn p3_component_env_set_matches_native_and_p1() {
    if Command::new(almide_bin()).arg("--version").output().is_err() || !wasmtime_runs_p3() {
        return;
    }
    let scratch = tempfile::tempdir().expect("tempdir");
    let cwd = scratch.path().join("cwd");
    std::fs::create_dir_all(&cwd).expect("cwd");
    let over_host = scratch.path().join("env_over_host.almd");
    std::fs::write(&over_host, ENV_OVER_HOST).expect("write");
    let grows = scratch.path().join("env_log_grows.almd");
    std::fs::write(&grows, ENV_LOG_GROWS).expect("write");
    let envs = [("ENVSET_3223_HOST", "host")];
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("spec/wasm_cross");
    for src in [root.join("env_set_overlay.almd"), over_host, grows] {
        let mut native = Command::new(almide_bin());
        native.arg("run").arg(&src).current_dir(&cwd).env("PWD", &cwd).envs(envs);
        let native = observe(native, "almide run");
        let (p1, p3) = wasm_legs(&src, &cwd, scratch.path(), &envs);
        assert_eq!(p1, native, "{}: p1 differs from native", src.display());
        assert_eq!(p3, native, "{}: p3 differs from native", src.display());
    }
}
