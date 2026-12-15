use std::process::Command;

fn almide() -> String {
    std::env::var("ALMIDE_BIN").unwrap_or_else(|_| env!("CARGO_BIN_EXE_almide").to_string())
}

const SRC: &str = r#"type Node = { kind: Int, field: Int, size: Int }
type Out = { ok: Bool, pos: Int }

fn stamp(mut out: List[Node], mark: Int, site: Int) -> Unit =
  if list.len(out) == mark + 1 then match list.pop(out) {
    some(n) => list.push(out, if n.field < 0 then Node { ...n, field: 0 - 2 - site } else n),
    none => (),
  } else ()

fn rollback(mut out: List[Node], mark: Int) -> Unit = {
  while list.len(out) > mark {
    match list.pop(out) { some(_) => (), none => () }
  }
}

fn error_size(kind: Int, mut out: List[Node], mark: Int) -> Int = {
  var total = 0
  var i = 0
  for n in out {
    if i >= mark and n.kind == kind then total = total + n.size else ()
    i = i + 1
  }
  total
}

fn leaf(mut out: List[Node], mut exp: List[Int], kind: Int, pos: Int) -> Out = {
  if kind % 4 == 3 then Out { ok: false, pos: pos }
  else {
    list.push(out, Node { kind: kind, field: if kind % 2 == 0 then -1 else 5, size: pos % 7 })
    Out { ok: true, pos: pos + 1 }
  }
}

fn item(mut out: List[Node], mut exp: List[Int], id: Int, kind: Int, pos: Int) -> Out = {
  let mark = list.len(out)
  let o = leaf(out, exp, kind, pos)
  list.push(exp, id)
  list.push(exp, if o.ok then o.pos else 0 - 1)
  if o.ok then { stamp(out, mark, id); o } else { rollback(out, mark); Out { ok: false, pos: pos } }
}

effect fn main() -> Unit = {
  var out: List[Node] = []
  var exp: List[Int] = []
  var i = 0
  var oks = 0
  while i < 500 {
    let o = item(out, exp, i % 9, i % 5, i)
    if o.ok then oks = oks + 1 else ()
    i = i + 1
  }
  let stamped = list.fold(out, 0, (acc, n) => acc + n.field)
  let misses = list.fold(exp, 0, (acc, x) => if x < 0 then acc + 1 else acc)
  println("${list.len(out)} ${oks} ${list.len(exp)} ${stamped} ${misses} ${error_size(2, out, 10)}")
}
"#;

fn sig_of<'a>(rust: &'a str, name: &str) -> &'a str {
    let start = rust.find(&format!("fn almd_{name}(")).unwrap_or_else(|| panic!("{name} is rendered"));
    rust[start..].lines().next().unwrap()
}

#[test]
fn a_pop_a_branch_operand_and_an_iterated_mut_list_keep_the_callers_in_place_and_print_the_same_on_both_targets() {
    let dir = std::env::temp_dir().join(format!("almide-inout-pop-branch-iterate-{}", std::process::id()));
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
    for name in ["stamp", "rollback", "item"] {
        let sig = sig_of(&rust, name);
        assert!(sig.contains("&mut "), "{name} does not edit the caller's list in place: `{sig}`");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

const EXPECTED: &str = "400 400 1000 -1294 100 294\n";
