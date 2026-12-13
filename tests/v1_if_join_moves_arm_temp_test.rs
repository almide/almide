use std::process::Command;

const SRC: &str = r#"effect fn main() -> Unit = {
  let x: List[Int] = list.range(0, 2000)
  let x2: List[Int] = list.range(0, 3000)
  var acc = 0
  var i = 0
  while i < 4 {
    acc = acc + list.len(if i % 2 == 0 then x else x2)
    i = i + 1
  }
  println("${acc + list.len(x) + list.len(x2)}")
}
"#;

fn main_body(rust: &str) -> &str {
    let at = rust.find("\nfn main()").expect("the render has a main");
    let rest = &rust[at..];
    &rest[..rest.find("\n}\n").map(|i| i + 3).unwrap_or(rest.len())]
}

#[test]
fn an_arm_temporary_moves_into_the_join() {
    let rust = almide_mir::pipeline::try_render_rust_source(SRC).expect("the program renders on v1");
    let main = main_body(&rust);
    assert_eq!(main.matches(".clone()").count(), 0, "a read-only selection copies:\n{main}");
}

#[test]
fn the_program_prints_the_same_on_both_legs() {
    let dir = tempfile::tempdir().expect("scratch");
    let file = dir.path().join("join.almd");
    std::fs::write(&file, SRC).expect("source");
    for target in [None, Some("wasm")] {
        let mut c = Command::new(env!("CARGO_BIN_EXE_almide"));
        c.arg("run").arg(&file);
        if let Some(t) = target {
            c.args(["--target", t]);
        }
        let out = c.output().expect("run");
        assert!(out.status.success(), "{target:?}: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout), "15000\n", "{target:?}");
    }
}
