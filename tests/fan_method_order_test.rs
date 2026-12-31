use std::process::Command;

const WRITES: &str = r#"import env
import fs

protocol Keep {
  effect fn keep(s: Self) -> Result[Unit, String]
}

type Box: Keep = { n: Int }

effect fn Box.keep(b: Box) -> Result[Unit, String] = fs.append_text("out.txt", "${b.n}")

effect fn put[T: Keep](t: T) -> Result[Unit, String] = t.keep()

effect fn dotted(n: Int) -> Result[Unit, String] = {
  env.sleep_ms(200 - n * 40)
  let b = Box { n: n }
  b.keep()
}

effect fn named(n: Int) -> Result[Unit, String] = {
  env.sleep_ms(200 - n * 40)
  Box.keep(Box { n: n })
}

effect fn generic(n: Int) -> Result[Unit, String] = {
  env.sleep_ms(200 - n * 40)
  put(Box { n: n })
}

effect fn main() -> Unit = {
  fs.write_text("out.txt", "")!
  fan.map([1, 2, 3, 4], dotted)!
  fan.map([1, 2, 3, 4], named)!
  fan.map([1, 2, 3, 4], generic)!
  let _ = fan { dotted(1), dotted(2), dotted(3) }
  println(fs.read_text("out.txt")!)
}
"#;

const WAITS: &str = r#"import datetime
import env

type Box = { n: Int }

effect fn Box.rest(b: Box) -> Result[Float, String] = {
  env.sleep_ms(300)
  ok(float.from(b.n) * 1.5)
}

effect fn main() -> Unit = {
  let started = datetime.now_ms()
  let xs = fan.map(list.range(0, 20), (n) => Box.rest(Box { n: n }))!
  println("${list.len(xs)} ${datetime.now_ms() - started < 3000}")
}
"#;

fn run(source: &str, args: &[&str]) -> String {
    let dir = tempfile::tempdir().expect("scratch");
    std::fs::write(dir.path().join("main.almd"), source).expect("source");
    let out = Command::new(env!("CARGO_BIN_EXE_almide")).arg("run").args(args).arg("main.almd").current_dir(dir.path())
        .env("ALMIDE_NO_VERIFIED_OK", "1").output().expect("almide");
    assert!(out.status.success(), "{args:?} {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

const ROUTES: [&[&str]; 3] = [&[], &["--no-verified"], &["--target", "wasm"]];

#[test]
fn writes_in_a_method_keep_list_order() {
    for route in ROUTES {
        assert_eq!(run(WRITES, route), "123412341234123\n", "{route:?}");
    }
}

#[test]
fn waits_in_a_method_overlap() {
    for route in ROUTES {
        assert_eq!(run(WAITS, route), "20 true\n", "{route:?}");
    }
}

#[test]
fn a_method_of_another_module_keeps_list_order() {
    let dir = tempfile::tempdir().expect("scratch");
    let src = dir.path().join("src");
    std::fs::create_dir_all(&src).expect("src");
    let write = |name: &str, text: &str| std::fs::write(dir.path().join(name), text).expect("file");
    write("almide.toml", "[package]\nname = \"boxes\"\nversion = \"0.1.0\"\n");
    write("src/my_store.almd", "import fs\n\ntype Box = { n: Int }\n\neffect fn Box.keep(b: Box) -> Result[Unit, String] = fs.append_text(\"out.txt\", \"${b.n}\")\n\nfn box(n: Int) -> Box = Box { n: n }\n");
    write("src/main.almd", "import env\nimport fs\nimport self.my_store\n\neffect fn one(n: Int) -> Result[Unit, String] = {\n  env.sleep_ms(200 - n * 40)\n  let b = my_store.box(n)\n  b.keep()\n}\n\neffect fn main() -> Unit = {\n  fs.write_text(\"out.txt\", \"\")!\n  fan.map([1, 2, 3, 4], one)!\n  println(fs.read_text(\"out.txt\")!)\n}\n");
    for route in ROUTES {
        let out = Command::new(env!("CARGO_BIN_EXE_almide")).arg("run").args(route).arg("src/main.almd").current_dir(dir.path())
            .env("ALMIDE_NO_VERIFIED_OK", "1").output().expect("almide");
        assert_eq!(String::from_utf8_lossy(&out.stdout), "1234\n", "{route:?} {}", String::from_utf8_lossy(&out.stderr));
    }
}
