use std::process::Command;

const SOURCE: &str = r#"import io
import random

effect fn emit(xs: List[Int]) -> Unit = io.write(io.stdout()!, bytes.from_list(xs))!

effect fn pick(xs: List[String]) -> String? = random.choice(xs)

effect fn main() -> Unit = {
  emit([72, 105, 10])!
  let one = pick(["only"])!
  println("${one}")
}
"#;

#[test]
fn a_borrowed_list_param_reaches_the_slice_taking_runtime_fns() {
    let dir = tempfile::tempdir().expect("scratch");
    let file = dir.path().join("slice.almd");
    std::fs::write(&file, SOURCE).expect("source");
    for wasm in [false, true] {
        let mut c = Command::new(env!("CARGO_BIN_EXE_almide"));
        c.arg("run").arg(&file);
        if wasm {
            c.args(["--target", "wasm"]);
        }
        let out = c.output().expect("almide run");
        assert!(out.status.success(), "wasm={wasm}: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout), "Hi\nsome(\"only\")\n", "wasm={wasm}");
    }
}
