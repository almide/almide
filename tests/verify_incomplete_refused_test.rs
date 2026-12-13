use std::path::Path;
use std::process::{Command, Output};

fn almide(dir: &Path, args: &[&str]) -> Output {
    let bin = std::env::var("ALMIDE_CONTROL_BIN").unwrap_or_else(|_| env!("CARGO_BIN_EXE_almide").to_string());
    Command::new(bin).args(args).current_dir(dir).output().expect("almide runs")
}

fn text(o: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
}

const FLAG: &str = "--allow-incomplete-verification";

const PROGRAM: &str = r#"fn try_first(xs: List[Int]) -> Int? = list.first(xs)?

effect fn main() -> Unit = {
  println("a+${try_first([2]) ?? 0}")
}

test "try_first" {
  assert_eq(try_first([1, 2]), some(1))
}
"#;

#[test]
fn an_incomplete_certificate_is_refused_unless_the_flag_allows_it() {
    let td = tempfile::TempDir::new().unwrap();
    let dir = td.path();
    std::fs::write(dir.join("main.almd"), PROGRAM).unwrap();

    let routes: [(&str, Vec<&str>); 4] = [
        ("build", vec!["build", "main.almd", "--target", "wasm", "-o", "app.wasm"]),
        ("run", vec!["run", "main.almd", "--target", "wasm"]),
        ("test", vec!["test", "main.almd", "--target", "wasm"]),
        ("bench", vec!["bench", "main.almd", "--target", "wasm", "--runs", "1"]),
    ];
    for (route, args) in &routes {
        let o = almide(dir, args);
        let t = text(&o);
        assert_eq!(o.status.code(), Some(1), "`almide {route}` did not refuse an INCOMPLETE certificate:\n{t}");
        assert!(t.contains("error[certificate-incomplete]"), "`almide {route}` did not name the refusal:\n{t}");
        assert!(t.contains("UNCERTIFIED  try_first: tail:view-result"), "`almide {route}` did not name the uncertified function:\n{t}");
        assert!(t.contains(FLAG), "`almide {route}` did not name the flag:\n{t}");
        assert!(!String::from_utf8_lossy(&o.stdout).contains("a+2"), "`almide {route}` ran the refused module:\n{t}");
    }
    assert!(!dir.join("app.wasm").exists(), "the refused build wrote a module");

    for (route, args) in &routes {
        let mut args = args.clone();
        args.push(FLAG);
        let o = almide(dir, &args);
        let t = text(&o);
        assert!(o.status.success(), "`almide {route} {FLAG}` refused:\n{t}");
        assert!(t.contains("warning[verification-incomplete]"), "`almide {route} {FLAG}` did not warn:\n{t}");
        assert!(t.contains("UNCERTIFIED  try_first: tail:view-result"), "`almide {route} {FLAG}` did not name the function:\n{t}");
        if *route == "build" {
            assert!(dir.join("app.wasm").exists(), "the allowed build wrote no module");
            assert!(
                t.lines().any(|l| l.starts_with("Built app.wasm") && l.contains(&format!("certificate INCOMPLETE, passed under {FLAG}"))),
                "the Built line does not record the pass:\n{t}"
            );
        }
        if *route == "run" {
            assert!(String::from_utf8_lossy(&o.stdout).contains("a+2"), "the allowed run did not run:\n{t}");
        }
    }
}
