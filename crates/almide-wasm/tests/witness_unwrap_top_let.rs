const PROGRAM: &str = r#"fn mk(s: String) -> Result[String, String] = if s == "" then err("empty")
else ok(s + "!")

fn inc() -> Result[(Int) -> Int, String] = ok((x) => x + 1)

fn call(f: (Int) -> Int) -> Int = f(1)

let word = mk("a")

let step = inc()

var slot = mk("b")

effect fn shout() -> String = word!

effect fn bound() -> Int = {
  let f = step!
  f(1)
}

effect fn passed() -> Int = call(step!)

effect fn from_var() -> String = slot!

effect fn main() -> Unit = {
  println(word!)
  println("${call(step!)}")
  println(shout()!)
  println("${bound()!} ${passed()!}")
  slot = mk("c")
  println(from_var()!)
}
"#;

fn witnesses() -> std::collections::BTreeMap<String, String> {
    let ir = almide_spine::s5::lower_to_ir("unwrap_top_let.almd", PROGRAM).expect("front");
    almide_wasm::witness::start_collecting();
    let _ = almide_wasm::emit_program(&ir).expect("the structural leg lowers the probe");
    almide_wasm::witness::take().into_iter().collect()
}

fn accepted(cert: &str) -> bool {
    almide_verify::check(almide_verify::Property::Ownership, cert.as_bytes())
}

#[test]
fn a_top_level_let_under_bang_is_read_as_a_view() {
    let w = witnesses();
    let pinned = [
        ("shout", "{|am}\n{|am}\n{|im}\n"),
        ("bound", "{|am}\n{|ad}\n{|im}\n"),
        ("passed", "{|am}\n{|am}\n{|im}\n"),
    ];
    for (name, want) in pinned {
        let cert = w.get(name).unwrap_or_else(|| panic!("{name} is witnessed: {w:?}"));
        assert!(!cert.starts_with('!'), "{name} no longer certifies a `!` over a top-level let: {cert:?}");
        assert!(accepted(cert), "{name}: the portable checker must accept {cert:?}");
        assert_eq!(cert, want, "{name}");
    }
    let main = &w["main"];
    assert!(!main.starts_with('!'), "main no longer certifies a `!` over a top-level let: {main:?}");
    assert!(accepted(main), "main: the portable checker must accept {main:?}");

    assert_eq!(w["from_var"], "!decline:unwrap:borrowed-temp\n");

    for (bad, what) in [("{|a}\n{|am}\n{|im}\n", "share left over"), ("{|amm}\n{|am}\n{|im}\n", "left twice")] {
        assert!(!accepted(bad), "{what}: the checker must refuse {bad:?}");
    }
}
