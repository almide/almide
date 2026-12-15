use std::process::Command;

fn almide() -> String {
    std::env::var("ALMIDE_BIN").unwrap_or_else(|_| env!("CARGO_BIN_EXE_almide").to_string())
}

const SRC: &str = r#"fn push_after(mut xs: List[String]) -> String = {
  let s = xs[2]
  list.push(xs, "z")
  s
}

fn pop_past(mut xs: List[String]) -> String = {
  let s = xs[2]
  for _i in 0..<3 {
    let _q = list.pop(xs)
  }
  s
}

fn tail_elem(mut rows: List[List[Int]]) -> List[Int] = {
  list.push(rows, [9, 9])
  rows[1]
}

effect fn main() -> Unit = {
  var xs = ["a", "bb", "ccc", "d"]
  let s = push_after(xs)
  let t = pop_past(xs)
  var rows = [[1], [2, 2]]
  let r = tail_elem(rows)
  println("${s} ${t} ${list.len(xs)} ${list.len(r)} ${list.len(rows)} ${list.join(xs, ",")}")
}
"#;

const EXPECTED: &str = "ccc ccc 2 2 3 a,bb\n";

fn sig_of<'a>(rust: &'a str, name: &str) -> &'a str {
    let start = rust.find(&format!("fn almd_{name}(")).unwrap_or_else(|| panic!("{name} is rendered"));
    rust[start..].lines().next().unwrap()
}

#[test]
fn an_element_read_of_an_in_out_list_is_the_element_on_both_targets() {
    let dir = std::env::temp_dir().join(format!("almide-inout-element-read-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("prog.almd");
    std::fs::write(&src, SRC).unwrap();
    let mut seen = Vec::new();
    for target in [None, Some("wasm")] {
        let mut cmd = Command::new(almide());
        cmd.arg("run").arg(&src).env("ALMIDE_CERTIFY_OWNERSHIP", "fail");
        if let Some(t) = target {
            cmd.args(["--target", t]);
        }
        let out = cmd.output().expect("almide");
        assert!(out.status.success(), "{target:?}: {}", String::from_utf8_lossy(&out.stderr));
        seen.push(String::from_utf8_lossy(&out.stdout).to_string());
    }
    assert_eq!(seen[0], seen[1], "native and wasm disagree");
    assert_eq!(seen[0], EXPECTED, "the program's output moved");
    let out = Command::new(almide())
        .arg("build").arg(&src).arg("-o").arg(dir.join("prog"))
        .env("ALMIDE_CERTIFY_OWNERSHIP", "fail")
        .env("ALMIDE_RUN_PROJECT_DIR", dir.join("project"))
        .output()
        .expect("almide");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let rust = std::fs::read_to_string(dir.join("project/src/main.rs")).expect("the generated program");
    for name in ["push_after", "pop_past", "tail_elem"] {
        let sig = sig_of(&rust, name);
        assert!(sig.contains("&mut "), "{name} does not edit the caller's list in place: `{sig}`");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
