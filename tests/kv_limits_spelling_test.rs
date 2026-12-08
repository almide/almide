//! The spelling the docs teach for a bounded store — its limits written in
//! the call, as a spread over the default:
//! `kv.store_with_limits(name, { ...kv.limits(), max_keys: 2 })` — on native
//! and on the embedded wasm host, which must print the same lines.
//!
//! The `spec/` fixtures build their limits in a fn instead. The certified
//! lowering takes a spread over a call only where a `let` binds it (#4999),
//! and `spec/` is the corpus that lowering is measured on, so the taught
//! spelling runs here: at the top level, for both kinds of store, and inside
//! a fn.

use std::process::Command;

/// `ALMIDE_BIN` lets the cells run against another build; the default is this
/// workspace's binary.
fn almide() -> String {
    std::env::var("ALMIDE_BIN").unwrap_or_else(|_| env!("CARGO_BIN_EXE_almide").to_string())
}

const PROGRAM: &str = r#"import kv
import secret

let small = kv.store_with_limits("small", { ...kv.limits(), max_keys: 2, max_value_bytes: 4 })

let tiny = kv.secrets_with_limits("tiny", { ...kv.limits(), max_keys: 1 })

fn shown[T](r: Result[T, String]) -> String = match r {
  ok(_) => "ok",
  err(e) => "err ${e}",
}

effect fn main() -> Unit = {
  println("the first key: ${shown(kv.set(small, "a", "1"))}")
  println("a value of 5 bytes: ${shown(kv.set(small, "b", "12345"))}")
  println("the second key: ${shown(kv.set(small, "b", "2"))}")
  println("a third key: ${shown(kv.set(small, "c", "3"))}")
  println("the first secret: ${shown(kv.set_secret(tiny, "a", secret.new("1")))}")
  println("a second secret: ${shown(kv.set_secret(tiny, "b", secret.new("2")))}")
  let narrow = kv.store_with_limits("narrow", { ...kv.limits(), max_key_bytes: 1 })
  println("a key of 2 bytes in a store named in a fn: ${shown(kv.set(narrow, "ab", "v"))}")
  println("a key of 1 byte in it: ${shown(kv.set(narrow, "a", "v"))}")
}
"#;

const EXPECTED: &str = "the first key: ok
a value of 5 bytes: err kv: the value is longer than the store's max_value_bytes
the second key: ok
a third key: err kv: the store is full (max_keys)
the first secret: ok
a second secret: err kv: the store is full (max_keys)
a key of 2 bytes in a store named in a fn: err kv: the key is longer than the store's max_key_bytes
a key of 1 byte in it: ok
";

fn run(extra: &[&str]) -> (bool, String) {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("main.almd"), PROGRAM).expect("write");
    let mut args = vec!["run", "main.almd"];
    args.extend_from_slice(extra);
    let out = Command::new(almide()).current_dir(dir.path()).args(&args).output().expect("run almide");
    (out.status.success(), format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)))
}

#[test]
fn limits_spread_over_the_default_in_the_call_hold_the_store_on_native() {
    let (ok, out) = run(&[]);
    assert!(ok, "the program did not run:\n{out}");
    assert_eq!(out, EXPECTED);
}

#[test]
fn limits_spread_over_the_default_in_the_call_hold_the_store_on_the_embedded_wasm_host() {
    let (ok, out) = run(&["--target", "wasm"]);
    assert!(ok, "the program did not run:\n{out}");
    assert_eq!(out, EXPECTED);
}
