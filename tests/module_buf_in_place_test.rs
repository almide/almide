use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const MIXED: &str = "var B: Buf = bytes.buf(SIZE)\n\nfn mixed(rounds: Int) -> Int = {\n  var s = 0\n  for r in 0..<rounds {\n    for i in 0..<8192 {\n      let at = i * 8\n      bytes.put_int(B, at, bytes.get_int(B, at, I64Le) + i + r, I64Le)\n    }\n    s = s + bytes.get_int(B, (r % 8192) * 8, I64Le)\n  }\n  s\n}\n\neffect fn main() -> Unit = println(\"mixed ${mixed(2)}\")\n";

fn almide() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_almide"))
}

fn run(dir: &Path, envs: &[(&str, &Path)], args: &[&str]) -> Output {
    let mut c = Command::new(almide());
    c.current_dir(dir).args(args);
    for (k, v) in envs {
        c.env(k, v);
    }
    c.output().expect("almide runs")
}

fn text(o: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
}

#[test]
fn a_module_level_buf_read_then_written_is_written_in_place_on_native() {
    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("mixed.almd");
    std::fs::write(&f, MIXED.replace("SIZE", "1048576")).unwrap();
    let f = f.to_str().unwrap();
    let project = dir.path().join("proj");
    let native = run(dir.path(), &[("ALMIDE_RUN_PROJECT_DIR", &project)], &["run", f]);
    assert!(native.status.success(), "{}", text(&native));
    assert_eq!(String::from_utf8_lossy(&native.stdout), "mixed 3\n");
    let wasm = run(dir.path(), &[], &["run", f, "--target", "wasm"]);
    assert!(wasm.status.success(), "{}", text(&wasm));
    assert_eq!(String::from_utf8_lossy(&wasm.stdout), "mixed 3\n");
    let rendered = std::fs::read_to_string(project.join("src/main.rs")).expect("the native render");
    let lines: Vec<&str> = rendered.lines().collect();
    let takes: Vec<usize> = (0..lines.len()).filter(|&i| lines[i].contains("ALMD_HSLOT_0.with(|s| { let mut c = s.borrow_mut(); match std::rc::Rc::get_mut(&mut c) { Some(v) => std::mem::take(v)")).collect();
    assert!(!takes.is_empty(), "no take of the slot in the render:\n{rendered}");
    for t in takes {
        assert!(lines[t - 1].trim_start().starts_with("drop(v") && lines[t - 1].trim_end().ends_with("_rc);"), "the read snapshot is still held at the take, which copies the whole Buf:\n{}\n{}", lines[t - 1], lines[t]);
    }
}

#[test]
fn a_module_level_buf_is_not_lent_to_a_fn_that_reaches_it_by_name() {
    let dir = tempfile::tempdir().unwrap();
    for (name, src, refused) in [
        ("direct.almd", "var B: Buf = bytes.buf(8)\n\nfn both(mut m: Buf) -> Int = {\n  bytes.put_int(m, 0, 1, U8)\n  bytes.get_int(B, 0, U8)\n}\n\neffect fn main() -> Unit = println(int.to_string(both(B)))\n", Some("lent to `both`")),
        ("through.almd", "var B: Buf = bytes.buf(8)\n\nfn peek() -> Int = bytes.get_int(B, 0, U8)\n\nfn deep(mut m: Buf) -> Int = {\n  bytes.put_int(m, 0, 1, U8)\n  peek()\n}\n\neffect fn main() -> Unit = println(int.to_string(deep(B)))\n", Some("lent to `deep`")),
        ("piped.almd", "var B: Buf = bytes.buf(8)\n\nfn both(mut m: Buf) -> Int = {\n  bytes.put_int(m, 0, 1, U8)\n  bytes.get_int(B, 0, U8)\n}\n\neffect fn main() -> Unit = println(int.to_string(B |> both()))\n", Some("lent to `both`")),
        ("apart.almd", "var B: Buf = bytes.buf(8)\n\nfn bump(mut m: Buf, at: Int) -> Unit = bytes.put_int(m, at, bytes.get_int(m, at, U8) + 1, U8)\n\neffect fn main() -> Unit = {\n  bump(B, 0)\n  B |> bump(1)\n  println(int.to_string(bytes.get_int(B, 0, U8) + bytes.get_int(B, 1, U8)))\n}\n", None),
    ] {
        let f = dir.path().join(name);
        std::fs::write(&f, src).unwrap();
        let o = run(dir.path(), &[], &["check", f.to_str().unwrap()]);
        match refused {
            Some(said) => assert!(!o.status.success() && text(&o).contains("error[E132]") && text(&o).contains(said), "{name}: {}", text(&o)),
            None => {
                assert!(o.status.success(), "{name}: {}", text(&o));
                for target in ["rust", "wasm"] {
                    let r = run(dir.path(), &[], &["run", f.to_str().unwrap(), "--target", target]);
                    assert_eq!(String::from_utf8_lossy(&r.stdout), "2\n", "{name} {target}: {}", text(&r));
                }
            }
        }
    }
}

#[test]
fn a_name_that_shadows_a_module_level_buf_does_not_refuse_the_lend() {
    let dir = tempfile::tempdir().unwrap();
    for (name, put) in [
        ("param", "fn put(mut b: Buf, x: Int) -> Unit = bytes.push(b, x)"),
        ("let", "fn put(mut o: Buf, x: Int) -> Unit = {\n  let b = x\n  bytes.push(o, b)\n}"),
        ("lambda", "fn put(mut o: Buf, x: Int) -> Unit = bytes.push(o, list.fold([x], 0, (b, y) => b + y))"),
        ("tuple", "fn put(mut o: Buf, x: Int) -> Unit = bytes.push(o, list.fold(list.map([(x, 0)], ((b, y)) => b + y), 0, (s, y) => s + y))"),
        ("match", "fn put(mut o: Buf, x: Int) -> Unit = match some(x) {\n  some(b) => bytes.push(o, b),\n  none => (),\n}"),
        ("for", "fn put(mut o: Buf, x: Int) -> Unit = {\n  for b in x..<x + 1 {\n    bytes.push(o, b)\n  }\n}"),
        ("fnname", "fn peek() -> Int = bytes.len(b)\n\nfn put(mut o: Buf, peek: Int) -> Unit = bytes.push(o, peek)"),
    ] {
        let f = dir.path().join(format!("{name}.almd"));
        std::fs::write(&f, format!("var b: Buf = bytes.buf(1)\n\n{put}\n\neffect fn main() -> Unit = {{\n  put(b, 3)\n  println(\"${{bytes.to_list(b)}}\")\n}}\n")).unwrap();
        for target in ["rust", "wasm"] {
            let r = run(dir.path(), &[], &["run", f.to_str().unwrap(), "--target", target]);
            assert_eq!(String::from_utf8_lossy(&r.stdout), "[0, 3]\n", "{name} {target}: {}", text(&r));
        }
    }
}

#[test]
fn a_module_level_buf_is_not_lent_where_a_function_value_or_a_later_name_reaches_it() {
    let dir = tempfile::tempdir().unwrap();
    let peek = "fn peek(i: Int) -> Int = bytes.get_int(b, 0, U8) + i\n\n";
    let deep = "fn deep(mut m: Buf, f: (Int) -> Int) -> Int = {\n  bytes.put_int(m, 0, 1, U8)\n  f(0)\n}\n\n";
    for (name, body) in [
        ("mapped", format!("{peek}fn all(mut m: Buf) -> List[Int] = {{\n  bytes.put_int(m, 0, 1, U8)\n  list.map([0], peek)\n}}\n\neffect fn main() -> Unit = println(\"${{all(b)}}\")\n")),
        ("passed", format!("{peek}{deep}effect fn main() -> Unit = println(\"${{deep(b, peek)}}\")\n")),
        ("lambda", format!("{deep}effect fn main() -> Unit = println(\"${{deep(b, (i) => bytes.get_int(b, 0, U8) + i)}}\")\n")),
        ("nested", format!("{peek}{deep}effect fn main() -> Unit = println(\"${{deep(b, (i) => peek(i))}}\")\n")),
        ("kept", format!("{peek}{deep}effect fn main() -> Unit = {{\n  let f = (i: Int) => peek(i)\n  println(\"${{deep(b, f)}}\")\n}}\n")),
        ("received", format!("{peek}{deep}fn run(f: (Int) -> Int) -> Int = deep(b, f)\n\neffect fn main() -> Unit = println(\"${{run(peek)}}\")\n")),
        ("made", format!("{deep}fn made() -> (Int) -> Int = (i) => bytes.get_int(b, 0, U8) + i\n\neffect fn main() -> Unit = println(\"${{deep(b, made())}}\")\n")),
        ("before", "fn both(mut m: Buf) -> Int = {\n  bytes.put_int(m, 0, 1, U8)\n  let n = bytes.get_int(b, 0, U8)\n  let b = n\n  b\n}\n\neffect fn main() -> Unit = println(\"${both(b)}\")\n".to_string()),
        ("inner", "fn both(mut m: Buf) -> Int = {\n  bytes.put_int(m, 0, 1, U8)\n  bytes.get_int(b, 0, U8)\n}\n\neffect fn main() -> Unit = {\n  println(\"${list.map([1], (b) => b + 1)}\")\n  println(\"${both(b)}\")\n}\n".to_string()),
        ("assigned", "fn both(mut m: Buf) -> Unit = {\n  bytes.put_int(m, 0, 1, U8)\n  b = bytes.buf(1)\n}\n\neffect fn main() -> Unit = both(b)\n".to_string()),
    ] {
        let f = dir.path().join(format!("{name}.almd"));
        std::fs::write(&f, format!("var b: Buf = bytes.buf(8)\n\n{body}")).unwrap();
        let o = run(dir.path(), &[], &["check", f.to_str().unwrap()]);
        assert!(!o.status.success() && text(&o).contains("error[E132]: the module-level Buf `b` is lent to"), "{name}: {}", text(&o));
    }
}

#[test]
fn a_module_level_buf_is_lent_beside_a_function_that_does_not_reach_it() {
    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("beside.almd");
    std::fs::write(&f, "var b: Buf = bytes.buf(8)\n\nfn deep(mut m: Buf, f: (Int) -> Int) -> Unit = bytes.put_int(m, 0, f(1), U8)\n\nfn plus(b: Int) -> Int = b + 1\n\nfn sent(f: (Int) -> Int) -> Unit = deep(b, f)\n\neffect fn main() -> Unit = {\n  sent(plus)\n  deep(b, plus)\n  deep(b, (b) => b + bytes.len(bytes.zeros(2)))\n  println(\"${bytes.get_int(b, 0, U8)}\")\n}\n").unwrap();
    for target in ["rust", "wasm"] {
        let r = run(dir.path(), &[], &["run", f.to_str().unwrap(), "--target", target]);
        assert_eq!(String::from_utf8_lossy(&r.stdout), "3\n", "{target}: {}", text(&r));
    }
}
