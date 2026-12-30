const PROGRAM: &str = r#"fn mk(s: String) -> Result[String, String] = if string.len(s) > 0 then ok(s + "!") else err("empty")

fn num(n: Int) -> Result[Int, String] = if n > 0 then ok(n) else err("neg")

effect fn both(s: String) -> (String, Int) = fan {
  mk(s)
  num(2)
}

effect fn one(s: String) -> String = fan {
  mk(s)
}

effect fn held(s: String) -> (String, String) = {
  let r: Result[String, String] = mk(s)
  fan {
    r
    mk(s)
  }
}

effect fn main() -> Unit = {
  let (a, n) = both("x")!
  println("${a} ${n} ${one("y")!}")
  let (p, q) = held("z")!
  println("${p} ${q}")
  let (u, v) = fan {
    mk("m")
    num(3)
  }
  println("${u} ${v}")
}
"#;

fn witnesses(program: &str) -> std::collections::BTreeMap<String, String> {
    let ir = almide_spine::s5::lower_to_ir("fan_block.almd", program).expect("front");
    almide_wasm::witness::start_collecting();
    let _ = almide_wasm::emit_program(&ir).expect("the structural leg lowers the probe");
    almide_wasm::witness::take().into_iter().collect()
}

fn an_offered_block_is_witnessed_and_accepted() {
    let w = witnesses(PROGRAM);
    for name in ["both", "held", "one", "main"] {
        let got = w.get(name).unwrap_or_else(|| panic!("{name} must be witnessed"));
        assert!(!got.starts_with('!'), "{name}: declined: {got:?}");
        assert!(almide_verify::check(almide_verify::Property::Ownership, got.as_bytes()), "{name}: the portable checker must accept {got:?}");
    }
    assert!(w["both"].contains("{idx|}"), "both offers its arms: {:?}", w["both"]);
}

#[test]
fn fan_blocks_witness_their_carriers_abort_and_slots() {
    an_offered_block_is_witnessed_and_accepted();
    // An arm that reads a top-level let is never offered, so the block stays
    // as written.
    let kept = PROGRAM.replace("string.len(s) > 0", "string.len(s) > FLOOR").replace("if n > 0", "if n > FLOOR");
    let w = witnesses(&format!("let FLOOR = 0\n\n{kept}"));
    let expect = [
        ("both", "ibm\n{id|im}\n{id|im}\n{|im}\n{|im}\n{|im}\n"),
        ("held", "ibambm\nibd\n{id|im}\n{|am}\n{|am}\n{|im}\n{|im}\n{|im}\n"),
        ("one", "ibm\n{id|im}\n{|im}\n{|im}\n"),
        ("main", "im\nibd\n{|ad}\n{|ad}\n{|im}\n{|ibd}\n{|ad}\n{|id}\n{|im}\n{|ibd}\n{|ad}\n\n\n{|im}\n{|id}\n{|id}\n{|im}\n{|ibd}\n\n"),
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
