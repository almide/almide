const PROGRAM: &str = r#"effect fn echo(s: String) -> String = s

effect fn fresh(n: Int) -> List[Int] = [n, n]

effect fn noop(n: Int) -> Unit = {
  let xs = [n]
  let _ = list.len(xs)
}

effect fn relay(s: String) -> String = echo(s)!

effect fn twice(s: String) -> String = {
  let a = echo(s)!
  let b = echo(a)!
  a + b
}

effect fn step(n: Int) -> Int = {
  let xs = fresh(n)!
  list.len(xs)
}

effect fn opt(o: Int?) -> Int = {
  let v = o!
  v + 1
}

effect fn checked(n: Int) -> Int = if n < 0 then err("neg") else ok(n)

effect fn main() -> Unit = {
  let a = echo("a")!
  let b = fresh(2)!
  noop(1)!
  let c = relay("c")!
  let d = checked(3)!
  let e = twice("e")!
  let f = step(1)!
  let g = opt(some(1))!
  println(a)
  println(c)
}
"#;

fn witnesses() -> std::collections::BTreeMap<String, String> {
    let ir = almide_spine::s5::lower_to_ir("effect.almd", PROGRAM).expect("front");
    almide_wasm::witness::start_collecting();
    let _ = almide_wasm::emit_program(&ir).expect("the structural leg lowers the probe");
    almide_wasm::witness::take().into_iter().collect()
}

fn accepted(cert: &str) -> bool {
    almide_verify::check(almide_verify::Property::Ownership, cert.as_bytes())
}

#[test]
fn effect_frames_witness_the_carrier_and_unhooked_exits_decline() {
    let w = witnesses();
    let expect = [
        ("echo", "am\nim\n"),
        ("fresh", "im\nim\n"),
        ("noop", "ibd\nim\n"),
    ];
    for (name, cert) in expect {
        let got = w.get(name).unwrap_or_else(|| panic!("{name} must be witnessed; got {:?}", w.get(name)));
        assert_eq!(got, cert, "{name}");
        assert!(accepted(got), "{name}: the portable checker must accept {got:?}");
    }
    assert_eq!(w.get("relay").map(String::as_str), Some("\n\n"));
    let bang = [
        ("step", "{ibadm|ibd}\n{|ad}\n{|im}\n"),
        ("twice", "\n{ibadm|ibd}\n{|ad}\nib{admx|}d\n{|ad}\n{|im}\n{|im}\n"),
        ("opt", "\n{|im}\n{|im}\n"),
    ];
    for (name, cert) in bang {
        let got = w.get(name).unwrap_or_else(|| panic!("{name} must be witnessed"));
        assert_eq!(got, cert, "{name}");
        assert!(accepted(got), "{name}: the portable checker must accept {got:?}");
    }
    assert!(!accepted("i{amx|}d\n"));
    assert_eq!(w.get("checked").map(String::as_str), Some("{|im}\n{|im}\n{|im}\n"));
    assert!(accepted(w.get("checked").map(String::as_str).unwrap_or("")));
}
