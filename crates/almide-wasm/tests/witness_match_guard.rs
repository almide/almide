const PROGRAM: &str = r#"type R = { k: String, n: Int }

fn heavier(x: R, r: R) -> Bool = x.n > r.n

fn eq_guard(o: R?, r: R) -> String = match o {
  some(x) if x == r => "same",
  some(x) if x != r => "diff:${x.k}",
  _ => "none",
}

fn call_guard(o: R?, r: R) -> String = match o {
  some(x) if heavier(x, r) => "heavier:${x.n}",
  some(_) => "lighter",
  none => "none",
}

fn len_guard(v: Result[Int, String]) -> String = match v {
  err(e) if string.len(e) > 3 => "long-err",
  err(_) => "short-err",
  ok(n) => "ok:${n}",
}

fn or_guard(v: Result[Int, String], x: Int?) -> Int = match v {
  err(_) if (x ?? 0) % 2 == 0 => 100,
  err(_) => 1,
  ok(n) => n,
}

effect fn seen(k: Int) -> Bool = {
  println("seen ${k}")
  ok(k > 1)
}

effect fn bang_guard(n: Int) -> Int = match n {
  1 if seen(n)! => 10,
  _ if seen(n + 1)! => 20,
  _ => 0,
}

fn binds_guard(o: Int?) -> Int = match o {
  some(x) if { let y = x + 1
  y > 2 } => x,
  _ => 0,
}

effect fn main() -> Unit = {
  let r = R { k: "a", n: 2 }
  println("${eq_guard(some(R { k: "a", n: 2 }), r)} ${eq_guard(some(R { k: "b", n: 1 }), r)}")
  println("${call_guard(some(R { k: "c", n: 5 }), r)} ${len_guard(err("long"))} ${or_guard(err("e"), some(2))}")
  println("${bang_guard(1)!} ${bang_guard(3)!} ${binds_guard(some(4))}")
}
"#;

fn witnesses() -> std::collections::BTreeMap<String, String> {
    let ir = almide_spine::s5::lower_to_ir("match_guard.almd", PROGRAM).expect("front");
    almide_wasm::witness::start_collecting();
    let _ = almide_wasm::emit_program(&ir).expect("the structural leg lowers the probe");
    almide_wasm::witness::take().into_iter().collect()
}

fn accepted(cert: &str) -> bool {
    almide_verify::check(almide_verify::Property::Ownership, cert.as_bytes())
}

#[test]
fn guarded_arms_witness_on_their_own_path_and_a_binding_guard_on_every_path_past_it() {
    let w = witnesses();
    for name in ["eq_guard", "call_guard", "len_guard", "or_guard"] {
        let cert = w.get(name).unwrap_or_else(|| panic!("{name} is witnessed: {w:?}"));
        assert!(!cert.starts_with('!'), "{name} no longer declines match-guard: {cert:?}");
        assert!(accepted(cert), "{name}: the portable checker must accept {cert:?}");
    }
    assert_eq!(w["eq_guard"], "\n\n\n{|im}\n\n{|im}\n{|im}\nim\n");
    assert_eq!(w["call_guard"], "\n\n\n{|im}\n{|im}\n{|im}\nim\n");
    assert_eq!(w["len_guard"], "\n\n{|im}\n{|im}\n{|im}\nim\n");
    assert_eq!(w["or_guard"], "\n\n");
    assert_eq!(w["binds_guard"], "\n");
    assert_eq!(w["bang_guard"], "{ibadmx|}{ibdx|}{|ibd}\n{ibadmx|}{|ibd}\n{|im}\n");
    assert!(accepted(&w["bang_guard"]));
    let leak = w["bang_guard"].replacen("{ibdx|}", "{ibx|}", 1);
    assert!(!accepted(&leak), "a fall-through leak of a guard-bound carrier was accepted: {leak:?}");
}
