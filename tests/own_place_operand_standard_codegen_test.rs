use std::path::PathBuf;
use std::process::Command;

const OFF_THE_VERIFIED_RENDER: &str = r#"type Holder = { buf: Bytes, n: Int }

fn first(h: Holder) -> Int = h.n * 1000 + bytes.to_list(h.buf)[0]
"#;

fn run(tag: &str, body: &str, target: Option<&str>) -> (bool, String) {
    let dir: PathBuf = std::env::temp_dir().join(format!("almide-own-place-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("mkdir");
    std::fs::write(dir.join("main.almd"), format!("{OFF_THE_VERIFIED_RENDER}\n{body}")).expect("write program");
    let mut args = vec!["run", "main.almd"];
    if let Some(t) = target {
        args.extend(["--target", t]);
    }
    let out = Command::new(env!("CARGO_BIN_EXE_almide")).args(&args).current_dir(&dir).output().expect("spawn almide");
    let _ = std::fs::remove_dir_all(&dir);
    (out.status.success(), format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)))
}

const MAP_VALUE: &str = r#"fn grow(mut m: Map[String, Int], k: String) -> Int = {
  m[k] = 1
  map.len(m)
}

fn main() -> Unit = {
  var m: Map[String, Int] = ["a": 0]
  m["a"] = grow(m, "b")
  println("${map.len(m)} ${map.get(m, "a") ?? -1}")
  println("${first(Holder { buf: bytes.from_list([7]), n: 1 })}")
}
"#;

const MAP_KEY: &str = r#"fn growk(mut m: Map[String, Int], k: String) -> String = {
  m[k] = 1
  "k${map.len(m)}"
}

fn main() -> Unit = {
  var mk: Map[String, Int] = ["a": 0]
  mk[growk(mk, "b")] = 5
  println("${map.len(mk)} ${map.get(mk, "k2") ?? -1}")
  println("${first(Holder { buf: bytes.from_list([7]), n: 1 })}")
}
"#;

const RECORD_FIELD: &str = r#"type Bag = { items: List[Int], n: Int }

fn bump(mut b: Bag) -> Int = {
  b.items = b.items + [9]
  list.len(b.items)
}

fn main() -> Unit = {
  var b = Bag { items: [1], n: 0 }
  b.n = bump(b)
  println("${b.n} ${list.len(b.items)}")
  println("${first(Holder { buf: bytes.from_list([7]), n: 1 })}")
}
"#;

#[test]
fn an_operand_that_writes_its_own_target_builds_and_matches_wasm_on_the_standard_codegen() {
    for (tag, src) in [("map-value", MAP_VALUE), ("map-key", MAP_KEY), ("record-field", RECORD_FIELD)] {
        let (ok, native) = run(&format!("{tag}-native"), src, None);
        assert!(ok, "{tag}: native did not build or run:\n{native}");
        let (ok, wasm) = run(&format!("{tag}-wasm"), src, Some("wasm"));
        assert!(ok, "{tag}: wasm did not run:\n{wasm}");
        assert_eq!(native, wasm, "{tag}: native and wasm disagree");
    }
}
