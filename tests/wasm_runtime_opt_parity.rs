#![allow(dead_code)]

const NEEDED_LEGS: Legs = Legs { native: false, wasm_opt: true, interp: false };
const GATE_SOURCE: &str = include_str!("wasm_runtime_opt_parity.rs");

include!("wasm_runtime_test_parts/common.rs");
include!("wasm_runtime_test_parts/interp_leg.rs");
include!("wasm_runtime_test_parts/corpus.rs");

#[test]
fn wasm_opt_parity_spec() {
    let Some(legs) = corpus() else { return };
    if legs.iter().all(|l| l.wasm_opt().is_none()) {
        eprintln!("wasm_opt_parity_spec: wasm-opt unavailable — skipping");
        return;
    }

    let mut passed = 0;
    let mut failed: Vec<String> = Vec::new();
    for l in legs {
        let Some(opt) = l.wasm_opt() else { continue };
        if &l.wasm == opt {
            passed += 1;
        } else {
            let (pc, pout, perr) = &l.wasm;
            let (oc, oout, oerr) = opt;
            let name = &l.name;
            failed.push(format!(
                "{name}: wasm-opt changed observable behavior\n  plain:     exit={pc} stdout={pout:?} stderr={perr:?}\n  wasm-opt:  exit={oc} stdout={oout:?} stderr={oerr:?}"
            ));
        }
    }

    eprintln!("\nwasm_opt_parity_spec (gate): {passed} equal, {} mismatch(es)", failed.len());
    if !failed.is_empty() {
        panic!("\n{} wasm-opt parity gate problem(s):\n\n{}", failed.len(), failed.join("\n\n"));
    }
}
