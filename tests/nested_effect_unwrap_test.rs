use std::path::Path;
use std::process::Command;

fn almide() -> &'static str {
    env!("CARGO_BIN_EXE_almide")
}

const NESTED_TRY: &str = r#"
effect fn make(n: Int) -> Result[List[Int], String] =
  if n < 0 then err("neg") else ok([n, n + 1, n + 2])

effect fn main() -> Unit = {
  var i = 0
  var total = 0
  while i < 2 {
    if i == 1 then {
      let xs = make(i)!
      total = total + list.len(xs)
    } else ()
    i = i + 1
  }
  println(int.to_string(total))
}
"#;

fn run_native(src: &Path) -> String {
    let out = Command::new(almide())
        .args(["run", src.to_str().unwrap()])
        .output()
        .expect("native run");
    assert!(
        out.status.success(),
        "native run failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

#[test]
fn nested_effect_unwrap_never_binds_empty() {
    let dir = tempfile::tempdir().expect("tempdir");
    let src = dir.path().join("nested_try.almd");
    std::fs::write(&src, NESTED_TRY).expect("write fixture");

    let native = run_native(&src);
    assert_eq!(native, "3", "native reference output changed: {native:?}");

    let wasm = dir.path().join("nested_try.wasm");
    let build = Command::new(almide())
        .args(["build", src.to_str().unwrap(), "--target", "wasm", "-o", wasm.to_str().unwrap()])
        .output()
        .expect("wasm build");
    if !build.status.success() {
        let msg = String::from_utf8_lossy(&build.stderr);
        assert!(
            msg.contains("wall") || msg.contains("Unsupported") || msg.contains("subset"),
            "wasm build failed for a reason other than an honest wall:\n{msg}"
        );
        return;
    }
    let wt = match Command::new("wasmtime").arg("--dir=/").arg(&wasm).output() {
        Ok(o) if o.status.code() != Some(127) => o,
        _ => return,
    };
    let wasm_out = String::from_utf8_lossy(&wt.stdout).trim().to_string();
    assert_eq!(
        wasm_out, native,
        "wasm builds this shape now but its output diverges from native — \
         the nested-unwrap lowering is binding a wrong value"
    );
}
