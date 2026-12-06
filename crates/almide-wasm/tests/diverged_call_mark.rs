//! #5013 — a call control never comes back from is followed by
//! `unreachable` in the bytes (src/diverge.rs, `witness_diverged`).
//!
//! The mark changes no behaviour: the callee aborts either way. It is there
//! for the engine, which keeps a block that ends in a trap out of the hot
//! path's register allocation — so the claim tested is the mark's PLACE
//! (after the diverging call, and after no other), and that both ways
//! through the program still do what the interpreter does.

mod harness;
use harness::run_wasm;

const PROGRAM: &str = r#"fn fail(what: String) -> Unit = panic("bad ${what}")

fn refuse(n: Int) -> Unit = if n < 0 - 9 then fail("low") else fail("negative")

fn checked(n: Int) -> Int = {
  if n < 0 then refuse(n) else ()
  n * 2
}

fn total(xs: List[Int]) -> Int = {
  var acc = 0
  for x in xs {
    acc = acc + checked(x)
  }
  acc
}

fn main() -> Unit = println("${total(INPUT)}")
"#;

fn emit(input: &str) -> Vec<u8> {
    let ir = almide_spine::s5::lower_to_ir("diverged_mark.almd", &PROGRAM.replace("INPUT", input)).expect("lowers");
    almide_wasm::emit_program(&ir).expect("emits")
}

/// One function's calls in order: the callee's index, and whether
/// `unreachable` is the instruction after the call.
type Calls = Vec<(u32, bool)>;

/// The exported function indices by name, and the calls of every function
/// by its index.
fn calls(bytes: &[u8]) -> (std::collections::HashMap<String, u32>, Vec<Calls>) {
    use wasmparser::{Operator, Parser, Payload, TypeRef};
    let (mut exports, mut bodies, mut imported) = (std::collections::HashMap::new(), Vec::new(), 0usize);
    for payload in Parser::new(0).parse_all(bytes) {
        match payload.expect("valid module") {
            Payload::ImportSection(r) => {
                for group in r {
                    for item in group.expect("imports") {
                        imported += usize::from(matches!(item.expect("import").1.ty, TypeRef::Func(_)));
                    }
                }
            }
            Payload::ExportSection(r) => {
                for e in r {
                    let e = e.expect("export");
                    exports.insert(e.name.to_string(), e.index);
                }
            }
            Payload::CodeSectionEntry(body) => {
                let (mut seen, mut last) = (Vec::new(), None);
                for op in body.get_operators_reader().expect("operators") {
                    let op = op.expect("op");
                    if let Some(callee) = last.take() {
                        seen.push((callee, matches!(op, Operator::Unreachable)));
                    }
                    if let Operator::Call { function_index } = op {
                        last = Some(function_index);
                    }
                }
                bodies.push(seen);
            }
            _ => {}
        }
    }
    let mut all = vec![Vec::new(); imported];
    all.extend(bodies);
    (exports, all)
}

/// `checked` calls `refuse`, which never comes back: the mark follows. `total`
/// calls `checked`, which does: no mark.
#[test]
fn the_mark_follows_a_diverging_call_and_no_other() {
    let (exports, bodies) = calls(&emit("[1, 2, 3]"));
    let (checked, refuse, total) = (exports["checked"], exports["refuse"], exports["total"]);
    let to = |from: u32, callee: u32| -> Vec<bool> {
        bodies[from as usize].iter().filter(|(c, _)| *c == callee).map(|(_, marked)| *marked).collect()
    };
    assert_eq!(to(checked, refuse), [true], "`checked` calls `refuse` once, and control does not come back");
    assert_eq!(to(total, checked), [false], "`total` calls `checked` once, and goes on");
}

/// Both ways through: the sum when nothing is refused, and the abort with
/// its message when something is — the same exit code as the interpreter's.
#[test]
fn the_program_runs_and_aborts_as_before() {
    let run = run_wasm(&emit("[1, 2, 3]")).expect("runs");
    assert_eq!((run.exit, run.stdout.as_str()), (0, "12\n"), "{}", run.stderr);
    let src = PROGRAM.replace("INPUT", "[4, 0 - 1, 5]");
    let (wasm, interp) = (
        run_wasm(&emit("[4, 0 - 1, 5]")).expect("runs"),
        almide_spine::s5::run_file("diverged_mark.almd", &src).expect("interp runs"),
    );
    assert_ne!(wasm.exit, 0, "the refused input aborts");
    assert_eq!(wasm.exit, interp.exit, "wasm and the interpreter exit alike: {} / {}", wasm.stderr, interp.stderr);
    assert_eq!(wasm.stdout, interp.stdout);
    assert!(wasm.stderr.contains("bad negative"), "{}", wasm.stderr);
}
