use std::process::{Command, Output};

fn almide(source: &str, args: &[&str]) -> Output {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("main.almd"), source).unwrap();
    let bin = std::env::var("ALMIDE_BIN").unwrap_or_else(|_| format!("{}/target/release/almide", env!("CARGO_MANIFEST_DIR")));
    Command::new(bin).arg(args[0]).arg("main.almd").args(&args[1..]).current_dir(dir.path()).output().unwrap()
}

fn text(out: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

const DECLS: &str = r#"protocol P {
  fn m(self, a0: List[Int], a1: Option[String]) -> Int
}
protocol Q {
  fn n(self, a0: Map[Int, Bool], a1: Result[Int, String]) -> Int
}
type T: P, Q = { a: Int }
fn T.m(x: T, a0: List[Int], a1: Option[String]) -> Int = list.len(a0) + x.a + (match a1 { some(s) => string.len(s), none => 10 })
fn T.n(x: T, a0: Map[Int, Bool], a1: Result[Int, String]) -> Int = map.len(a0) + (a1 ?? 100)
type U[A]: P = | U0(A) | U1
fn U.m[A](x: U[A], a0: List[Int], a1: Option[String]) -> Int = match x { U0(_) => 1000, U1 => 2000 }
"#;

fn refuses(body: &str) {
    let source = format!("{DECLS}fn f[A: P + Q](x: A) -> Int = {body}\neffect fn main() -> Unit = println(int.to_string(f(T {{ a: 1 }})))\n");
    for target in ["native", "wasm"] {
        let out = almide(&source, &["check", "--target", target]);
        let shown = text(&out);
        assert!(!out.status.success(), "{target} accepted `{body}`: {shown}");
        assert!(shown.lines().any(|l| l.starts_with("error[")), "{target} `{body}`: {shown}");
    }
}

#[test]
fn a_bounded_receiver_gives_each_argument_its_declared_type() {
    let source = format!(
        "{DECLS}fn f[A: P + Q](x: A) -> Int = x.m([], none) + x.n([:], err(\"e\"))\n\
         fn g[B: P](y: B) -> Int = y.m([1, 2], some(\"abc\"))\n\
         effect fn main() -> Unit = println(\"${{f(T {{ a: 1 }})}} ${{g(T {{ a: 4 }})}} ${{g(U0(true))}} ${{g({{ let u: U[Int] = U1; u }})}}\")\n"
    );
    for target in ["rust", "wasm"] {
        let out = almide(&source, &["run", "--target", target]);
        assert!(out.status.success(), "{target}: {}", text(&out));
        assert_eq!(String::from_utf8_lossy(&out.stdout), "111 9 1000 2000\n", "{target}");
    }
}

#[test]
fn a_bounded_receiver_refuses_an_argument_of_another_type() {
    for body in [
        "x.m(\"not a list\", none)",
        "x.m([], 3)",
        "x.m([true], none)",
        "x.m([1], some(1))",
        "x.n([1: 1], ok(1))",
        "x.n([:], ok(\"s\"))",
        "x.n([:], some(1))",
    ] {
        refuses(body);
    }
}

#[test]
fn a_bounded_receiver_refuses_the_wrong_number_of_arguments() {
    for body in ["x.m([])", "x.m()", "x.m([], none, 1)", "x.n([:])", "x.n([:], ok(1), ok(2))"] {
        refuses(body);
    }
}
