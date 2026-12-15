use std::path::Path;
use std::process::{Command, Output};

const STATE: &str = r#"var now: Int = 1
var names: List[String] = ["a"]

fn tid() -> Int = now

fn twice() -> Int = tid() * 2

fn held(xs: List[Int]) -> Int = list.len(xs) + tid()

fn count() -> Int = list.len(names)

fn become(t: Int) -> Unit = {
  now = t
  list.push(names, "b")
}
"#;

fn almide(dir: &Path, args: &[&str]) -> Output {
    let bin = std::env::var("ALMIDE_BIN").unwrap_or_else(|_| format!("{}/target/release/almide", env!("CARGO_MANIFEST_DIR")));
    Command::new(bin).args(args).current_dir(dir).output().unwrap()
}

fn printed(out: &Output, leg: &str) -> String {
    assert!(out.status.success(), "{leg}: {}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn prints_everywhere(main: &str, expected: &str) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("src")).unwrap();
    std::fs::write(dir.path().join("almide.toml"), "[package]\nname = \"pk\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = [\"IO.stdout\"]\n").unwrap();
    std::fs::write(dir.path().join("src/main.almd"), main).unwrap();
    std::fs::write(dir.path().join("src/state.almd"), STATE).unwrap();
    let (rs, exe) = (dir.path().join("main.rs"), dir.path().join("main"));
    std::fs::write(&rs, printed(&almide(dir.path(), &["emit", "src/main.almd"]), "emit")).unwrap();
    printed(&Command::new("rustc").arg("--edition=2021").arg(&rs).arg("-o").arg(&exe).output().unwrap(), "rustc");
    assert_eq!(printed(&Command::new(&exe).output().unwrap(), "standard codegen"), expected, "standard codegen");
    for target in ["rust", "wasm"] {
        assert_eq!(printed(&almide(dir.path(), &["run", "src/main.almd", "--target", target]), target), expected, "{target}");
    }
}

#[test]
fn a_function_that_reads_it_in_a_while() {
    prints_everywhere(
        r#"import self.state

effect fn going() -> Unit = {
  var turns = 0
  while turns < 4 {
    turns = turns + 1
    let cur = state.tid()
    println("${cur}")
    if turns % 2 == 1 then state.become(cur + 1) else ()
  }
  println("end")
}

effect fn main() -> Unit = going()!
"#,
        "1\n2\n2\n3\nend\n",
    );
}

#[test]
fn a_function_that_reads_it_through_another() {
    prints_everywhere(
        r#"import self.state

effect fn going() -> Unit = {
  for i in 0..<3 {
    println("${state.twice()}")
    state.become(i + 5)
  }
  println("end")
}

effect fn main() -> Unit = going()!
"#,
        "2\n10\n12\nend\n",
    );
}

#[test]
fn a_function_that_reads_it_beside_a_parameter() {
    prints_everywhere(
        r#"import self.state

effect fn going() -> Unit = {
  let xs = [7, 8]
  for i in 0..<3 {
    println("${state.held(xs)}")
    state.become(i + 5)
  }
  println("end")
}

effect fn main() -> Unit = going()!
"#,
        "3\n7\n8\nend\n",
    );
}

#[test]
fn a_list_it_reads_the_length_of() {
    prints_everywhere(
        r#"import self.state

effect fn going() -> Unit = {
  for i in 0..<3 {
    println("${state.count()}")
    state.become(i + 5)
  }
  println("end")
}

effect fn main() -> Unit = going()!
"#,
        "1\n2\n3\nend\n",
    );
}

#[test]
fn the_loop_condition() {
    prints_everywhere(
        r#"import self.state

effect fn going() -> Unit = {
  var turns = 0
  while state.tid() < 4 and turns < 9 {
    println("${state.tid()}")
    state.become(state.tid() + 1)
    turns = turns + 1
  }
  println("end")
}

effect fn main() -> Unit = going()!
"#,
        "1\n2\n3\nend\n",
    );
}

#[test]
fn a_direct_read() {
    prints_everywhere(
        r#"var mine: Int = 1

fn read() -> Int = mine

fn bump(i: Int) -> Unit = {
  mine = mine + i + 1
}

effect fn going() -> Unit = {
  for i in 0..<3 {
    println("${mine * 2} ${read() * 2}")
    bump(i)
  }
  println("end")
}

effect fn main() -> Unit = going()!
"#,
        "2 2\n4 4\n8 8\nend\n",
    );
}

#[test]
fn a_module_let_is_still_one_value() {
    prints_everywhere(
        r#"import self.state

let base: Int = 20

fn limit() -> Int = base + 1

effect fn going() -> Unit = {
  for i in 0..<2 {
    println("${limit() + 1}")
    state.become(i)
  }
  println("end")
}

effect fn main() -> Unit = going()!
"#,
        "22\n22\nend\n",
    );
}
