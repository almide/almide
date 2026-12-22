use std::process::Command;
use std::sync::Mutex;

static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

fn almide_bin() -> String {
    if let Ok(bin) = std::env::var("ALMIDE_BIN") {
        return bin;
    }
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let release = root.join("target/release/almide");
    if release.exists() {
        return release.to_str().unwrap().to_string();
    }
    env!("CARGO_BIN_EXE_almide").to_string()
}

fn assert_defined_oom(name: &str, program: &str) {
    let _serial = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tempfile::tempdir().expect("tempdir");
    let src = dir.path().join(format!("{name}.almd"));
    std::fs::write(&src, program).expect("write probe");
    let run = Command::new(almide_bin())
        .args(["run", "--target", "wasm"])
        .arg(&src)
        .output()
        .expect("spawn almide run --target wasm");
    let out = String::from_utf8_lossy(&run.stdout);
    let err = String::from_utf8_lossy(&run.stderr);
    assert_eq!(run.status.code(), Some(1), "{name}: exit 1 expected; stdout={out} stderr={err}");
    assert_eq!(out, "before\n", "{name}: the output before the exhaustion survives");
    assert!(err.contains("Error: out of memory"), "{name}: the defined C-197 line expected, got: {err}");
    assert!(
        !err.contains("out of bounds") && !err.contains("wasm trap"),
        "{name}: a raw trap is not a permitted form: {err}"
    );
}

#[test]
fn alloc_length_wrap_is_the_defined_oom_abort() {
    assert_defined_oom(
        "alloc_len_wrap",
        r#"fn main() -> Unit = {
  println("before")
  let s = string.repeat("a", 2147483645)
  let t = s + s
  println("unreachable ${string.len(t)}")
}
"#,
    );
}

#[test]
fn concat_length_sum_wrap_is_the_defined_oom_abort() {
    assert_defined_oom(
        "concat_sum_wrap",
        r#"fn main() -> Unit = {
  println("before")
  let s = string.repeat("a", 2147483648)
  let t = s + s
  println("unreachable ${string.len(t)}")
}
"#,
    );
}

#[test]
fn str_append_length_sum_wrap_is_the_defined_oom_abort() {
    assert_defined_oom(
        "str_append_sum_wrap",
        r#"fn main() -> Unit = {
  println("before")
  var s = string.repeat("a", 2147483648)
  s = s + s
  println("unreachable ${string.len(s)}")
}
"#,
    );
}

#[test]
fn list_push_capacity_doubling_wrap_is_the_defined_oom_abort() {
    assert_defined_oom(
        "list_push_doubling_wrap",
        r#"fn main() -> Unit = {
  println("before")
  var xs = list.repeat(7, 268435456)
  list.push(xs, 1)
  println("unreachable ${list.len(xs)}")
}
"#,
    );
}

#[test]
fn bytes_push_capacity_doubling_wrap_is_the_defined_oom_abort() {
    assert_defined_oom(
        "bytes_push_doubling_wrap",
        r#"fn main() -> Unit = {
  println("before")
  let h = bytes.zeros(1073741824)
  var b = bytes.thaw(h + h)
  for _ in 0..<16 {
    bytes.push(b, 1)
  }
  println("unreachable ${bytes.len(b)}")
}
"#,
    );
}
