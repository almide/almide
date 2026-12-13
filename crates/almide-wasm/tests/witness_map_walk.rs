const PROGRAM: &str = r#"fn make(n: Int) -> Map[String, Int] = ["a": n, "b": n + 1]

fn walk(m: Map[String, Int]) -> Int = {
  var t = 0
  for (k, v) in m {
    t = t + v + string.len(k)
  }
  t
}

fn walk_fresh(n: Int) -> Int = {
  var t = 0
  for (_, v) in make(n) {
    t = t + v
  }
  t
}

fn check(s: String) -> Result[Int, String] = if s == "z" then err("z") else ok(1)

effect fn walk_exit(m: Map[String, Int]) -> Int = {
  var t = 0
  for (k, _) in m {
    t = t + check(k)!
  }
  t
}

fn walk_guard(m: Map[String, Int]) -> Int = {
  for (_, v) in m {
    guard v < 4 else v
  }
  0
}

effect fn main() -> Unit = {
  let m = make(3)
  println("${walk(m)} ${walk_fresh(4)} ${walk_exit(m)!} ${walk_guard(m)}")
}
"#;

fn witnesses() -> std::collections::BTreeMap<String, String> {
    let ir = almide_spine::s5::lower_to_ir("map_walk.almd", PROGRAM).expect("front");
    almide_wasm::witness::start_collecting();
    let _ = almide_wasm::emit_program(&ir).expect("the structural leg lowers the probe");
    almide_wasm::witness::take().into_iter().collect()
}

#[test]
fn map_walks_witness_the_cursor_credit_and_views() {
    let w = witnesses();
    let expect = [
        ("walk", "\nad\n\n"),
        ("walk_fresh", "ibd\nad\n\n"),
        ("walk_exit", "\nad\n\n\n{ibadm|ibd}\nim\n"),
        ("walk_guard", "\nad\n\n"),
    ];
    for (name, cert) in expect {
        let got = w.get(name).unwrap_or_else(|| panic!("{name} must be witnessed"));
        assert_eq!(got, cert, "{name}");
        assert!(
            almide_verify::check(almide_verify::Property::Ownership, got.as_bytes()),
            "{name}: the portable checker must accept {got:?}"
        );
    }
}
