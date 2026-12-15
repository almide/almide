use std::process::Command;

const BORROWED_STR_FILTER: &str = r#"
fn main() -> Unit = {
  let r: String = list.fold(list.filter(string.to_list("AB"), ((a) => true)), "X", ((n, y) => y))
  println("r = ${r}")
}
"#;

const BORROWED_STR_MAP: &str = r#"
fn main() -> Unit = {
  let r: String = list.fold(list.map(string.to_list("AB"), ((c) => c)), "X", ((n, y) => y))
  println("r = ${r}")
}
"#;

const BORROWED_LIST_INT_FILTER: &str = r#"
fn main() -> Unit = {
  let r: List[Int] = list.fold(list.filter([[1], [2]], ((a) => true)), [0], ((n, y) => y))
  println("r = ${r}")
}
"#;

const FRESH_STR_FILTER: &str = r#"
fn main() -> Unit = {
  let r: String = list.fold(list.filter(string.to_list("AB"), ((a) => true)), "X", ((n, y) => y + ""))
  println("r = ${r}")
}
"#;

const FRESH_LIST_INT_FILTER: &str = r#"
fn main() -> Unit = {
  let r: List[Int] = list.fold(list.filter([[1], [2]], ((a) => true)), [0], ((n, y) => y + [9]))
  println("r = ${r}")
}
"#;

const FRESH_ELEM_MAP: &str = r#"
fn main() -> Unit = {
  let r: String = list.fold(list.map(string.to_list("AB"), ((c) => c + "!")), "X", ((n, y) => y))
  println("r = ${r}")
}
"#;

const LONG_CHAIN: &str = r#"
fn main() -> Unit = {
  let s: String = string.repeat("abcdefgh", 512)
  let r: String = list.fold(list.filter(string.to_list(s), ((a) => a != "c")), "", ((n, y) => n + y))
  println("${string.len(r)} ${string.slice(r, string.len(r) - 1, string.len(r))}")
}
"#;

fn almide_bin() -> &'static str {
    env!("CARGO_BIN_EXE_almide")
}

fn wasmtime_available() -> bool {
    Command::new("wasmtime").arg("--version").output().is_ok_and(|o| o.status.success())
}

fn agree(program: &str, label: &str) -> String {
    let dir = tempfile::tempdir().expect("tempdir");
    let source = dir.path().join("main.almd");
    std::fs::write(&source, program).expect("source");
    let mut first: Option<String> = None;
    for target in ["rust", "wasm"] {
        let artifact = dir.path().join(if target == "rust" { "native" } else { "m.wasm" });
        let built = Command::new(almide_bin())
            .args([
                "build",
                source.to_str().expect("path"),
                "--target",
                target,
                "-o",
                artifact.to_str().expect("path"),
            ])
            .env_remove("ALMIDE_COMPONENT_P3")
            .output()
            .expect("build");
        assert!(
            built.status.success(),
            "{label}/{target} build:\n{}",
            String::from_utf8_lossy(&built.stderr)
        );
        let mut command = if target == "rust" {
            Command::new(&artifact)
        } else {
            let mut c = Command::new("wasmtime");
            c.arg("run").arg(&artifact);
            c
        };
        let out = command.output().expect("run");
        assert!(
            out.status.success(),
            "{label}/{target} exited {:?}: {}",
            out.status.code(),
            String::from_utf8_lossy(&out.stderr)
        );
        let stdout = String::from_utf8_lossy(&out.stdout).to_string();
        match &first {
            Some(native) => {
                assert_eq!(&stdout, native, "{label}: the wasm leg answered differently from native")
            }
            None => first = Some(stdout),
        }
    }
    first.expect("native ran")
}

#[test]
fn a_borrowed_element_survives_the_fused_filter_chain() {
    if !wasmtime_available() {
        return;
    }
    assert_eq!(agree(BORROWED_STR_FILTER, "borrowed String, filter").trim(), "r = B");
    assert_eq!(agree(BORROWED_LIST_INT_FILTER, "borrowed List[Int], filter").trim(), "r = [2]");
}

#[test]
fn a_borrowed_element_survives_the_fused_map_chain() {
    if !wasmtime_available() {
        return;
    }
    assert_eq!(agree(BORROWED_STR_MAP, "borrowed String, map").trim(), "r = B");
}

#[test]
fn a_fresh_tail_is_left_alone() {
    if !wasmtime_available() {
        return;
    }
    assert_eq!(agree(FRESH_STR_FILTER, "fresh String, filter").trim(), "r = B");
    assert_eq!(agree(FRESH_LIST_INT_FILTER, "fresh List[Int], filter").trim(), "r = [2, 9]");
    assert_eq!(agree(FRESH_ELEM_MAP, "fresh element, map").trim(), "r = B!");
}

#[test]
fn a_long_fused_chain_with_a_growing_accumulator_agrees() {
    if !wasmtime_available() {
        return;
    }
    assert_eq!(agree(LONG_CHAIN, "long chain").trim(), "3584 h");
}
