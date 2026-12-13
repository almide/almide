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

fn package(main: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("src")).unwrap();
    std::fs::write(dir.path().join("almide.toml"), "[package]\nname = \"pk\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = [\"IO.stdout\"]\n").unwrap();
    std::fs::write(dir.path().join("src/main.almd"), main).unwrap();
    dir
}

fn prints_when_run(main: &str, expected: &str) {
    let dir = package(main);
    for target in ["rust", "wasm"] {
        let out = almide(dir.path(), &["run", "src/main.almd", "--target", target]);
        assert!(out.status.success(), "{target}: {}", text(&out));
        assert_eq!(String::from_utf8_lossy(&out.stdout), expected, "{target}");
    }
}

fn prints_everywhere(main: &str, expected: &str) {
    let dir = package(main);
    let out = standard(dir.path(), "src/main.almd", &[]);
    assert!(out.status.success(), "standard codegen: {}", text(&out));
    assert_eq!(String::from_utf8_lossy(&out.stdout), expected, "standard codegen");
    prints_when_run(main, expected);
}

#[test]
fn a_module_var_a_callee_writes() {
    prints_everywhere(
        r#"var g = 5
fn bump() -> Unit = {
  g = 70
}
fn f() -> Int = match g {
  1 => 1,
  o => {
    bump()
    o
  },
}
effect fn main() -> Unit = println("${f()} ${g}")
"#,
        "5 70\n",
    );
}

#[test]
fn a_module_string_a_callee_writes() {
    prints_everywhere(
        r#"var g = "abc"
fn bump() -> Unit = {
  g = "z"
}
fn f() -> Int = match g {
  "a" => 1,
  o => {
    bump()
    string.len(o)
  },
}
effect fn main() -> Unit = println("${f()} ${g}")
"#,
        "3 z\n",
    );
}

#[test]
fn a_module_var_the_arm_writes() {
    prints_everywhere(
        r#"var g = 5
fn f() -> Int = match g {
  1 => 1,
  o => {
    g = 70
    o
  },
}
effect fn main() -> Unit = println("${f()} ${g}")
"#,
        "5 70\n",
    );
}

#[test]
fn a_closure_writes_it() {
    prints_everywhere(
        r#"effect fn f() -> Int = {
  var n = 5
  let bump = () => {
    n = 70
  }
  match n {
    1 => 1,
    o => {
      bump()
      o + n
    },
  }
}
effect fn main() -> Unit = println("${f()!}")
"#,
        "75\n",
    );
}

#[test]
fn a_closure_writes_a_string() {
    prints_everywhere(
        r#"effect fn f() -> String = {
  var n = "abc"
  let bump = () => {
    n = "zz"
  }
  match n {
    "a" => "lit",
    o => {
      bump()
      o + n
    },
  }
}
effect fn main() -> Unit = println(f()!)
"#,
        "abczz\n",
    );
}

#[test]
fn a_mut_call_writes_it() {
    prints_everywhere(
        r#"fn add(mut x: Int) -> Unit = {
  x = x + 10
}
fn f(a: Int) -> Int = {
  var n = a
  match n {
    1 => 1,
    o => {
      add(n)
      o * 100 + n
    },
  }
}
effect fn main() -> Unit = println("${f(5)}")
"#,
        "515\n",
    );
}

#[test]
fn a_guarded_binder() {
    prints_everywhere(
        r#"fn f(a: Int) -> Int = {
  var n = a
  match n {
    o if o > 3 => {
      n = 70
      o
    },
    p => {
      n = 80
      p + n
    },
  }
}
effect fn main() -> Unit = println("${f(5)} ${f(2)}")
"#,
        "5 82\n",
    );
}

#[test]
fn in_a_loop() {
    prints_everywhere(
        r#"fn f(a: Int) -> Int = {
  var n = a
  var t = 0
  while n > 0 {
    match n {
      1 => {
        n = 0
      },
      o => {
        n = n - 1
        t = t + o
      },
    }
  }
  t
}
effect fn main() -> Unit = println("${f(5)}")
"#,
        "14\n",
    );
}

#[test]
fn in_statement_position() {
    prints_everywhere(
        r#"fn f(a: Int) -> Int = {
  var n = a
  var t = 0
  match n {
    0 => {
      t = 1
    },
    o => {
      n = 9
      t = o
    },
  }
  t + n
}
effect fn main() -> Unit = println("${f(5)}")
"#,
        "14\n",
    );
}

#[test]
fn a_field() {
    prints_when_run(
        r#"type R = { k: Int, s: String }
fn f(a: Int) -> Int = {
  var r = R { k: a, s: "abc" }
  match r.k {
    1 => 1,
    o => {
      r.k = 70
      o
    },
  }
}
fn g(a: Int) -> Int = {
  var r = R { k: a, s: "abc" }
  match r.s {
    "a" => 1,
    o => {
      r.s = "z"
      string.len(o)
    },
  }
}
effect fn main() -> Unit = println("${f(5)} ${g(5)}")
"#,
        "5 3\n",
    );
}

#[test]
fn a_variant() {
    prints_everywhere(
        r#"type V = | A(Int, Int) | B(Int?)
fn f(a: V) -> Int = {
  var n = a
  match n {
    A(1, y) => y,
    A(x, y) => {
      n = A(8, 9)
      x * 10 + y
    },
    B(some(z)) => {
      n = B(none)
      z
    },
    o => {
      n = A(1, 77)
      match o { B(_) => 5, A(_, q) => q }
    },
  }
}
effect fn main() -> Unit = println("${f(A(3, 4))} ${f(B(some(6)))} ${f(B(none))}")
"#,
        "34 6 5\n",
    );
}

#[test]
fn a_bool() {
    prints_everywhere(
        r#"fn f(a: Bool) -> Bool = {
  var n = a
  match n {
    true => false,
    o => {
      n = true
      o
    },
  }
}
effect fn main() -> Unit = println("${f(false)}")
"#,
        "false\n",
    );
}

#[test]
fn a_closure_keeps_the_binder() {
    prints_everywhere(
        r#"fn f(a: Int) -> Int = {
  var n = a
  let g = match n {
    1 => () => 1,
    o => () => o,
  }
  n = 70
  g()
}
effect fn main() -> Unit = println("${f(5)}")
"#,
        "5\n",
    );
}

#[test]
fn a_mut_parameter() {
    prints_everywhere(
        r#"fn f(mut n: Int) -> Int = match n {
  1 => 1,
  o => {
    n = 70
    o
  },
}
effect fn main() -> Unit = {
  var x = 5
  println("${f(x)} ${x}")
}
"#,
        "5 70\n",
    );
}

#[test]
fn a_mut_string_parameter() {
    prints_when_run(
        r#"fn f(mut n: String) -> String = match n {
  "a" => "lit",
  o => {
    n = "q"
    o
  },
}
effect fn main() -> Unit = {
  var x = "xyz"
  println("${f(x)} ${x}")
}
"#,
        "xyz q\n",
    );
}

#[test]
fn a_tuple() {
    prints_everywhere(
        r#"fn f(a: Int, b: Int) -> Int = {
  var n = a
  var m = b
  match (n, m) {
    (1, _) => 1,
    (x, y) => {
      n = 70
      m = 80
      x + y
    },
  }
}
effect fn main() -> Unit = println("${f(5, 6)}")
"#,
        "11\n",
    );
}

#[test]
fn an_option() {
    prints_everywhere(
        r#"fn f(a: Int?) -> Int = {
  var n = a
  match n {
    some(1) => 1,
    o => {
      n = some(70)
      o ?? 0
    },
  }
}
effect fn main() -> Unit = println("${f(some(5))}")
"#,
        "5\n",
    );
}
