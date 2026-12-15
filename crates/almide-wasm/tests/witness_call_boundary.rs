const PROGRAM: &str = r#"fn take(xs: List[Int]) -> Int = 3

fn mk(n: Int) -> List[Int] = {
  let a = [n, n]
  a
}

fn pass(a: List[Int]) -> Int = take(a)

fn both(a: List[Int], b: List[Int]) -> Int = {
  let r = take(a)
  take(b)
}

fn owned_tail() -> List[Int] = mk(3)

fn fresh_tail() -> List[Int] = [1, 2]

fn bind_then_pass() -> Int = {
  let x = mk(3)
  take(x)
}

fn temp_arg() -> Int = take([1, 2])

fn self_tail(a: List[Int], n: Int) -> Int = self_tail(a, n)

effect fn main() -> Unit =
  println("${pass([1])} ${both([1], [2])} ${bind_then_pass()} ${temp_arg()} ${fresh_tail() |> list.len} ${owned_tail() |> list.len}")
"#;

fn witnesses() -> std::collections::BTreeMap<String, String> {
    let ir = almide_spine::s5::lower_to_ir("b1.almd", PROGRAM).expect("front");
    almide_wasm::witness::start_collecting();
    let _ = almide_wasm::emit_program(&ir).expect("the structural leg lowers the probe");
    almide_wasm::witness::take().into_iter().collect()
}

#[test]
fn the_call_boundary_shapes_witness_exactly_and_balance() {
    let w = witnesses();
    let expect = [
        ("pass", "ibamd\n"),
        ("both", "ibamd\nibamd\n"),
        ("owned_tail", "\n"),
        ("fresh_tail", "im\n"),
        ("bind_then_pass", "ibamd\n"),
        ("temp_arg", "im\n"),
    ];
    for (name, cert) in expect {
        let got = w.get(name).unwrap_or_else(|| panic!("{name} must be witnessed (gate declined it); witnessed: {:?}", w.keys()));
        assert_eq!(got, cert, "{name}");
        assert!(almide_wasm::witness::balanced(got), "{name} must balance");
    }
    assert_eq!(w.get("self_tail").map(String::as_str), Some("\n"), "self_tail is the next activation");
    assert_eq!(w.get("take").map(String::as_str), Some("id\n"));
}
