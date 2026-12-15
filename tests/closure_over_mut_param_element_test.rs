use std::path::Path;
use std::process::{Command, Output};

fn almide(dir: &Path, args: &[&str]) -> Output {
    let bin = std::env::var("ALMIDE_BIN").unwrap_or_else(|_| format!("{}/target/release/almide", env!("CARGO_MANIFEST_DIR")));
    Command::new(bin).args(args).current_dir(dir).output().unwrap()
}

fn text(out: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

fn standard(dir: &Path, source: &str, flags: &[&str]) -> Output {
    let bin = std::env::var("ALMIDE_BIN").unwrap_or_else(|_| format!("{}/target/release/almide", env!("CARGO_MANIFEST_DIR")));
    let emitted = Command::new(bin).args(["emit", source]).env("ALMIDE_CERTIFY_OWNERSHIP", "fail").current_dir(dir).output().unwrap();
    assert!(emitted.status.success(), "{}", text(&emitted));
    let out = tempfile::tempdir().unwrap();
    let (rs, exe) = (out.path().join("main.rs"), out.path().join("main"));
    std::fs::write(&rs, &emitted.stdout).unwrap();
    let built = Command::new("rustc").arg("--edition=2021").args(flags).arg(&rs).arg("-o").arg(&exe).output().unwrap();
    assert!(built.status.success(), "{}", text(&built));
    Command::new(&exe).output().unwrap()
}

fn prints_everywhere(main: &str, expected: &str) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("src")).unwrap();
    std::fs::write(dir.path().join("almide.toml"), "[package]\nname = \"pk\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = [\"IO.stdout\"]\n").unwrap();
    std::fs::write(dir.path().join("src/main.almd"), main).unwrap();
    let out = standard(dir.path(), "src/main.almd", &[]);
    assert!(out.status.success(), "standard codegen: {}", text(&out));
    assert_eq!(String::from_utf8_lossy(&out.stdout), expected, "standard codegen");
    for target in ["rust", "wasm"] {
        let out = almide(dir.path(), &["run", "src/main.almd", "--target", target]);
        assert!(out.status.success(), "{target}: {}", text(&out));
        assert_eq!(String::from_utf8_lossy(&out.stdout), expected, "{target}");
    }
}

#[test]
fn first_element() {
    prints_everywhere(
        r#"fn f(mut n: List[String]) -> String =
  match n {
    [h, ..] => {
      let c = () => "A${h}"
      c()
    }
    z => {
      let c = () => "Z${list.len(z)}"
      n = ["x"]
      c()
    }
  }

effect fn main() -> Unit = {
  var p = ["p", "q"]
  println(f(p))
  println("${list.len(p)}")
}
"#,
        "Ap\n2\n",
    );
}

#[test]
fn first_element_and_rest() {
    prints_everywhere(
        r#"fn f(mut n: List[String]) -> String =
  match n {
    [h, ..t] => {
      let c = () => "A${h},${list.len(t)}"
      n = ["x"]
      c()
    }
    z => {
      let c = () => "Z${list.len(z)}"
      n = ["x"]
      c()
    }
  }

effect fn main() -> Unit = {
  var p = ["p", "q"]
  println(f(p))
  println("${list.len(p)}")
}
"#,
        "Ap,1\n1\n",
    );
}

#[test]
fn second_element() {
    prints_everywhere(
        r#"fn f(mut n: List[String]) -> String =
  match n {
    [_, h, ..] => {
      let c = () => "A${h}"
      c()
    }
    z => {
      let c = () => "Z${list.len(z)}"
      n = ["x"]
      c()
    }
  }

effect fn main() -> Unit = {
  var p = ["p", "q"]
  println(f(p))
  println("${list.len(p)}")
}
"#,
        "Aq\n2\n",
    );
}

#[test]
fn an_element_that_is_a_list() {
    prints_everywhere(
        r#"fn f(mut n: List[List[Int]]) -> String =
  match n {
    [h, ..] => {
      let c = () => "A${list.len(h)}"
      c()
    }
    z => {
      let c = () => "Z${list.len(z)}"
      n = [[7]]
      c()
    }
  }

effect fn main() -> Unit = {
  var p = [[5, 6, 7], [8]]
  println(f(p))
  println("${list.len(p)}")
}
"#,
        "A3\n2\n",
    );
}

#[test]
fn through_a_let() {
    prints_everywhere(
        r#"fn f(mut n: List[String]) -> String = {
  let m = n
  let h = m[0]
  let c = () => "A${h}"
  n = ["x"]
  c()
}

effect fn main() -> Unit = {
  var p = ["p", "q"]
  println(f(p))
  println("${list.len(p)}")
}
"#,
        "Ap\n1\n",
    );
}
