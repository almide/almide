const PROGRAM: &str = r#"type Pt = { name: String, n: Int, tags: List[String] }

fn point(s: String) -> Pt = Pt { name: s, n: 2, tags: [] }

fn renamed(p: Pt, s: String) -> Pt = { ...p, name: s }

fn bumped(p: Pt) -> Pt = { ...p, n: p.n + 1 }

fn tagged(p: Pt) -> Pt = { ...p, tags: ["x"] }

fn local_base(s: String) -> Int = {
  let p = point(s)
  let q = { ...p, n: 5 }
  q.n + p.n
}

fn fresh_base(s: String) -> Int = {
  let q = { ...point(s), n: 3 }
  q.n
}

effect fn main() -> Unit = {
  let p = point("a")
  println("${renamed(p, "b").name} ${bumped(p).n} ${list.len(tagged(p).tags)}")
  println("${local_base("c")} ${fresh_base("d")}")
}
"#;

fn witnesses() -> std::collections::BTreeMap<String, String> {
    let ir = almide_spine::s5::lower_to_ir("spread.almd", PROGRAM).expect("front");
    almide_wasm::witness::start_collecting();
    let _ = almide_wasm::emit_program(&ir).expect("the structural leg lowers the probe");
    almide_wasm::witness::take().into_iter().collect()
}

#[test]
fn spread_records_witness_their_field_stores_and_release_a_produced_base() {
    let w = witnesses();
    let expect = [
        ("renamed", "im\nam\nid\nim\n"),
        ("bumped", "ibm\nim\n"),
        ("tagged", "im\nim\nim\nid\nim\n"),
        ("local_base", "\nibbd\nibd\n"),
        ("fresh_base", "\nid\nibd\n"),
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
