use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};

type Built = (u32, Vec<(u32, u32)>);

fn number(token: &str) -> u32 {
    token[1..].parse().unwrap_or_else(|_| panic!("a witness token is a letter and a number: {token}"))
}

static COLLECTOR: Mutex<()> = Mutex::new(());

fn fields_witness(src: &str) -> String {
    let ir = almide_spine::s5::lower_to_ir("sites.almd", src).expect("front");
    let _alone = COLLECTOR.lock().unwrap_or_else(PoisonError::into_inner);
    almide_wasm::witness::start_collecting();
    almide_wasm::emit_program(&ir).expect("the structural leg lowers the probe");
    let _ = almide_wasm::witness::take();
    almide_wasm::witness::take_fields().pop().expect("a fields witness").1
}

fn built(witness: &str) -> Vec<Built> {
    let mut layouts: BTreeMap<(u32, u32), Built> = BTreeMap::new();
    let mut out = Vec::new();
    for item in witness.split(';') {
        let t: Vec<&str> = item.split_whitespace().collect();
        let kind = || (number(t[0]), number(t[1]));
        match t[0].as_bytes()[0] {
            b'L' => {
                let fields = t[4..].chunks(2).map(|p| (number(p[0]), number(p[1]))).collect();
                layouts.insert(kind(), (number(t[3]), fields));
            }
            b'k' => {
                let layout = layouts[&kind()].clone();
                let stores: Vec<u32> = t[2..].iter().map(|s| number(s)).collect();
                assert_eq!(stores, (0..layout.1.len() as u32).collect::<Vec<_>>(), "a site stores every field once, in order: {item}");
                out.push(layout);
            }
            _ => {}
        }
    }
    out
}

fn records(main: &str, want: &[Built]) {
    let witness = fields_witness(main);
    assert!(almide_verify::check(almide_verify::Property::Fields, witness.as_bytes()), "the portable checker accepts {witness}");
    let mut sites = built(&witness);
    for w in want {
        let at = sites.iter().position(|s| s == w).unwrap_or_else(|| panic!("no site {w:?} left in {witness}"));
        sites.remove(at);
    }
}

const SOME_INT: (u32, &[(u32, u32)]) = (8, &[(0, 8)]);
const SOME_HANDLE: (u32, &[(u32, u32)]) = (4, &[(0, 4)]);
const EMPTY: (u32, &[(u32, u32)]) = (0, &[]);

fn shape((z, fields): (u32, &[(u32, u32)])) -> Built {
    (z, fields.to_vec())
}

#[test]
fn json_values_record_their_tag_and_payload() {
    let src = r#"import json

fn main() -> Unit = {
  let n = list.len([1, 2])
  println(json.stringify(value.int(n)))
  println(json.stringify(value.string("a${n}")))
}
"#;
    records(src, &[shape((16, &[(0, 4), (8, 8)])), shape((16, &[(0, 4), (8, 4)]))]);
}

#[test]
fn a_closure_records_its_slots_and_captures() {
    let src = r#"fn adder(n: Int, s: String) -> (Int) -> Int = (x) => x + n + string.len(s)

fn main() -> Unit = {
  let f = adder(list.len([1, 2]), "abc")
  println(int.to_string(f(1)))
}
"#;
    let witness = fields_witness(src);
    let env = built(&witness).into_iter().find(|(z, fields)| *z >= 20 && fields.len() == 4).expect("the closure's block is a site");
    assert_eq!(env.1[..2], [(0, 4), (4, 4)]);
    let mut captured: Vec<u32> = env.1[2..].iter().map(|f| f.1).collect();
    captured.sort_unstable();
    assert_eq!(captured, [4, 8]);
}

#[test]
fn a_looked_up_element_records_the_option_it_is_put_in() {
    let src = r#"fn main() -> Unit = {
  let n = list.len([1, 2])
  let xs = [n, n + 1]
  let m = ["a": n]
  println("${map.get(m, "a") ?? 0}")
  println("${list.find(xs, (x) => x > 2) ?? 0}")
  println("${list.last(xs) ?? 0} ${list.max(xs) ?? 0} ${list.index_of(xs, 3) ?? 0}")
}
"#;
    records(src, &[shape(SOME_INT), shape(SOME_INT), shape(SOME_INT), shape(SOME_INT), shape(SOME_INT)]);
}

#[test]
fn a_pair_built_by_a_list_function_records_both_halves() {
    let pair: (u32, &[(u32, u32)]) = (16, &[(0, 8), (8, 8)]);
    let src = r#"fn main() -> Unit = {
  let n = list.len([1, 2])
  let xs = [n, n + 1]
  println("${list.enumerate(xs)}")
  println("${list.zip(xs, xs)}")
}
"#;
    records(src, &[shape(pair), shape(pair)]);
}

#[test]
fn mapping_an_option_records_the_block_it_builds() {
    let src = r#"fn pick(n: Int) -> Int? = if n > 1 then some(n) else none

fn main() -> Unit = {
  let n = list.len([1, 2])
  println(option.map(pick(n), (x) => "v${x}") ?? "-")
  println("${option.to_list(pick(n))}")
}
"#;
    records(src, &[shape(SOME_HANDLE), shape(SOME_INT)]);
}

#[test]
fn an_accumulator_that_starts_empty_is_a_site_with_no_fields() {
    let src = r#"fn main() -> Unit = {
  let n = list.len([1, 2])
  println("${string.to_list("ab" + int.to_string(n))}")
  println("${list.filter_map([n, 3], (x) => if x > 2 then some(x) else none)}")
}
"#;
    records(src, &[shape(EMPTY), shape(EMPTY)]);
}
