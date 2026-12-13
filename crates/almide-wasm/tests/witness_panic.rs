const PROGRAM: &str = r#"fn mk(n: Int) -> String = "m${n}"

fn tail_pure(n: Int) -> Int = if n > 0 then n else panic("tail ${n}")

fn from_call(n: Int) -> Int = if n > 0 then n else panic(mk(n))

fn plain(n: Int) -> Int = if n > 0 then n else panic("plain")

fn label(n: Int) -> String = {
  let l = if n < 0 then panic("neg ${n}") else "n=${n}"
  l + "!"
}

fn main() -> Unit = {
  println("${tail_pure(1)} ${from_call(2)} ${plain(3)} ${label(4)}")
}
"#;

fn witnesses() -> std::collections::BTreeMap<String, String> {
    let ir = almide_spine::s5::lower_to_ir("panic.almd", PROGRAM).expect("front");
    almide_wasm::witness::start_collecting();
    let _ = almide_wasm::emit_program(&ir).expect("the structural leg lowers the probe");
    almide_wasm::witness::take().into_iter().collect()
}

#[test]
fn panics_abort_and_discharge_their_message() {
    let w = witnesses();
    let expect = [
        ("tail_pure", "{|id}\n{|it}\n"),
        ("from_call", "{|id}\n{|it}\n"),
        ("plain", "{|id}\n"),
        ("label", "{|id}\n{|it}\n{|im}\n{|im}\n{|im}\n"),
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
