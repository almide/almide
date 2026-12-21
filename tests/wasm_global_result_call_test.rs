use std::process::Command;

const SOURCE: &str = r#"var arena = bytes.from_list([1, 2, 3])

fn nx(b: Bytes, pos: Int) -> (Int?, Int) = {
  let (v, next) = bytes.next_int(b, pos, U16Le)
  (v, next)
}

fn show(pos: Int) -> String = "${nx(arena, pos).1}"

fn main() -> Unit = {
  println(show(0))
  println(show(1))
  println("${bytes.len(arena)}")
}
"#;

#[test]
fn a_global_passed_into_a_result_call_keeps_its_value_on_both_legs() {
    let dir = tempfile::tempdir().expect("scratch");
    let file = dir.path().join("global_result_call.almd");
    std::fs::write(&file, SOURCE).expect("source");
    for target in ["rust", "wasm"] {
        let out = Command::new(env!("CARGO_BIN_EXE_almide"))
            .arg("run")
            .arg(&file)
            .args(["--target", target])
            .output()
            .expect("run");
        assert!(
            out.status.success(),
            "{target}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            "2\n3\n3\n",
            "{target}"
        );
    }
}
