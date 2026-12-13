#![allow(dead_code)]

const NEEDED_LEGS: Legs = Legs { native: true, wasm_opt: false, interp: true };
const GATE_SOURCE: &str = include_str!("wasm_runtime_interp_oracle.rs");

include!("wasm_runtime_test_parts/common.rs");
include!("wasm_runtime_test_parts/interp_leg.rs");
include!("wasm_runtime_test_parts/corpus.rs");

#[test]
fn interp_cross_target_spec() {
    let Some(legs) = corpus() else {
        eprintln!("interp_cross_target_spec: toolchain unavailable — skipping");
        return;
    };
    let total = legs.len();

    let mut agreed = 0usize;
    let mut skipped: Vec<(String, String)> = Vec::new();
    let mut both_backends_wrong: Vec<String> = Vec::new();
    let mut backend_split: Vec<String> = Vec::new();

    for l in legs {
        let name = &l.name;
        let (ic, iout, ierr) = match l.interp() {
            InterpLeg::Ran(c, o, e) => (*c, o.clone(), e.clone()),
            InterpLeg::Skip(reason) => {
                skipped.push((name.clone(), reason.clone()));
                continue;
            }
        };
        let native = l.native();
        let (nc, nout, nerr) = (native.0, native.1.clone(), native.2.clone());
        let (wc, wout, werr) = (l.wasm.0, l.wasm.1.clone(), l.wasm.2.clone());

        let native_wasm_agree = nc == wc && nout == wout && nerr == werr;
        let interp_matches_native = ic == nc && iout == nout && ierr == nerr;

        if native_wasm_agree {
            if interp_matches_native {
                agreed += 1;
            } else {
                both_backends_wrong.push(format!(
                    "{name}:\n  interp:  exit={ic} stdout={iout:?} stderr={ierr:?}\n  \
                     native:  exit={nc} stdout={nout:?} stderr={nerr:?}\n  \
                     wasm:    exit={wc} stdout={wout:?} stderr={werr:?}\n  \
                     → native==wasm consensus, interp dissents. Diagnose: is the \
                     interpreter wrong (fix it) or is this a BOTH-BACKENDS-WRONG bug?"
                ));
            }
        } else {
            let sides_with = if interp_matches_native {
                "native"
            } else if ic == wc && iout == wout && ierr == werr {
                "wasm"
            } else {
                "neither"
            };
            backend_split.push(format!(
                "{name}: native!=wasm (owned by wasm_cross gate); interp sides with {sides_with}\n  \
                 interp:  exit={ic} stdout={iout:?} stderr={ierr:?}\n  \
                 native:  exit={nc} stdout={nout:?} stderr={nerr:?}\n  \
                 wasm:    exit={wc} stdout={wout:?} stderr={werr:?}"
            ));
        }
    }

    eprintln!(
        "\ninterp_cross_target_spec (3-way oracle): {total} fixtures | \
         {agreed} interp==native==wasm | {} skipped | {} backend-split | {} interp-dissent",
        skipped.len(),
        backend_split.len(),
        both_backends_wrong.len()
    );
    eprintln!("\n  Skips (interpreter self-reported out-of-scope — never silent):");
    for (n, r) in &skipped {
        eprintln!("    - {n}: {r}");
    }
    if !backend_split.is_empty() {
        eprintln!(
            "\n  Backend splits (native!=wasm; owned by wasm_cross gate, interp tie-break logged):"
        );
        for s in &backend_split {
            eprintln!("    ~ {s}");
        }
    }

    if !both_backends_wrong.is_empty() {
        panic!(
            "\n\n========================================================================\n\
             BOTH-BACKENDS-WRONG SUSPECT(S): the interpreter (an independent spec\n\
             sharing no codegen pass with either backend) dissents from a\n\
             native==wasm consensus on {} fixture(s). The 2-way gate is blind to\n\
             this. For EACH: decide is the interpreter wrong (fix it) or did we\n\
             just find a bug both backends share (report + fix the backends)?\n\
             ========================================================================\n\n{}\n",
            both_backends_wrong.len(),
            both_backends_wrong.join("\n\n")
        );
    }
}
