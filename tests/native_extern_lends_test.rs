//! An `@extern(rust)` host function is lent the program's `String`, `Bytes`
//! and `List[Int]` (docs/specs/module-system.md 11.1). One value passed twice
//! in one call arrives at one address, so nothing was copied for the host.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn almide_bin() -> String {
    if let Ok(bin) = std::env::var("ALMIDE_BIN") {
        return bin;
    }
    let cargo_bin = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/release/almide");
    if cargo_bin.exists() {
        return cargo_bin.to_str().unwrap().to_string();
    }
    "almide".to_string()
}

const HOST: &str = "\
pub fn same_bytes(a: &[u8], b: &[u8]) -> bool { a.len() == 3 && std::ptr::eq(a, b) }
pub fn same_text(a: &str, b: &str) -> bool { a.len() == 4 && std::ptr::eq(a, b) }
pub fn same_numbers(a: &[i64], b: &[i64]) -> bool { a == [7, 8] && std::ptr::eq(a, b) }
pub fn joined(words: &[String]) -> String { words.concat() }
";

const PROGRAM: &str = "\
@extern(rs, \"host\", \"same_bytes\")
fn same_bytes(a: Bytes, b: Bytes) -> Bool
@extern(rs, \"host\", \"same_text\")
fn same_text(a: String, b: String) -> Bool
@extern(rs, \"host\", \"same_numbers\")
fn same_numbers(a: List[Int], b: List[Int]) -> Bool
@extern(rs, \"host\", \"joined\")
fn joined(words: List[String]) -> String

fn seen() -> String = {
  let data = bytes.from_list([1, 2, 3])
  let text = string.repeat(\"ab\", 2)
  let numbers = [7, 8]
  let lent = [same_bytes(data, data), same_text(text, text), same_numbers(numbers, numbers)]
  \"${lent} ${bytes.len(data)} ${text} ${numbers} ${joined([text, text])}\"
}

fn main() -> Unit = println(seen())

test \"one value arrives once\" {
  assert_eq(seen(), \"[true, true, true] 3 abab [7, 8] abababab\")
}
";

fn write(path: PathBuf, body: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).expect("mkdir");
    std::fs::write(path, body).expect("write");
}

fn said(out: &Output) -> String {
    [&out.stdout[..], &out.stderr[..]].map(String::from_utf8_lossy).concat()
}

#[test]
fn a_host_function_borrows_the_programs_own_data() {
    if Command::new(almide_bin()).arg("--version").output().is_err() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("almide-extern-lends-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    write(
        dir.join("almide.toml"),
        "[package]\nname = \"lends\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = [\"IO.stdout\"]\nnative = [\".\"]\n",
    );
    write(dir.join("native/host.rs"), HOST);
    write(dir.join("src/main.almd"), PROGRAM);
    let run = |command: &str| {
        Command::new(almide_bin()).current_dir(&dir).args([command, "src/main.almd"]).output().expect("spawn almide")
    };
    let ran = run("run");
    assert_eq!(String::from_utf8_lossy(&ran.stdout), "[true, true, true] 3 abab [7, 8] abababab\n", "{}", said(&ran));
    let tested = run("test");
    assert!(tested.status.success(), "{}", said(&tested));
    let _ = std::fs::remove_dir_all(&dir);
}
