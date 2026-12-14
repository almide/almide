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
fn from_a_loop() {
    prints_everywhere(
        r#"fn app(g: () -> Int) -> Int = g()

fn app2(g: () -> Int, h: () -> Int) -> Int = g() * 10 + h()

fn lp(fs: List[() -> Int]) -> Int = {
  var t = 0
  for f in fs {
    t = t + app(f) + app2(f, f) + f()
  }
  t
}

fn nest(fs: List[List[() -> Int]]) -> Int = {
  var t = 0
  for g in fs {
    for f in g {
      t = t + app(f)
    }
  }
  t
}

fn enm(fs: List[() -> Int]) -> Int = {
  var t = 0
  for (i, f) in list.enumerate(fs) {
    t = t + i * app(f)
  }
  t
}

fn mth(m: Map[String, () -> Int]) -> Int = {
  var t = 0
  for (k, f) in m {
    t = t + app(f) + string.len(k)
  }
  t
}

fn tup(fs: List[(Int, () -> Int)]) -> Int = {
  var t = 0
  for (n, f) in fs {
    t = t + n + app(f)
  }
  t
}

effect fn main() -> Unit = {
  let k = 5
  let fs: List[() -> Int] = [() => 1, () => k]
  println("${lp(fs)} ${nest([fs, fs])} ${enm(fs)} ${mth(["a": () => 9])} ${tup([(1, () => 2)])}")
}
"#,
        r#"78 12 5 10 3
"#,
    );
}

#[test]
fn from_a_list_callback() {
    prints_everywhere(
        r#"fn app(g: () -> Int) -> Int = g()

fn fold(fs: List[() -> Int]) -> Int = list.fold(fs, 0, (t, f) => t + app(f))

fn mp(fs: List[() -> Int]) -> List[Int] = list.map(fs, (f) => app(f))

fn flt(fs: List[() -> Int]) -> Int = list.len(list.filter(fs, (f) => app(f) > 1))

fn cnt(fs: List[() -> Int]) -> Bool = list.any(fs, (f) => app(f) == 5)

fn srt(fs: List[() -> Int]) -> List[() -> Int] = list.sort_by(fs, (f) => 0 - app(f))

fn cap(fs: List[() -> Int]) -> List[() -> Int] = list.map(fs, (f) => (() => app(f) + 1))

fn hof(fs: List[() -> Int], g: (() -> Int) -> Int) -> Int = list.fold(fs, 0, (t, f) => t + g(f))

effect fn main() -> Unit = {
  let k = 5
  let fs: List[() -> Int] = [() => 1, () => k]
  println("${fold(fs)} ${mp(fs)} ${flt(fs)} ${cnt(fs)} ${app(srt(fs)[0])} ${app(cap(fs)[1])} ${hof(fs, app)}")
}
"#,
        r#"6 [1, 5] 1 true 5 6 6
"#,
    );
}

#[test]
fn from_a_pattern() {
    prints_everywhere(
        r#"type H = { cb: () -> Int }

type V = | N | C(() -> Int)

fn app(g: () -> Int) -> Int = g()

fn op(o: (() -> Int)?) -> Int = match o {
  some(f) => app(f),
  none => 0,
}

fn va(v: V) -> Int = match v {
  C(f) => app(f) + f(),
  N => 0,
}

fn dest(h: H) -> Int = {
  let { cb } = h
  app(cb) + cb()
}

fn mtch(h: H) -> Int = match h {
  H { cb } => app(cb),
}

fn lstp(fs: List[() -> Int]) -> Int = match fs {
  [f, ..] => app(f),
  [] => 0,
}

effect fn main() -> Unit = {
  let k = 5
  let fs: List[() -> Int] = [() => 1, () => k]
  println("${op(some(() => 3))} ${va(C(() => 4))} ${dest(H { cb: () => 7 })} ${mtch(H { cb: () => 8 })} ${lstp(fs)}")
}
"#,
        r#"3 8 14 8 1
"#,
    );
}

#[test]
fn from_a_mut_parameter() {
    prints_everywhere(
        r#"fn app(g: () -> Int) -> Int = g()

fn mp2(mut f: () -> Int) -> Int = {
  let a = app(f)
  f = () => 50
  a + app(f) + f()
}

effect fn main() -> Unit = {
  var f = () => 1
  println("${mp2(f)} ${f()}")
}
"#,
        r#"101 50
"#,
    );
}

#[test]
fn from_a_field_an_index_or_a_local() {
    prints_everywhere(
        r#"type H = { cb: () -> Int }

fn app(g: () -> Int) -> Int = g()

fn recs(hs: List[H]) -> Int = {
  var t = 0
  for h in hs {
    t = t + app(h.cb)
  }
  t
}

fn rb(hs: List[H]) -> Int = list.fold(hs, 0, (t, h) => t + app(h.cb))

fn idx(fs: List[() -> Int]) -> Int = app(fs[0])

fn lp2(fs: List[() -> Int]) -> Int = {
  var t = 0
  for f in fs {
    let g = f
    t = t + app(g)
  }
  t
}

effect fn main() -> Unit = {
  let k = 5
  let fs: List[() -> Int] = [() => 1, () => k]
  println("${recs([H { cb: () => 6 }])} ${rb([H { cb: () => 6 }])} ${idx(fs)} ${lp2(fs)}")
}
"#,
        r#"6 6 1 6
"#,
    );
}
