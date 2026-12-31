use std::process::Command;

const HELPERS: &str = r#"import json

type Color = | Red | Blue

let base = 40

pub fn greeting() -> String = "hello"

pub fn add(n: Int) -> Int = base + n

pub fn doc() -> String = json.stringify(json.parse("[1, 2]") ?? value.null())
"#;

const LIB: &str = r#"import self.helpers as h
import json

pub fn greet(make: () -> String = () => h.greeting()) -> String = make()

pub fn plain(s: String = h.greeting(), n: Int = h.add(2)) -> String = "${s} ${n}"

pub fn color(c: h.Color = h.Blue) -> String = match c {
  h.Red => "red",
  h.Blue => "blue",
}

pub fn std(s: String = json.stringify(json.parse("[3]") ?? value.null())) -> String = "${s} ${h.doc()}"
"#;

const APP: &str = r#"import lib

effect fn main() -> Unit = {
  println(lib.greet())
  println(lib.plain())
  println(lib.plain(n: 7))
  println(lib.color())
  println(lib.std())
}
"#;

#[test]
fn a_default_argument_resolves_where_the_function_is_declared() {
    let dir = tempfile::tempdir().expect("tempdir");
    let put = |rel: &str, text: &str| {
        let path = dir.path().join(rel);
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("mkdir");
        std::fs::write(path, text).expect("write");
    };
    put("lib/almide.toml", "[package]\nname = \"lib\"\nversion = \"0.1.0\"\n");
    put("lib/src/helpers.almd", HELPERS);
    put("lib/src/mod.almd", LIB);
    put("app/almide.toml", "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\nlib = { path = \"../lib\" }\n");
    put("app/src/main.almd", APP);
    let bin = std::env::var("ALMIDE_BIN").unwrap_or_else(|_| env!("CARGO_BIN_EXE_almide").to_string());
    for target in ["rust", "wasm"] {
        let out = Command::new(&bin)
            .current_dir(dir.path().join("app"))
            .args(["run", "--target", target, "src/main.almd"])
            .output()
            .expect("spawn almide");
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            "hello\nhello 42\nhello 7\nblue\n[3] [1,2]\n",
            "{target}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

#[test]
fn a_file_still_cannot_use_a_module_it_does_not_import() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("m.almd"), "fn main() -> Unit = println(json.stringify(value.null()))\n").expect("write");
    let bin = std::env::var("ALMIDE_BIN").unwrap_or_else(|_| env!("CARGO_BIN_EXE_almide").to_string());
    let out = Command::new(bin).current_dir(dir.path()).args(["check", "m.almd"]).output().expect("spawn almide");
    assert!(!out.status.success() && String::from_utf8_lossy(&out.stderr).contains("E003"), "{}", String::from_utf8_lossy(&out.stderr));
}
