const PROGRAM: &str = r#"type Pt = { name: String, n: Int, tag: String = "t" }

type Ev =
  | Scroll { label: String, dy: Int }
  | Idle

fn scroll(s: String) -> Ev = Scroll { label: s, dy: 3 }

fn pair(s: String) -> (String, Int) = (s, 1)

fn pair_fresh(n: Int) -> (List[Int], Int) = ([n], n)

fn point(s: String) -> Pt = Pt { name: s, n: 2 }

fn left(p: (String, Int)) -> String = {
  let (a, _) = p
  a
}

fn left_call(s: String) -> Int = {
  let (a, n) = pair(s)
  string.len(a) + n
}

fn hello(name: String, k: Int) -> String = "hi ${name} ${k}!"

fn shout(name: String) -> Unit = println("hey ${name}")

fn fl(x: Float) -> String = "x=${x}"

fn subj(a: Int, b: Int) -> Int = match (a, b) {
  (0, _) => 0,
  _ => 1,
}

effect fn main() -> Unit = {
  println("${left(pair("x"))} ${list.len(pair_fresh(3).0)} ${point("p").name}")
  println("${left_call("ab")} ${hello("y", 2)} ${fl(1.5)} ${subj(0, 1)}")
  shout("z")
  match scroll("w") {
    Scroll { label, dy } => println("${label} ${dy}"),
    Idle => (),
  }
}
"#;

fn witnesses() -> std::collections::BTreeMap<String, String> {
    let ir = almide_spine::s5::lower_to_ir("aggregates.almd", PROGRAM).expect("front");
    almide_wasm::witness::start_collecting();
    let _ = almide_wasm::emit_program(&ir).expect("the structural leg lowers the probe");
    almide_wasm::witness::take().into_iter().collect()
}

fn accepted(cert: &str) -> bool {
    almide_verify::check(almide_verify::Property::Ownership, cert.as_bytes())
}

#[test]
fn aggregates_witness_exactly_and_unhooked_shapes_decline() {
    let w = witnesses();
    let expect = [
        ("pair", "am\nim\n"),
        ("pair_fresh", "im\nim\n"),
        ("point", "am\nim\nim\n"),
        ("scroll", "am\nim\n"),
        ("left", "\nam\n"),
        ("left_call", "\nibd\n\n"),
        ("hello", "\nim\n"),
        ("shout", "\n"),
    ];
    for (name, cert) in expect {
        let got = w.get(name).unwrap_or_else(|| panic!("{name} must be witnessed; got {:?}", w.get(name)));
        assert_eq!(got, cert, "{name}");
        assert!(accepted(got), "{name}: the portable checker must accept {got:?}");
    }
    let fl = w.get("fl").map(String::as_str);
    assert_eq!(fl, Some("id\nim\n"));
    assert!(accepted(fl.unwrap()), "fl: the portable checker must accept {fl:?}");
    let subj = w.get("subj").map(String::as_str);
    assert_eq!(subj, Some("ibd\n"));
    assert!(accepted(subj.unwrap()), "subj: the portable checker must accept {subj:?}");
}
