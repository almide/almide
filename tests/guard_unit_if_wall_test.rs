use std::process::Command;

fn almide() -> &'static str {
    env!("CARGO_BIN_EXE_almide")
}

const REPRO_1537: &str = r#"type Out = { items: List[String], status: String }
effect fn assemble(flag: String) -> Result[Out, String] = {
  var items: List[String] = ["a"]
  var status = "not queried"
  if flag != "" then {
    guard flag == "y" else err("no " + flag)
    items = ["b", "c"]
    status = "checked"
  } else ()
  ok(Out { items: items, status: status })
}
effect fn main() -> Unit = {
  match assemble("x") {
    ok(o) => println("ok " + o.status),
    err(e) => println("error: " + e),
  }
}
"#;

#[test]
fn guard_err_in_statement_if_never_falls_through_on_wasm() {
    let dir = tempfile::tempdir().expect("tempdir");
    let src = dir.path().join("repro.almd");
    let wasm = dir.path().join("repro.wasm");
    std::fs::write(&src, REPRO_1537).expect("write repro");

    let build = Command::new(almide())
        .args(["build", "--target", "wasm"])
        .arg(&src)
        .arg("-o")
        .arg(&wasm)
        .output()
        .expect("run almide build");

    if !build.status.success() {
        let err = String::from_utf8_lossy(&build.stderr);
        assert!(
            err.contains("outside the MIR-lowering subset") || err.contains("wall"),
            "wasm build failed but not as a named wall:\n{err}"
        );
        assert!(
            !wasm.exists(),
            "a walled build must not leave a wasm artifact on disk"
        );
        return;
    }

    let run = Command::new("wasmtime")
        .arg(&wasm)
        .output()
        .expect("run wasmtime");
    let out = String::from_utf8_lossy(&run.stdout);
    assert!(
        out.contains("error: no x"),
        "wasm leg must answer the guard's err exactly as native does; got:\n{out}"
    );
    assert!(
        !out.contains("ok "),
        "the guard's err fell through to ok — the #1537 silent-wrong shape is back:\n{out}"
    );
}
