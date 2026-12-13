const PROGRAM: &str = r#"fn total(xs: List[Int]) -> Int = match xs {
  [] => 0,
  [h, ..t] => h + total(t),
}

fn tail_of(xs: List[String]) -> List[String] = match xs {
  [..t] => t
}

fn guarded(xs: List[String]) -> Int = match xs {
  [h, ..t] if h == "k" => list.len(t),
  _ => 0,
}

fn check(xs: List[String]) -> Result[Int, String] = if list.len(xs) > 9 then err("long") else ok(list.len(xs))

effect fn leaves(xs: List[String]) -> Int = match xs {
  [_, ..t] => check(t)!,
  _ => 0,
}

fn guard_exit(xs: List[String]) -> Int = match xs {
  [h, ..t] => {
    guard h == "k" else list.len(t)
    0
  },
  _ => 1,
}

fn walk(xs: List[String], acc: Int) -> Int = match xs {
  [h, ..t] => walk(t, acc + string.len(h)),
  [] => acc,
}

fn jumps(xs: List[String]) -> Int = {
  var acc = 0
  for i in 0..<3 {
    match xs {
      [h, ..t] => {
        if i == 1 then continue else ()
        if h == "q" then break else ()
        acc = acc + list.len(t)
      },
      _ => (),
    }
  }
  acc
}

effect fn main() -> Unit = {
  println("${total([1, 2, 3])} ${list.len(tail_of(["a", "b"]))} ${guarded(["k", "j"])} ${leaves(["x", "y"])!}")
  println("${guard_exit(["a"])} ${walk(["a", "b"], 0)} ${jumps(["q", "r"])}")
}
"#;

fn witnesses() -> std::collections::BTreeMap<String, String> {
    let ir = almide_spine::s5::lower_to_ir("list_rest.almd", PROGRAM).expect("front");
    almide_wasm::witness::start_collecting();
    let _ = almide_wasm::emit_program(&ir).expect("the structural leg lowers the probe");
    almide_wasm::witness::take().into_iter().collect()
}

#[test]
fn named_list_rests_are_born_and_released_by_their_arm() {
    let w = witnesses();
    let expect = [
        ("total", "\n{|ibd}\n"),
        ("tail_of", "\nibamd\nim\n"),
        ("leaves", "\n{|ibamd}\n{|im}\n"),
        ("guard_exit", "\n\n{ibdx|}{|id}\n"),
        ("walk", "ibd\n\n{|ibamd}\n"),
        ("jumps", "\n\n\n{idx|}{|ibd}\n"),
    ];
    for (name, cert) in expect {
        let got = w.get(name).unwrap_or_else(|| panic!("{name} must be witnessed"));
        assert_eq!(got, cert, "{name}");
        assert!(
            almide_verify::check(almide_verify::Property::Ownership, got.as_bytes()),
            "{name}: the portable checker must accept {got:?}"
        );
    }
    let guarded = w.get("guarded").map(String::as_str);
    assert_eq!(guarded, Some("\n\n{x|}{ibdx|}id\n"));
    assert!(
        almide_verify::check(almide_verify::Property::Ownership, guarded.unwrap_or_default().as_bytes()),
        "guarded: the portable checker must accept {guarded:?}"
    );
}
