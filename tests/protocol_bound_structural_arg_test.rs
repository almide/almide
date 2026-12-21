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
  fn m(self) -> Int
  fn l(self) -> List[Int]
}
protocol G[A] {
  fn k(self, a0: A) -> A
}
type T: P, G[Int] = { a: Int }
fn T.m(x: T) -> Int = x.a
fn T.l(x: T) -> List[Int] = [x.a]
fn T.k(x: T, a0: Int) -> Int = x.a + a0
type U[A]: P = | U0(A) | U1
fn U.m[A](x: U[A]) -> Int = match x { U0(_) => 1000, U1 => 2000 }
fn U.l[A](x: U[A]) -> List[Int] = []
fn f[B: P](y: B) -> Int = y.m()
fn h[B: G[Int]](y: B) -> Int = y.k(1)
"#;

fn refuses(body: &str) {
    let source = format!("{DECLS}fn g[A: P](x: A) -> Int = {body}\neffect fn main() -> Unit = println(int.to_string(g(T {{ a: 1 }})))\n");
    for target in ["native", "wasm"] {
        let out = almide(&source, &["check", "--target", target]);
        let shown = text(&out);
        assert!(!out.status.success(), "{target} accepted `{body}`: {shown}");
        assert!(shown.lines().any(|l| l.starts_with("error[") || l.starts_with("error:")), "{target} `{body}`: {shown}");
    }
}

#[test]
fn a_declared_type_still_meets_the_bound() {
    let source = format!(
        "{DECLS}effect fn main() -> Unit = println(\"${{f(T {{ a: 3 }})}} ${{f(U0(true))}} ${{f({{ let u: U[Int] = U1; u }})}} ${{h(T {{ a: 4 }})}}\")\n"
    );
    for target in ["rust", "wasm"] {
        let out = almide(&source, &["run", "--target", target]);
        assert!(out.status.success(), "{target}: {}", text(&out));
        assert_eq!(String::from_utf8_lossy(&out.stdout), "3 1000 2000 5\n", "{target}");
    }
}

#[test]
fn a_built_in_structural_type_does_not_meet_a_declared_protocol() {
    for body in [
        "f([1, 2])",
        "f(some(1))",
        "f((1, \"a\"))",
        "f((n: Int) => n)",
        "f([1: true])",
        "f(set.from_list([1]))",
        "f({ let r: Result[Int, String] = ok(1); r })",
        "f(x.l())",
        "h([1])",
        "h(x.l())",
    ] {
        refuses(body);
    }
}
