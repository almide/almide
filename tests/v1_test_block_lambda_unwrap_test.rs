use std::process::Command;

const HEAP_PAYLOAD_CALLBACK: &str = r##"fn mk(n: Int) -> Result[List[Int], String] =
  if n > 0 then ok([n, n + 1]) else err("E")

test "a callback that unwraps a list" {
  let ys = [2, 1] |> list.map((x) => mk(x)!)
  assert_eq(list.len(ys), 2)
}
"##;

#[test]
fn a_test_block_callback_unwrapping_a_heap_payload_never_reaches_the_rust_compiler_ill_typed() {
    let dir = tempfile::tempdir().expect("scratch");
    std::fs::write(dir.path().join("callback_test.almd"), HEAP_PAYLOAD_CALLBACK).expect("source");
    let run = Command::new(env!("CARGO_BIN_EXE_almide")).args(["test", "--target", "rust", "callback_test.almd"])
        .current_dir(dir.path()).output().expect("almide test");
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(!stderr.contains("error[E"), "the emitted test binary did not compile: {stderr}");
    assert!(run.status.success(), "{stderr}");
    let wasm = Command::new(env!("CARGO_BIN_EXE_almide")).args(["test", "--target", "wasm", "callback_test.almd"])
        .current_dir(dir.path()).output().expect("almide test");
    assert!(wasm.status.success(), "{}", String::from_utf8_lossy(&wasm.stderr));
}
