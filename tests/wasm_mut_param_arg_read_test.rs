use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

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

const SRC: &str = r#"
var keep = bytes.zeros(0)

fn getf(b: Span, i: Int) -> Float = bytes.try_get_float(b, i * 4, F32Le) ?? 0.0

fn setf(mut b: Buf, i: Int, v: Float) -> Unit = bytes.put_float(b, i * 4, v, F32Le)

fn grab(b: Bytes, i: Int) -> Float = {
  keep = b
  getf(b, i)
}

fn bump(mut buf: Buf, n: Int) -> Unit = {
  for i in 0..<n { setf(buf, i, getf(buf, i) + 1.0) }
}

fn bump_grab(mut buf: Buf, i: Int) -> Unit = setf(buf, i, grab(bytes.to_bytes(buf), i) + 10.0)

effect fn main() -> Unit = {
  var buf = bytes.buf(16)
  bump(buf, 4)
  let old = bytes.copy(buf)
  for i in 0..<4 { setf(buf, i, getf(buf, i) + 1.0) }
  bump(buf, 2)
  bump_grab(buf, 0)
  setf(buf, 1, getf(buf, 1) + getf(old, 1))
  println("${getf(old, 0)} ${getf(old, 3)} ${getf(buf, 0)} ${getf(buf, 1)} ${getf(buf, 2)} ${getf(buf, 3)} ${getf(keep, 0)}")
}
"#;

const WANT: &str = "1 1 13 4 2 2 3\n";

const SCALE: &str = r#"
import env

fn getf(b: Span, i: Int) -> Float = bytes.try_get_float(b, i * 4, F32Le) ?? 0.0

fn setf(mut b: Buf, i: Int, v: Float) -> Unit = bytes.put_float(b, i * 4, v, F32Le)

fn bump(mut buf: Buf, n: Int) -> Unit = {
  for i in 0..<n { setf(buf, i, getf(buf, i) + 1.0) }
}

effect fn main() -> Unit = {
  let n = 50000
  var buf = bytes.buf(20 * 1024 * 1024)
  if (list.get(env.args(), 0) ?? "a") == "a" then bump(buf, n)
  else {
    for i in 0..<n { setf(buf, i, getf(buf, i) + 1.0) }
  }
  println("${getf(buf, n - 1)} ${getf(buf, n)}")
}
"#;

fn source_file(tag: &str, src: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("almide-mut-param-arg-read-{tag}"));
    let _ = std::fs::create_dir_all(&dir);
    let file = dir.join("main.almd");
    std::fs::write(&file, src).unwrap();
    file
}

fn run(tag: &str, src: &str, target: Option<&str>) -> String {
    let file = source_file(&format!("{tag}-{}", target.unwrap_or("native")), src);
    let mut cmd = Command::new(almide_bin());
    cmd.arg("run").arg(&file);
    if let Some(t) = target {
        cmd.args(["--target", t]);
    }
    let out = cmd.output().expect("spawn almide");
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

#[test]
fn mut_param_arg_read_keeps_its_values_natively() {
    let out = run("values", SRC, None);
    assert!(out.contains(WANT), "native:\n{out}");
}

#[test]
fn mut_param_arg_read_keeps_its_values_on_wasm() {
    let out = run("values", SRC, Some("wasm"));
    assert!(out.contains(WANT), "wasm:\n{out}");
}

fn assert_no_copy(target: Option<&str>, mode: &str) {
    let leg = target.unwrap_or("native");
    let file = source_file(&format!("scale-{leg}-{mode}"), SCALE);
    let mut build = Command::new(almide_bin());
    build.arg("build").arg(&file).arg("-o").arg(file.with_extension("bin"));
    if let Some(t) = target {
        build.args(["--target", t]);
    }
    let built = build.output().expect("spawn almide build");
    assert!(built.status.success(), "build failed:\n{}", String::from_utf8_lossy(&built.stderr));
    let mut run = Command::new(almide_bin());
    run.arg("run").arg(&file);
    if let Some(t) = target {
        run.args(["--target", t]);
    }
    let mut child = run.arg("--").arg(mode).stdout(std::process::Stdio::piped()).spawn().expect("spawn almide run");
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        if child.try_wait().expect("wait").is_some() {
            break;
        }
        if Instant::now() > deadline {
            let _ = child.kill();
            panic!("50,000 `mut` calls reading their buffer in an argument (mode {mode}) did not finish in 60 s on {leg}: the buffer is copied per call (#4594)");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let out = child.wait_with_output().expect("output");
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("1 0\n"), "{leg} {mode}:\n{text}");
}

#[test]
fn mut_param_arg_read_does_not_copy_on_wasm() {
    assert_no_copy(Some("wasm"), "a");
}

#[test]
fn local_var_arg_read_does_not_copy_on_wasm() {
    assert_no_copy(Some("wasm"), "v");
}

#[test]
fn mut_param_arg_read_does_not_copy_natively() {
    assert_no_copy(None, "a");
}

#[test]
fn local_var_arg_read_does_not_copy_natively() {
    assert_no_copy(None, "v");
}
