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
fn setf(mut b: Buf, i: Int, v: Float) -> Unit = bytes.put_float(b, i * 4, v, F32Le)

fn setf_fwd(mut b: Buf, i: Int, v: Float) -> Unit = setf(b, i, v)

fn stamp(mut b: Buf, o: Int, x: Int) -> Unit = {
  bytes.put_int(b, o, x, U8)
  bytes.put_int(b, o + 1, x + 1, U8)
}

fn getf(b: Span, i: Int) -> Float = bytes.try_get_float(b, i * 4, F32Le) ?? 0.0

effect fn main() -> Unit = {
  var b = bytes.buf(16)
  setf(b, 0, 1.0)
  let old = bytes.copy(b)
  setf(b, 0, 2.0)
  setf_fwd(b, 1, 3.0)
  stamp(b, 8, 5)
  let kept = bytes.copy(b)
  for i in 0..<4 { setf(b, 3, float.from(i)) }
  println("${getf(old, 0)} ${getf(old, 1)} ${getf(b, 0)} ${getf(b, 1)} ${bytes.get(b, 9) ?? 0} ${getf(kept, 3)} ${getf(b, 3)} ${bytes.len(b)}")
}
"#;

const WANT: &str = "1 0 2 3 6 0 3 16\n";

const SCALE: &str = r#"
fn setf(mut b: Buf, i: Int, v: Float) -> Unit = bytes.put_float(b, i * 4, v, F32Le)

effect fn main() -> Unit = {
  let n = 200000
  var buf = bytes.buf(20 * 1024 * 1024)
  for i in 0..<n { setf(buf, i, float.from(i % 7)) }
  println("${bytes.try_get_float(buf, (n - 1) * 4, F32Le) ?? 0.0} ${bytes.try_get_float(buf, 6 * 4, F32Le) ?? 0.0}")
}
"#;

fn source_file(tag: &str, src: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("almide-mut-param-tail-{tag}"));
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
fn mut_param_tail_call_keeps_its_values_natively() {
    let out = run("values", SRC, None);
    assert!(out.contains(WANT), "native:\n{out}");
}

#[test]
fn mut_param_tail_call_keeps_its_values_on_wasm() {
    let out = run("values", SRC, Some("wasm"));
    assert!(out.contains(WANT), "wasm:\n{out}");
}

#[test]
fn mut_param_tail_call_does_not_copy_the_buffer_on_wasm() {
    let file = source_file("scale", SCALE);
    let wasm = file.with_extension("wasm");
    let built = Command::new(almide_bin())
        .arg("build")
        .arg(&file)
        .args(["--target", "wasm", "-o"])
        .arg(&wasm)
        .output()
        .expect("spawn almide build");
    assert!(built.status.success(), "build failed:\n{}", String::from_utf8_lossy(&built.stderr));
    let mut child = Command::new(almide_bin())
        .arg("run")
        .arg(&file)
        .args(["--target", "wasm"])
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("spawn almide run");
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        if child.try_wait().expect("wait").is_some() {
            break;
        }
        if Instant::now() > deadline {
            let _ = child.kill();
            panic!("200,000 mut-param calls on a 20 MB buffer did not finish in 60 s on wasm: the buffer is copied per call (#4580)");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let out = child.wait_with_output().expect("output");
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("2 6\n"), "wasm:\n{text}");
}

const MAP_SRC: &str = r#"
fn put(mut m: Map[Int, Int], k: Int, v: Int) -> Unit = { m[k] = v }

effect fn main() -> Unit = {
  var m: Map[Int, Int] = [:]
  put(m, 1, 10)
  let old = m
  put(m, 1, 11)
  put(m, 2, 20)
  for k in 0..<3000 { put(m, k, k * 2) }
  put(m, 7, 70)
  println("${map.get(old, 1) ?? 0} ${map.len(old)} ${map.get(m, 1) ?? 0} ${map.get(m, 7) ?? 0} ${map.get(m, 2999) ?? 0} ${map.len(m)}")
}
"#;

const MAP_WANT: &str = "10 1 2 70 5998 3000\n";

#[test]
fn mut_map_param_index_write_keeps_its_values_natively() {
    let out = run("map", MAP_SRC, None);
    assert!(out.contains(MAP_WANT), "native:\n{out}");
}

#[test]
fn mut_map_param_index_write_keeps_its_values_on_wasm() {
    let out = run("map", MAP_SRC, Some("wasm"));
    assert!(out.contains(MAP_WANT), "wasm:\n{out}");
}
