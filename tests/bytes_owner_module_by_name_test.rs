use std::path::Path;
use std::process::{Command, Output};

fn almide(dir: &Path, args: &[&str]) -> Output {
    let bin = std::env::var("ALMIDE_BIN").unwrap_or_else(|_| format!("{}/target/release/almide", env!("CARGO_MANIFEST_DIR")));
    Command::new(bin).args(args).current_dir(dir).output().unwrap()
}

fn errors(main: &str, module: &str) -> Vec<String> {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("src")).unwrap();
    std::fs::write(dir.path().join("almide.toml"), "[package]\nname = \"pk\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = [\"IO.stdout\"]\n").unwrap();
    std::fs::write(dir.path().join("src/main.almd"), main).unwrap();
    std::fs::write(dir.path().join("src/bytes.almd"), module).unwrap();
    let out = almide(dir.path(), &["check", "src/main.almd"]);
    assert!(!out.status.success(), "accepted:\n{module}\n{main}");
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
        .lines()
        .filter(|l| l.starts_with("error["))
        .map(str::to_string)
        .collect()
}

const MAIN: &str = "import self.bytes as mine\n\neffect fn main() -> Unit = {\n  println(\"x\")\n}\n";

#[test]
fn a_project_module_named_bytes_does_not_see_a_buf_as_bytes() {
    let found = errors(MAIN, "fn leak(b: Buf) -> Bytes = b\n");
    assert!(found.iter().any(|e| e.starts_with("error[E132]") || e.starts_with("error[E137]")), "{found:?}");
}

#[test]
fn a_project_module_named_bytes_is_not_lent_a_buf() {
    let module = "fn count(b: Bytes, mut n: List[Bytes]) -> Int = {\n  n = n + [b]\n  1\n}\n";
    let main = "import self.bytes as mine\n\neffect fn main() -> Unit = {\n  var w = bytes.buf(4)\n  var keep: List[Bytes] = []\n  let c = mine.count(w, keep)\n  println(int.to_string(c + list.len(keep)))\n}\n";
    let found = errors(main, module);
    assert!(found.iter().any(|e| e.starts_with("error[E137]")), "{found:?}");
}
