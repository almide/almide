use std::process::Command;

fn almide() -> String {
    std::env::var("ALMIDE_BIN").unwrap_or_else(|_| env!("CARGO_BIN_EXE_almide").to_string())
}

const SRC: &str = r#"type Node = { kind: Int, field: Int, size: Int, kids: List[Node] }

fn take_from(mut out: List[Node], mark: Int) -> List[Node] = {
  var rev: List[Node] = list.with_capacity(list.len(out) - mark)
  while list.len(out) > mark {
    match list.pop(out) { some(n) => list.push(rev, n), none => () }
  }
  if list.len(rev) <= 1 then rev else {
    var fwd: List[Node] = list.with_capacity(list.len(rev))
    while list.len(rev) > 0 {
      match list.pop(rev) { some(n) => list.push(fwd, n), none => () }
    }
    fwd
  }
}

effect fn main() -> Unit = {
  var out: List[Node] = []
  var i = 0
  var total = 0
  while i < 300 {
    list.push(out, Node { kind: i, field: 0 - 1, size: i % 7, kids: [] })
    if i % 5 == 4 then {
      let kids = take_from(out, list.len(out) - 3)
      total = total + list.fold(kids, 0, (a, n) => a + n.kind)
    } else ()
    i = i + 1
  }
  println("${list.len(out)} ${total}")
}
"#;

const EXPECTED: &str = "120 27090\n";

fn body_of<'a>(rust: &'a str, name: &str) -> &'a str {
    let start = rust.find(&format!("fn almd_{name}(")).unwrap_or_else(|| panic!("{name} is rendered"));
    let rest = &rust[start..];
    &rest[..rest.find("\n}\n").unwrap_or(rest.len())]
}

#[test]
fn a_record_pushed_onto_a_reserved_local_list_is_pushed_in_place_on_both_targets() {
    let dir = std::env::temp_dir().join(format!("almide-record-push-reserved-{}", std::process::id()));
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
    let body = body_of(&rust, "take_from");
    assert!(!body.contains("almide_list!["), "take_from still builds a one-element list per push:\n{body}");
    assert!(body.contains(".push("), "take_from does not push in place:\n{body}");
    let _ = std::fs::remove_dir_all(&dir);
}
