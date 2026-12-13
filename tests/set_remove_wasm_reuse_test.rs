use std::process::Command;

const SOURCE: &str = r#"effect fn main() -> Unit = {
  var s: Set[Int] = list.range(0, 40000) |> set.from_list
  let before = s
  var i = 0
  while i < 40000 {
    s = set.remove(s, i * 2)
    i = i + 1
  }
  s = set.remove(s, -1)
  println("${set.len(s)} ${set.contains(s, 1)} ${set.contains(s, 2)} ${set.contains(s, 39999)} ${set.len(before)} ${set.contains(before, 2)}")
  var t: Set[String] = set.from_list(["a", "b", "c"])
  let keep = t
  t = set.remove(t, "b")
  t = set.remove(t, "zz")
  t = set.insert(t, "d")
  println("${set.to_list(t)} ${set.to_list(keep)} ${set.contains(t, "b")}")
}
"#;

const EXPECTED: &str = "20000 true false true 40000 true\n[\"a\", \"c\", \"d\"] [\"a\", \"b\", \"c\"] false\n";

fn almide() -> Command {
    Command::new(env!("CARGO_BIN_EXE_almide"))
}

#[test]
fn set_remove_rebind_reuses_the_dying_set_on_wasm() {
    let dir = tempfile::tempdir().expect("scratch");
    let file = dir.path().join("remove.almd");
    std::fs::write(&file, SOURCE).expect("source");

    let native = almide().arg("run").arg(&file).output().expect("native run");
    assert!(native.status.success(), "{}", String::from_utf8_lossy(&native.stderr));
    assert_eq!(String::from_utf8_lossy(&native.stdout), EXPECTED, "native");

    let wasm = almide()
        .arg("run")
        .arg(&file)
        .args(["--target", "wasm"])
        .env("ALMIDE_WASM_ALLOC_COUNT", "1")
        .output()
        .expect("wasm run");
    assert!(wasm.status.success(), "{}", String::from_utf8_lossy(&wasm.stderr));
    assert_eq!(String::from_utf8_lossy(&wasm.stdout), EXPECTED, "wasm");
    let counts = String::from_utf8_lossy(&wasm.stderr);
    let field = |k: &str| -> u64 {
        counts
            .split_whitespace()
            .find_map(|w| w.strip_prefix(k)?.parse().ok())
            .unwrap_or_else(|| panic!("no {k} in {counts}"))
    };
    assert_eq!(field("live="), 0, "{counts}");
    let bytes = field("bytes=");
    assert!(bytes < 50_000_000, "wasm set.remove rebind allocated {bytes} bytes — copying per step? {counts}");
}
