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

const CALLBACKS_THAT_LEAVE: &str = r##"fn word(n: Int) -> String! = if n > 0 then ok("w" + int.to_string(n)) else err("no word")

fn keep(n: Int) -> Bool! = if n >= 0 then ok(n > 1) else err("negative")

test "map" {
  let ys = [2, 1] |> list.map((x) => word(x)!)
  assert_eq(list.join(ys, ","), "w2,w1")
}

test "filter" {
  let ys = ["a", "bb", "ccc"] |> list.filter((s) => keep(string.len(s))!)
  assert_eq(list.join(ys, ","), "bb,ccc")
}

test "fold" {
  let ys = [1, 2] |> list.fold("", (acc, x) => acc + word(x)!)
  assert_eq(ys, "w1w2")
}
"##;

/// The value a loop is building is released when its callback leaves with an error.
#[test]
fn a_test_block_callback_that_leaves_mid_build_stays_on_the_verified_render() {
    let dir = tempfile::tempdir().expect("scratch");
    std::fs::write(dir.path().join("leave_test.almd"), CALLBACKS_THAT_LEAVE).expect("source");
    let log = dir.path().join("walls.log");
    let run = Command::new(env!("CARGO_BIN_EXE_almide")).args(["test", "--target", "rust", "leave_test.almd"])
        .env("ALMIDE_NATIVE_WALL_LOG", &log)
        .current_dir(dir.path()).output().expect("almide test");
    assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
    let walls = std::fs::read_to_string(&log).unwrap_or_default();
    assert!(walls.is_empty(), "{walls}");
}
