use wasmparser::{Operator, Parser, Payload, TypeRef};

const SRC: &str = r#"@extern(wasm, "js", "make")
fn make(size: Int) -> Int = _

fn named(n: Int) -> Int = make(n * 4)

fn closure(n: Int) -> Int = {
  let room = (k) => make(k * 4)
  room(n)
}

fn passed(xs: List[Int]) -> List[Int] = xs |> list.map(make)

@export(wasm, "run")
fn run(n: Int) -> Int = named(n) + closure(n) + list.len(passed([n, n]))

effect fn main() -> Unit = println(int.to_string(run(1)))
"#;

fn tail_calls_into_imports(bytes: &[u8]) -> (usize, Vec<u32>) {
    let mut imports = 0u32;
    let mut tail = 0usize;
    let mut into = Vec::new();
    for payload in Parser::new(0).parse_all(bytes) {
        match payload.expect("parse") {
            Payload::ImportSection(r) => {
                for i in r.into_imports() {
                    imports += u32::from(matches!(i.expect("import").ty, TypeRef::Func(_)));
                }
            }
            Payload::CodeSectionEntry(body) => {
                for op in body.get_operators_reader().expect("ops") {
                    if let Operator::ReturnCall { function_index } = op.expect("op") {
                        tail += 1;
                        if function_index < imports {
                            into.push(function_index);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    (tail, into)
}

#[test]
fn a_call_into_a_host_import_is_never_a_tail_call() {
    let ir = almide_spine::s5::lower_to_ir("extern_tail_call.almd", SRC).expect("front");
    let bytes = almide_wasm::emit_program(&ir).expect("emit");
    wasmparser::Validator::new().validate_all(&bytes).expect("valid");
    let (_, into) = tail_calls_into_imports(&bytes);
    assert!(into.is_empty(), "return_call into host imports {into:?}");
}

#[test]
fn a_tail_call_between_program_functions_stays_a_tail_call() {
    let src = "fn even(n: Int) -> Bool = if n == 0 then true else odd(n - 1)\n\nfn odd(n: Int) -> Bool = if n == 0 then false else even(n - 1)\n\n@export(wasm, \"run\")\nfn run(n: Int) -> Int = if even(n) then 1 else 0\n\n\neffect fn main() -> Unit = println(int.to_string(run(3)))\n";
    let ir = almide_spine::s5::lower_to_ir("program_tail_call.almd", src).expect("front");
    let bytes = almide_wasm::emit_program(&ir).expect("emit");
    let (tail, into) = tail_calls_into_imports(&bytes);
    assert!(into.is_empty());
    assert!(tail > 0, "even and odd reach each other by return_call");
}
