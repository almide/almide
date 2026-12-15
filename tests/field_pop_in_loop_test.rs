use std::process::Command;

const PUSH_POP_SAME_LOOP: &str = r#"
type Item = { id: Int, kids: List[Int] }
effect fn main() -> Unit = {
  var it = { id: 1, kids: [1] }
  for i in 0..<10 {
    list.push(it.kids, i)
    let _ = list.pop(it.kids)
  }
  println("${it.kids} ${it.id}")
}
"#;

const POP_LOOP_AFTER_PUSH_LOOP: &str = r#"
type Item = { id: Int, kids: List[Int] }
effect fn main() -> Unit = {
  var it = { id: 1, kids: [] }
  for i in 0..<5 {
    list.push(it.kids, i)
  }
  var total = 0
  for _ in 0..<3 {
    match list.pop(it.kids) {
      some(x) => {
        total = total + x
      },
      none => (),
    }
  }
  println("${it.kids} ${total}")
}
"#;

const POP_IN_ARM_WITH_SNAPSHOT: &str = r#"
type Item = { id: Int, kids: List[Int] }
effect fn main() -> Unit = {
  var it = { id: 7, kids: [1, 2, 3, 4, 5] }
  let snap = it
  for i in 0..<4 {
    if i % 2 == 0 then {
      let _ = list.pop(it.kids)
    } else {
      list.push(it.kids, i * 10)
    }
  }
  println("${it.kids} ${snap.kids} ${it.id}")
}
"#;

const POP_PAST_EMPTY: &str = r#"
type Item = { id: Int, kids: List[Int] }
effect fn main() -> Unit = {
  var it = { id: 2, kids: [4, 5] }
  var nones = 0
  for _ in 0..<5 {
    match list.pop(it.kids) {
      some(_) => (),
      none => {
        nones = nones + 1
      },
    }
  }
  println("${it.kids} ${nones}")
}
"#;

fn almide_bin() -> &'static str {
    env!("CARGO_BIN_EXE_almide")
}

fn wasmtime_available() -> bool {
    Command::new("wasmtime").arg("--version").output().is_ok_and(|o| o.status.success())
}

fn agree_on_wasm(program: &str, label: &str) -> String {
    let dir = tempfile::tempdir().expect("tempdir");
    let source = dir.path().join("main.almd");
    std::fs::write(&source, program).expect("source");
    let native = Command::new(almide_bin())
        .args(["run", source.to_str().expect("path")])
        .output()
        .expect("native run");
    assert!(native.status.success(), "{label}/native: {}", String::from_utf8_lossy(&native.stderr));
    let wasm = Command::new(almide_bin())
        .args(["run", source.to_str().expect("path"), "--target", "wasm"])
        .output()
        .expect("wasm run");
    assert!(
        wasm.status.success(),
        "{label}/wasm exited {:?}: {}",
        wasm.status.code(),
        String::from_utf8_lossy(&wasm.stderr)
    );
    let native_out = String::from_utf8_lossy(&native.stdout).to_string();
    let wasm_out = String::from_utf8_lossy(&wasm.stdout).to_string();
    assert_eq!(wasm_out, native_out, "{label}: the wasm leg answered differently from native");
    native_out
}

#[test]
fn push_and_pop_through_a_field_in_one_loop() {
    if !wasmtime_available() {
        return;
    }
    assert_eq!(agree_on_wasm(PUSH_POP_SAME_LOOP, "same loop").trim(), "[1] 1");
}

#[test]
fn a_pop_loop_after_a_push_loop() {
    if !wasmtime_available() {
        return;
    }
    assert_eq!(agree_on_wasm(POP_LOOP_AFTER_PUSH_LOOP, "pop after push").trim(), "[0, 1] 9");
}

#[test]
fn a_pop_in_a_loop_arm_leaves_the_snapshot_intact() {
    if !wasmtime_available() {
        return;
    }
    assert_eq!(
        agree_on_wasm(POP_IN_ARM_WITH_SNAPSHOT, "pop in arm").trim(),
        "[1, 2, 3, 4, 30] [1, 2, 3, 4, 5] 7"
    );
}

#[test]
fn popping_past_empty_in_a_loop() {
    if !wasmtime_available() {
        return;
    }
    assert_eq!(agree_on_wasm(POP_PAST_EMPTY, "past empty").trim(), "[] 3");
}
