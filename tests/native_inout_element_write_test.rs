use std::process::Command;

fn almide() -> String {
    std::env::var("ALMIDE_BIN").unwrap_or_else(|_| env!("CARGO_BIN_EXE_almide").to_string())
}

const SRC: &str = r#"type J =
  | N
  | F(Float)
  | A(List[J])

fn add(mut xs: List[J], v: J) -> Unit = match xs[0] {
  A(ys) => {
    xs[0] = N
    var out = ys
    list.push(out, v)
    xs[0] = A(out)
  },
  _ => (),
}

fn collect(v: J, mut out: List[J]) -> Unit = match v {
  A(xs) => {
    for x in xs {
      list.push(out, x)
    }
  },
  _ => (),
}

fn mark(mut xs: List[Int], i: Int) -> Unit = {
  xs[i] = xs[i] + 1
}

type K =
  | A2(List[K])
  | O(Map[String, K])

fn put(v: K, mut out: List[K]) -> Unit = {
  list.push(out, v)
}

fn count(mut m: Map[String, Int], k: String) -> Unit = {
  m[k] = (map.get(m, k) ?? 0) + 1
}

effect fn main() -> Unit = {
  var xs = [A([])]
  for i in 0..<5 {
    add(xs, F(float.from(i)))
  }
  var out: List[J] = []
  collect(xs[0], out)
  var ns = [0, 0]
  mark(ns, 1)
  mark(ns, 1)
  var m: Map[String, Int] = [:]
  count(m, "a")
  count(m, "a")
  var ks: List[K] = []
  put(O([:]), ks)
  put(A2(ks), ks)
  println("${list.len(out)} ${ns[1]} ${m["a"] ?? 0} ${list.len(ks)}")
}
"#;

fn body_of<'a>(rust: &'a str, name: &str) -> &'a str {
    let start = rust.find(&format!("fn almd_{name}(")).unwrap_or_else(|| panic!("{name} is rendered"));
    let end = rust[start..].find("\n}").expect("the body closes");
    &rust[start..start + end]
}

#[test]
fn element_writes_through_a_mut_param_edit_the_callers_value() {
    let dir = std::env::temp_dir().join(format!("almide-inout-element-write-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("prog.almd");
    std::fs::write(&src, SRC).unwrap();
    for target in [None, Some("wasm")] {
        let mut cmd = Command::new(almide());
        cmd.arg("run").arg(&src).env("ALMIDE_CERTIFY_OWNERSHIP", "fail").env("ALMIDE_RUN_PROJECT_DIR", dir.join("project"));
        if let Some(t) = target {
            cmd.args(["--target", t]);
        }
        let out = cmd.output().expect("almide");
        assert!(out.status.success(), "{target:?}: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout), "5 2 2 2\n", "{target:?}");
    }
    let rust = std::fs::read_to_string(dir.join("project/src/main.rs")).expect("the generated program");
    for name in ["add", "collect", "mark", "count", "put"] {
        let body = body_of(&rust, name);
        let sig = body.lines().next().unwrap();
        assert!(sig.contains("&mut "), "{name} does not edit the caller's value in place: `{sig}`");
        assert!(!body.contains(".extend("), "{name} copies the list it appends to:\n{body}");
    }
    let shallow = rust.find("fn __almd_shallow").map(|at| &rust[at..at + 300]).expect("the release check");
    assert!(shallow.contains("!f0.is_unique() ||"), "releasing a shared list walks its elements:\n{shallow}");
    let _ = std::fs::remove_dir_all(&dir);
}
