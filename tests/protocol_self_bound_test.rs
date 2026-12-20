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

const DECLS: &str = r#"protocol G[A] {
  fn join(self, a0: Self, a1: A) -> Self
  fn size(self) -> Int
}
type T: G[List[Int]] = { n: Int }
fn T.join(x: T, a0: T, a1: List[Int]) -> T = T { n: x.n + a0.n + list.len(a1) }
fn T.size(x: T) -> Int = x.n
"#;

#[test]
fn self_names_the_receiver_s_type_parameter_not_the_protocol_s() {
    let source = format!(
        "{DECLS}fn f[A: G[List[Int]]](x: A) -> A = x.join(x, [1, 2])\n\
         fn g[A: G[List[Int]], B](x: A, y: B) -> (A, B) = (x.join(x.join(x, []), [7]), y)\n\
         effect fn main() -> Unit = println(\"${{f(T {{ n: 3 }}).size()}} ${{g(T {{ n: 1 }}, true).0.size()}}\")\n"
    );
    for target in ["rust", "wasm"] {
        let out = almide(&source, &["run", "--target", target]);
        assert!(out.status.success(), "{target}: {}", text(&out));
        assert_eq!(String::from_utf8_lossy(&out.stdout), "8 4\n", "{target}");
    }
}

#[test]
fn a_value_of_another_type_is_still_refused_for_self() {
    for body in ["x.join([1], [1])", "x.join(x, x)", "x.join(T { n: 1 }, [1])"] {
        let source = format!("{DECLS}fn f[A: G[List[Int]]](x: A) -> A = {body}\neffect fn main() -> Unit = println(int.to_string(f(T {{ n: 1 }}).size()))\n");
        for target in ["native", "wasm"] {
            let out = almide(&source, &["check", "--target", target]);
            let shown = text(&out);
            assert!(!out.status.success(), "{target} accepted `{body}`: {shown}");
            assert!(shown.lines().any(|l| l.starts_with("error[")), "{target} `{body}`: {shown}");
        }
    }
}
