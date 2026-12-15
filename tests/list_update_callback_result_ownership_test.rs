use std::process::Command;

const BORROWED_TUPLE: &str = r#"
fn main() -> Unit = {
  let r: (String, Int) = ("two", 2)
  let d = list.filter(list.update([("a", 1), ("b", 2)], 0, ((t) => r)), ((y) => false))
  println("${r} / ${int.to_string(list.len(d))}")
}
"#;

const BORROWED_OPTION_STR: &str = r#"
fn main() -> Unit = {
  let r: Option[String] = some("s")
  let d = list.filter(list.update([some("p"), none], 0, ((t) => r)), ((y) => false))
  println("${r} / ${int.to_string(list.len(d))}")
}
"#;

const FRESH_TUPLE: &str = r#"
fn main() -> Unit = {
  let s: String = int.to_string(6)
  let d = list.filter(list.update([("a", 1), ("b", 2)], 0, ((t) => (s, 1))), ((y) => false))
  println("${s} / ${int.to_string(list.len(d))}")
}
"#;

const FRESH_OPTION_STR: &str = r#"
fn main() -> Unit = {
  let s: String = int.to_string(7)
  let d = list.filter(list.update([some("p"), none], 0, ((t) => some(s))), ((y) => false))
  println("${s} / ${int.to_string(list.len(d))}")
}
"#;

const BORROWED_TUPLE_KEPT: &str = r#"
fn main() -> Unit = {
  let r: (String, Int) = ("two", 2)
  let d = list.filter(list.update([("a", 1), ("b", 2)], 0, ((t) => r)), ((y) => true))
  println("${r} / ${int.to_string(list.len(d))}")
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
fn a_borrowed_tuple_result_survives_the_element_being_dropped() {
    if !wasmtime_available() {
        return;
    }
    assert_eq!(agree(BORROWED_TUPLE, "borrowed (String,Int)").trim(), r#"("two", 2) / 0"#);
}

#[test]
fn a_borrowed_option_string_result_survives_the_element_being_dropped() {
    if !wasmtime_available() {
        return;
    }
    assert_eq!(agree(BORROWED_OPTION_STR, "borrowed Option[String]").trim(), r#"some("s") / 0"#);
}

#[test]
fn a_borrowed_tuple_result_survives_the_element_being_kept() {
    if !wasmtime_available() {
        return;
    }
    assert_eq!(agree(BORROWED_TUPLE_KEPT, "borrowed (String,Int) kept").trim(), r#"("two", 2) / 2"#);
}

#[test]
fn a_fresh_tail_is_left_alone() {
    if !wasmtime_available() {
        return;
    }
    assert_eq!(agree(FRESH_TUPLE, "fresh (String,Int)").trim(), "6 / 0");
    assert_eq!(agree(FRESH_OPTION_STR, "fresh Option[String]").trim(), "7 / 0");
}
