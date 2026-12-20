use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const FLAG: &str = "--allow-incomplete-verification";

const PROGRAM: &str = r#"import mem

fn fill(mut m: Mem, n: Int) -> Unit = {
  for i in 0..<n {
    mem.put_int(m, i * 8, i * i, I64Le)
  }
}

fn total(m: Mem, n: Int) -> Int = {
  var s = 0
  for i in 0..<n {
    s = s + mem.get_int(m, i * 8, I64Le)
  }
  s
}

effect fn main() -> Unit = {
  var m = mem.reserve(1)
  fill(m, 100)
  println(int.to_string(total(m, 100)))
  println(if mem.grow(m, 2) then int.to_string(mem.len(m)) else "no")
  println(if mem.grow(m, 70000) then "grew" else "kept")
  mem.put_int(m, 70000, -2, I16Be)
  println("${mem.get_int(m, 70000, I16Be)} ${mem.get_int(m, 70000, U16Be)} ${mem.get_int(m, 70001, I8)}")
  mem.put_int(m, 70010, 4294967295, U32Le)
  println("${mem.get_int(m, 70010, I32Le)} ${mem.get_int(m, 70010, U32Le)}")
  mem.copy_within(m, 0, 100000, 16)
  println(int.to_string(mem.get_int(m, 100008, I64Le)))
  mem.discard(m, 100000, 16)
  println(int.to_string(mem.get_int(m, 100008, I64Le)))
  let b = mem.copy_to(m, 8, 16)
  println(int.to_string(bytes.get_int(b, 8, I64Le)))
  mem.copy_from(m, 150000, b)
  println(int.to_string(mem.get_int(m, 150008, I64Le)))
  var into = bytes.buf(8)
  mem.copy_into(m, 16, into, 0, 8)
  println(int.to_string(bytes.get_int(into, 0, I64Le)))
  println(match mem.try_get_int(m, mem.len(m) - 4, I64Le) { some(v) => int.to_string(v), none => "none" })
  println(match mem.try_get_int(m, -1, U8) { some(v) => int.to_string(v), none => "none" })
}
"#;

const EXPECTED: &str = "328350\n196608\nkept\n-2 65534 -2\n-1 4294967295\n1\n0\n4\n4\n4\nnone\nnone\n";

fn almide() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_almide"))
}

fn write(dir: &Path, name: &str, src: &str) -> PathBuf {
    let f = dir.join(name);
    std::fs::write(&f, src).unwrap();
    f
}

fn run(dir: &Path, args: &[&str]) -> Output {
    Command::new(almide()).current_dir(dir).args(args).output().expect("almide runs")
}

fn text(o: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
}

fn memories(wasm: &[u8]) -> (Vec<(u64, Option<u64>, bool)>, Vec<(String, u32)>) {
    let (mut mems, mut exports) = (Vec::new(), Vec::new());
    for p in wasmparser::Parser::new(0).parse_all(wasm) {
        match p.unwrap() {
            wasmparser::Payload::MemorySection(r) => {
                for m in r {
                    let m = m.unwrap();
                    mems.push((m.initial, m.maximum, m.memory64));
                }
            }
            wasmparser::Payload::ExportSection(r) => {
                for e in r {
                    let e = e.unwrap();
                    if e.kind == wasmparser::ExternalKind::Memory {
                        exports.push((e.name.to_string(), e.index));
                    }
                }
            }
            _ => {}
        }
    }
    (mems, exports)
}

#[test]
fn a_mem_reads_back_what_it_wrote_alike_on_native_and_wasm() {
    let dir = tempfile::tempdir().unwrap();
    let f = write(dir.path(), "a.almd", PROGRAM);
    let f = f.to_str().unwrap();
    let native = run(dir.path(), &["run", f]);
    assert!(native.status.success(), "{}", text(&native));
    assert_eq!(String::from_utf8_lossy(&native.stdout), EXPECTED);
    let wasm = run(dir.path(), &["run", f, "--target", "wasm", FLAG]);
    assert!(wasm.status.success(), "{}", text(&wasm));
    assert_eq!(String::from_utf8_lossy(&wasm.stdout), EXPECTED);
}

#[test]
fn a_wasm_mem_is_a_second_memory_exported_as_mem_and_outside_the_certificate() {
    let dir = tempfile::tempdir().unwrap();
    let f = write(dir.path(), "a.almd", PROGRAM);
    let f = f.to_str().unwrap();
    let refused = run(dir.path(), &["build", f, "--target", "wasm", "-o", "a.wasm"]);
    assert!(!refused.status.success(), "{}", text(&refused));
    assert!(text(&refused).contains("UNCERTIFIED  main: mem:second-memory"), "{}", text(&refused));
    assert!(!dir.path().join("a.wasm").exists());
    let built = run(dir.path(), &["build", f, "--target", "wasm", "-o", "a.wasm", FLAG]);
    assert!(built.status.success(), "{}", text(&built));
    let (mems, exports) = memories(&std::fs::read(dir.path().join("a.wasm")).unwrap());
    assert_eq!(mems.len(), 2, "{mems:?}");
    assert_eq!(mems[1], (0, Some(65536), false), "{mems:?}");
    assert!(exports.contains(&("memory".to_string(), 0)) && exports.contains(&("mem".to_string(), 1)), "{exports:?}");

    let plain = write(dir.path(), "plain.almd", "effect fn main() -> Unit = println(\"plain\")\n");
    let built = run(dir.path(), &["build", plain.to_str().unwrap(), "--target", "wasm", "-o", "plain.wasm"]);
    assert!(built.status.success(), "{}", text(&built));
    let (mems, exports) = memories(&std::fs::read(dir.path().join("plain.wasm")).unwrap());
    assert_eq!(mems.len(), 1, "a program with no Mem keeps one memory: {mems:?}");
    assert_eq!(exports, vec![("memory".to_string(), 0)]);
}

#[test]
fn a_second_reserve_and_an_access_outside_the_mem_stop_on_both_targets() {
    let dir = tempfile::tempdir().unwrap();
    for (name, src, said) in [
        ("twice.almd", "import mem\n\neffect fn main() -> Unit = {\n  var a = mem.reserve(1)\n  var b = mem.reserve(1)\n  println(int.to_string(mem.len(a) + mem.len(b)))\n}\n", "a program reserves its Mem once"),
        ("zero.almd", "import mem\n\neffect fn main() -> Unit = {\n  var a = mem.reserve(0)\n  println(int.to_string(mem.len(a)))\n}\n", "pages is outside 1..=65536"),
        ("past.almd", "import mem\n\neffect fn main() -> Unit = {\n  var m = mem.reserve(1)\n  mem.put_int(m, 65532, 1, I64Le)\n  println(\"wrote\")\n}\n", "mem.put_int(.., I64Le): 8-byte access at 65532 is out of range for length 65536"),
    ] {
        let f = write(dir.path(), name, src);
        let f = f.to_str().unwrap();
        for args in [vec!["run", f], vec!["run", f, "--target", "wasm", FLAG]] {
            let o = run(dir.path(), &args);
            assert!(!o.status.success(), "{name} {args:?}: {}", text(&o));
            assert!(text(&o).contains(said), "{name} {args:?}: {}", text(&o));
            assert!(!String::from_utf8_lossy(&o.stdout).contains("wrote"), "{name} {args:?}");
        }
    }
}

#[test]
fn a_mem_is_owned_like_a_buf_and_is_not_bytes() {
    let dir = tempfile::tempdir().unwrap();
    for (name, src, code) in [
        ("alias.almd", "import mem\n\neffect fn main() -> Unit = {\n  var m = mem.reserve(1)\n  let n = m\n  mem.put_int(m, 0, 1, U8)\n  println(int.to_string(mem.get_int(n, 0, U8)))\n}\n", "E133"),
        ("capture.almd", "import mem\n\neffect fn main() -> Unit = {\n  var m = mem.reserve(1)\n  let f = () => mem.len(m)\n  println(int.to_string(f()))\n}\n", "E132"),
        ("as_bytes.almd", "import mem\n\neffect fn main() -> Unit = {\n  var m = mem.reserve(1)\n  println(int.to_string(bytes.len(m)))\n}\n", "error["),
    ] {
        let f = write(dir.path(), name, src);
        let o = run(dir.path(), &["check", f.to_str().unwrap()]);
        assert!(!o.status.success() && text(&o).contains(code), "{name}: {}", text(&o));
    }
}

#[test]
fn a_module_level_mem_is_written_and_read_in_order_by_the_mem_functions_alone() {
    let dir = tempfile::tempdir().unwrap();
    let src = "import mem\n\nvar FRAMES: Mem = mem.reserve(1)\n\nfn put(at: Int, v: Int) -> Unit = mem.put_int(FRAMES, at, v, I64Le)\n\nfn before() -> Int = {\n  var s = 0\n  for i in 0..<4 {\n    put(0, i + 10)\n    s = s + mem.get_int(FRAMES, 0, I64Le)\n  }\n  s\n}\n\nfn after() -> Int = {\n  var s = 0\n  var i = 0\n  while i < 4 {\n    s = s + mem.get_int(FRAMES, 8, I64Le)\n    put(8, i + 10)\n    i = i + 1\n  }\n  s\n}\n\neffect fn main() -> Unit = println(\"${before()} ${after()}\")\n";
    let f = write(dir.path(), "frames.almd", src);
    let f = f.to_str().unwrap();
    for args in [vec!["run", f], vec!["run", f, "--target", "wasm", FLAG]] {
        let o = run(dir.path(), &args);
        assert!(o.status.success(), "{args:?}: {}", text(&o));
        assert_eq!(String::from_utf8_lossy(&o.stdout), "46 33\n", "{args:?}");
    }
    let lent = write(dir.path(), "lent.almd", "import mem\n\nvar FRAMES: Mem = mem.reserve(1)\n\nfn both(mut m: Mem) -> Int = {\n  mem.put_int(m, 0, 7, U8)\n  mem.get_int(FRAMES, 0, U8)\n}\n\neffect fn main() -> Unit = println(int.to_string(both(FRAMES)))\n");
    let o = run(dir.path(), &["check", lent.to_str().unwrap()]);
    assert!(!o.status.success() && text(&o).contains("the module-level Mem `FRAMES` is lent here to a function that is not a `mem` function"), "{}", text(&o));
}
