use std::process::Command;

const TUPLE_KEY: &str = r#"
effect fn main() -> Unit = {
  let entries = [("pear", 2), ("fig", 3), ("apple", 2), ("date", 1)]
  for (w, c) in entries |> list.sort_by(((w, c)) => (0 - c, w)) {
    println("${w} ${c}")
  }
}
"#;

const LIST_KEY: &str = r#"
effect fn main() -> Unit = {
  let entries = [("pear", 2), ("fig", 3), ("apple", 2), ("date", 1)]
  for (w, c) in entries |> list.sort_by(((w, c)) => [0 - c, string.len(w)]) {
    println("${w} ${c}")
  }
}
"#;

const OPTION_KEY_SCALAR_ELEM: &str = r#"
effect fn main() -> Unit = {
  for n in [3, 1, 4, 1, 5] |> list.sort_by((x) => (if x > 2 then some(0 - x) else none)) {
    println("${n}")
  }
}
"#;

fn almide_bin() -> &'static str {
    env!("CARGO_BIN_EXE_almide")
}

fn wasmtime_available() -> bool {
    Command::new("wasmtime").arg("--version").output().is_ok_and(|o| o.status.success())
}

fn agree_on_the_structural_leg(program: &str, label: &str) -> String {
    let dir = tempfile::tempdir().expect("tempdir");
    let source = dir.path().join("main.almd");
    std::fs::write(&source, program).expect("source");
    let mut native_stdout: Option<String> = None;
    for target in ["rust", "wasm"] {
        let artifact = dir.path().join(if target == "rust" { "native" } else { "m.wasm" });
        let mut build = Command::new(almide_bin());
        build
            .args([
                "build",
                source.to_str().expect("path"),
                "--target",
                target,
                "-o",
                artifact.to_str().expect("path"),
            ])
            .env_remove("ALMIDE_COMPONENT_P3");
        let built = build.output().expect("build");
        assert!(
            built.status.success(),
            "{label}/{target} build failed:\n{}",
            String::from_utf8_lossy(&built.stderr)
        );
        if target == "wasm" {
            let report = String::from_utf8_lossy(&built.stdout).to_string()
                + &String::from_utf8_lossy(&built.stderr);
            assert!(
                report.contains("structural leg"),
                "{label}: the wasm build did not take the structural leg — it reported:\n{report}"
            );
        }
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
            "{label}/{target} exited {:?}:\n{}",
            out.status.code(),
            String::from_utf8_lossy(&out.stderr)
        );
        let stdout = String::from_utf8_lossy(&out.stdout).to_string();
        match &native_stdout {
            Some(native) => assert_eq!(
                &stdout, native,
                "{label}: the wasm leg answered differently from native"
            ),
            None => native_stdout = Some(stdout),
        }
    }
    native_stdout.expect("one leg ran")
}

#[test]
fn a_tuple_sort_key_orders_the_same_on_both_legs() {
    if !wasmtime_available() {
        eprintln!("wasmtime unavailable — skipping");
        return;
    }
    let out = agree_on_the_structural_leg(TUPLE_KEY, "tuple key");
    assert_eq!(out, "fig 3\napple 2\npear 2\ndate 1\n", "count DESC then word ASC");
}

#[test]
fn a_nested_list_sort_key_orders_the_same_on_both_legs() {
    if !wasmtime_available() {
        eprintln!("wasmtime unavailable — skipping");
        return;
    }
    let out = agree_on_the_structural_leg(LIST_KEY, "list key");
    assert_eq!(out, "fig 3\npear 2\napple 2\ndate 1\n", "lexicographic by [-count, len]");
}

#[test]
fn an_option_sort_key_over_scalar_elements_orders_the_same_on_both_legs() {
    if !wasmtime_available() {
        eprintln!("wasmtime unavailable — skipping");
        return;
    }
    let out = agree_on_the_structural_leg(OPTION_KEY_SCALAR_ELEM, "option key");
    assert_eq!(out, "1\n1\n5\n4\n3\n", "none < some, some by payload");
}

const REPEATED_TUPLE_KEY_SORTS: &str = r#"
fn round(xs: List[(String, Int)], i: Int) -> Int = {
  let s = xs |> list.sort_by(((w, c)) => (0 - c + i % 3, w))
  match list.get(s, 0) {
    some((w, c)) => c + string.len(w),
    none => 0,
  }
}

fn go(xs: List[(String, Int)], i: Int, acc: Int) -> Int =
  if i <= 0 then acc else go(xs, i - 1, acc + round(xs, i))

effect fn main() -> Unit = {
  let xs = list.range(0, 200) |> list.map((n) => ("w${int.to_string(n % 17)}", n % 7))
  println("${go(xs, 50, 0)}")
}
"#;

#[test]
fn the_cached_compound_keys_are_released_exactly_once() {
    if !wasmtime_available() {
        eprintln!("wasmtime unavailable — skipping");
        return;
    }
    let out = agree_on_the_structural_leg(
        REPEATED_TUPLE_KEY_SORTS,
        "repeated tuple-key sorts under the double-free trap",
    );
    assert_eq!(out, "400\n", "50 rounds x (c=6 + len(\"w0\")=2): the max count, ties broken by the word");
}
