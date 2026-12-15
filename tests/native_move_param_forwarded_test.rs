use std::process::Command;

fn almide() -> String {
    std::env::var("ALMIDE_BIN").unwrap_or_else(|_| env!("CARGO_BIN_EXE_almide").to_string())
}

const SRC: &str = r#"type Node = { kind: Int, start: Int, kids: List[Node] }
type Out = { ok: Bool, pos: Int }

fn token_here(mut out: List[Node], mut exp: List[Int], mut far: List[Int], kind: Int, pos: Int) -> Out = {
  if kind == 0 then {
    list.push(out, Node { kind: kind, start: pos, kids: [] })
    Out { ok: true, pos: pos + 1 }
  } else {
    list.push(exp, pos)
    Out { ok: false, pos: pos }
  }
}

fn rollback(mut out: List[Node], mark: Int) -> Unit = {
  while list.len(out) > mark {
    match list.pop(out) { some(_) => (), none => () }
  }
}

fn not_tok_here(mut out: List[Node], mut exp: List[Int], mut far: List[Int], kind: Int, pos: Int) -> Out = {
  let mark = list.len(out)
  let o = token_here(out, exp, far, kind, pos)
  rollback(out, mark)
  if o.ok then Out { ok: false, pos: pos } else Out { ok: true, pos: pos }
}

fn leaf_here(mut out: List[Node], mut exp: List[Int], mut far: List[Int], which: Int, kind: Int, pos: Int) -> Out =
  if which == 0 then token_here(out, exp, far, kind, pos)
  else not_tok_here(out, exp, far, kind, pos)

effect fn main() -> Unit = {
  var out: List[Node] = []
  var exp: List[Int] = []
  var far: List[Int] = []
  var i = 0
  var oks = 0
  while i < 600 {
    let o = leaf_here(out, exp, far, i % 3, i % 2, i)
    if o.ok then oks = oks + 1 else ()
    i = i + 1
  }
  println(int.to_string(list.len(out)) + " " + int.to_string(oks) + " " + int.to_string(list.len(exp)))
}
"#;

#[test]
fn a_param_handed_on_to_a_move_param_is_taken_by_value_and_prints_the_same_on_both_targets() {
    let dir = std::env::temp_dir().join(format!("almide-move-param-forwarded-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("prog.almd");
    std::fs::write(&src, SRC).unwrap();
    for target in [None, Some("wasm")] {
        let mut cmd = Command::new(almide());
        cmd.arg("run").arg(&src).env("ALMIDE_CERTIFY_OWNERSHIP", "fail");
        if let Some(t) = target {
            cmd.args(["--target", t]);
        }
        let out = cmd.output().expect("almide");
        assert_eq!(String::from_utf8_lossy(&out.stdout), "100 300 300\n", "{target:?}: {}", String::from_utf8_lossy(&out.stderr));
    }
    let out = Command::new(almide())
        .arg("build").arg(&src).arg("-o").arg(dir.join("prog"))
        .env("ALMIDE_CERTIFY_OWNERSHIP", "fail")
        .env("ALMIDE_RUN_PROJECT_DIR", dir.join("project"))
        .output()
        .expect("almide");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let rust = std::fs::read_to_string(dir.join("project/src/main.rs")).expect("the generated program");
    let start = rust.find("fn almd_not_tok_here(").expect("not_tok_here is rendered");
    let body = &rust[start..];
    let body = &body[..body.find("\n}\n").expect("the end of not_tok_here")];
    let sig = body.lines().next().unwrap();
    assert!(!sig.contains("&AlmdRec") && !sig.contains("&["), "not_tok_here still borrows a param it hands over: `{sig}`");
    assert!(!body.contains(".clone()"), "not_tok_here still copies a list it hands over:\n{body}");
    let _ = std::fs::remove_dir_all(&dir);
}
