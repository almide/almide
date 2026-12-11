use std::collections::BTreeSet;

use wasmparser::{ExternalKind, Operator, Parser, Payload};

fn module(source: &str) -> Vec<u8> {
    let ir = almide_spine::s5::lower_to_ir("used_locals.almd", source).expect("the program lowers");
    almide_wasm::emit_program(&ir).expect("the program emits")
}

fn unused_locals(wasm: &[u8], export: &str) -> (usize, Vec<u32>) {
    let (mut imports, mut index, mut params, mut types) = (0u32, None, Vec::new(), Vec::new());
    let mut bodies = Vec::new();
    for payload in Parser::new(0).parse_all(wasm) {
        match payload.expect("the module parses") {
            Payload::TypeSection(r) => {
                for group in r {
                    for t in group.expect("a type").into_types() {
                        params.push(t.unwrap_func().params().len() as u32);
                    }
                }
            }
            Payload::ImportSection(r) => {
                for group in r {
                    for item in group.expect("imports") {
                        imports += u32::from(matches!(item.expect("an import").1.ty, wasmparser::TypeRef::Func(_)));
                    }
                }
            }
            Payload::FunctionSection(r) => types.extend(r.into_iter().map(|t| t.expect("a type index"))),
            Payload::ExportSection(r) => {
                for e in r {
                    let e = e.expect("an export");
                    if e.name == export && e.kind == ExternalKind::Func {
                        index = Some(e.index);
                    }
                }
            }
            Payload::CodeSectionEntry(b) => bodies.push(b),
            _ => {}
        }
    }
    let at = (index.expect("the export exists") - imports) as usize;
    let first = params[types[at] as usize];
    let declared: u32 = bodies[at].get_locals_reader().expect("locals").into_iter().map(|g| g.expect("a group").0).sum();
    let mut named = BTreeSet::new();
    for op in bodies[at].get_operators_reader().expect("a body") {
        if let Operator::LocalGet { local_index } | Operator::LocalSet { local_index } | Operator::LocalTee { local_index } =
            op.expect("an instruction")
        {
            named.insert(local_index);
        }
    }
    (declared as usize, (first..first + declared).filter(|l| !named.contains(l)).collect())
}

#[test]
fn a_recursive_function_declares_only_the_locals_it_names() {
    let wasm = module(
        "fn sum(n: Int) -> Int = if n == 0 then 0 else n + sum(n - 1)\n\
         fn build(n: Int) -> List[Int] = if n == 0 then [] else build(n - 1) + [n]\n\
         effect fn main() -> Unit = println(\"${sum(3)} ${list.len(build(3))}\")\n",
    );
    for (export, most) in [("sum", 2), ("build", 8)] {
        let (declared, unused) = unused_locals(&wasm, export);
        assert_eq!(unused, Vec::<u32>::new(), "`{export}` declares locals its body never names");
        assert!(declared <= most, "`{export}` declares {declared} locals; each one costs a recursive call stack space");
    }
}
