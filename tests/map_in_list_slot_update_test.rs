use std::process::Command;
use std::time::{Duration, Instant};

const SOURCE: &str = r#"type J =
  | N
  | F(Float)
  | O(Map[String, J])

fn write(mut slots: List[J], k: String, v: J) -> Unit = match slots[0] {
  O(m) => {
    slots[0] = N
    var out = m
    out[k] = v
    slots[0] = O(out)
  },
  _ => (),
}

fn size(v: J) -> Int = match v {
  O(m) => map.len(m),
  _ => -1,
}

fn at(v: J, k: String) -> Float = match v {
  O(m) => match map.get(m, k) {
    some(F(x)) => x,
    _ => -1.0,
  },
  _ => -2.0,
}

effect fn main() -> Unit = {
  var slots = [O([:])]
  for i in 0..<20000 {
    write(slots, "k" + int.to_string(i), F(1.0))
  }
  let held = slots[0]
  for i in 0..<20000 {
    write(slots, "k" + int.to_string(i), F(2.0))
  }
  write(slots, "new", N)
  println("${size(slots[0])} ${size(held)} ${at(slots[0], "k19999")} ${at(held, "k19999")}")
}
"#;

const EXPECTED: &str = "20001 20000 2 1\n";

#[test]
fn a_map_kept_in_a_list_slot_is_changed_without_copying_it() {
    let dir = tempfile::tempdir().expect("scratch");
    let file = dir.path().join("slot.almd");
    std::fs::write(&file, SOURCE).expect("source");
    let exe = dir.path().join("slot");
    let almide = || Command::new(env!("CARGO_BIN_EXE_almide"));
    let build = almide().arg("build").arg(&file).arg("-o").arg(&exe).arg("--release").output().expect("build");
    assert!(build.status.success(), "{}", String::from_utf8_lossy(&build.stderr));
    let t = Instant::now();
    let native = Command::new(&exe).output().expect("run artifact");
    let took = t.elapsed();
    assert_eq!(String::from_utf8_lossy(&native.stdout), EXPECTED, "native");
    assert!(took < Duration::from_secs(1), "40000 writes took {took:?}: the whole map is copied per write again");
    let wasm = almide().arg("run").arg(&file).args(["--target", "wasm"]).output().expect("wasm run");
    assert_eq!(String::from_utf8_lossy(&wasm.stdout), EXPECTED, "wasm");
}
