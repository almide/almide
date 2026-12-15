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
fn called_in_a_loop() {
    prints_everywhere(
        r#"fn loop1(fs: List[() -> Int]) -> Int = {
  var t = 0
  for f in fs {
    t = t + f()
  }
  t
}

fn twice(fs: List[(Int) -> Int]) -> Int = {
  var t = 1
  for f in fs {
    t = f(f(t))
  }
  t
}

fn strs(fs: List[(String) -> String]) -> String = {
  var s = "a"
  for f in fs {
    s = f(s)
  }
  s
}

fn nest(fs: List[List[() -> Int]]) -> Int = {
  var t = 0
  for g in fs {
    for f in g {
      t = t + f()
    }
  }
  t
}

effect fn main() -> Unit = {
  let k = 2
  let fs: List[() -> Int] = [() => 1, () => k]
  println("${loop1(fs)} ${twice([(x) => x + 1, (x) => x * 3])} ${strs([(s) => s + "b", (s) => s + s])} ${nest([fs, fs])}")
}
"#,
        r#"3 27 abab 6
"#,
    );
}

#[test]
fn called_in_a_list_callback() {
    prints_everywhere(
        r#"fn folded(fs: List[() -> Int]) -> Int = list.fold(fs, 0, (t, f) => t + f())

fn mapped(fs: List[() -> Int]) -> List[Int] = list.map(fs, (f) => f())

fn filtered(fs: List[() -> Int]) -> Int = fs |> list.filter((f) => f() > 1) |> list.len

fn mapsum(fs: List[() -> Int]) -> Int = fs |> list.map((f) => f() + 1) |> list.fold(0, (a, b) => a + b)

fn anyf(fs: List[() -> Int]) -> Bool = list.any(fs, (f) => f() == 2)

effect fn main() -> Unit = {
  let k = 2
  let fs: List[() -> Int] = [() => 1, () => k]
  println("${folded(fs)} ${mapped(fs)} ${filtered(fs)} ${mapsum(fs)} ${anyf(fs)} ${list.len(fs)}")
}
"#,
        r#"3 [1, 2] 1 5 true 2
"#,
    );
}

#[test]
fn kept_or_handed_on() {
    prints_everywhere(
        r#"fn c6(fs: List[() -> Int]) -> List[() -> Int] = {
  var o: List[() -> Int] = []
  for f in fs {
    list.push(o, f)
  }
  o
}

fn c7(fs: List[() -> Int]) -> List[(Int, () -> Int)] = list.map(fs, (f) => (f(), f))

fn c8(fs: List[() -> Int]) -> Int = {
  var last: () -> Int = () => 0
  for f in fs {
    last = f
  }
  last()
}

fn c9(fs: List[() -> Int]) -> List[() -> Int] = list.filter(fs, (f) => f() > 1)

fn c10(fs: List[() -> Int]) -> Option[() -> Int] = list.find(fs, (f) => f() > 1)

fn c13(fs: List[() -> Int]) -> Int = fs |> list.map((f) => f) |> list.map((f) => f()) |> list.sum

fn bound(fs: List[() -> Int]) -> Int = {
  var t = 0
  for f in fs {
    let g = f
    t = t + g()
  }
  t
}

fn handed(fs: List[() -> Int], g: (() -> Int) -> Int) -> Int = list.fold(fs, 0, (t, f) => t + g(f))

effect fn main() -> Unit = {
  let k = 2
  let fs: List[() -> Int] = [() => 1, () => k]
  println("${c6(fs)[1]()} ${c7(fs)[1].0} ${c8(fs)} ${list.len(c9(fs))} ${c13(fs)} ${bound(fs)} ${handed(fs, (f) => f() * 2)}")
  println("${match c10(fs) { some(f) => f(), none => 0 }} ${fs[0]()}")
}
"#,
        r#"2 2 2 1 3 3 6
2 1
"#,
    );
}

#[test]
fn an_element_a_closure_captures() {
    prints_everywhere(
        r#"type R = { k: Int, s: String }

fn c1(xs: List[String]) -> List[() -> String] = list.map(xs, (x) => (() => x + "!"))

fn c2(xs: List[R]) -> List[() -> Int] = {
  var o: List[() -> Int] = []
  for x in xs {
    list.push(o, () => x.k)
  }
  o
}

fn c3(xs: List[List[Int]]) -> List[() -> List[Int]] = list.map(xs, (x) => (() => x))

fn c4(xs: List[String]) -> List[(() -> String, String)] = list.map(xs, (x) => (() => x, x))

fn c5(xs: List[String]) -> List[() -> String] = list.map(list.filter(xs, (x) => string.len(x) > 1), (x) => (() => x))

fn c11(xs: List[String]) -> Int = {
  var t = 0
  for x in xs {
    let g = () => string.len(x)
    t = t + g() + g()
  }
  t
}

fn wrapped(fs: List[() -> Int]) -> List[() -> Int] = list.map(fs, (f) => (() => f() + 1))

effect fn main() -> Unit = {
  let k = 2
  let fs: List[() -> Int] = [() => 1, () => k]
  let xs = ["a", "bb"]
  println("${c1(xs)[1]()} ${c2([R { k: 3, s: "" }])[0]()} ${c3([[1], [2]])[1]()} ${c4(xs)[1].1} ${c4(xs)[1].0()} ${c5(xs)[0]()} ${c11(xs)}")
  println("${wrapped(fs)[1]()} ${xs} ${fs[0]()}")
}
"#,
        r#"bb! 3 [2] bb bb bb 6
3 ["a", "bb"] 1
"#,
    );
}
