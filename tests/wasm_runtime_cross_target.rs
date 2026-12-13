//! native and wasm targets. Native is the reference; a `// @xt-allow:` line

#![allow(dead_code)]

const NEEDED_LEGS: Legs = Legs { native: true, wasm_opt: false, interp: false };
const GATE_SOURCE: &str = include_str!("wasm_runtime_cross_target.rs");

include!("wasm_runtime_test_parts/common.rs");
include!("wasm_runtime_test_parts/interp_leg.rs");
include!("wasm_runtime_test_parts/corpus.rs");

#[test]
fn wasm_cross_target_spec() {
    // native and wasm. A `// @xt-allow: <reason + tracking ref>` line marks a
    let Some(legs) = corpus() else { return };

    let mut passed = 0;
    let mut allowed: Vec<String> = Vec::new();
    let mut stale: Vec<String> = Vec::new();
    let mut failed: Vec<String> = Vec::new();

    for l in legs {
        let name = &l.name;
        let native = l.native();
        let (rc, rout, rerr) = (native.0, &native.1, &native.2);
        if l.wasm.0 == i32::MIN && l.wasm.1 == "<panicked>" {
            failed.push(format!("{name}: WASM build/run panicked"));
            continue;
        }
        if l.wasm.0 == i32::MIN && l.wasm.1 == "<wasmtime-spawn-failed>" {
            failed.push(format!("{name}: wasmtime could not be spawned mid-run"));
            continue;
        }
        let (wc, wout, werr) = (l.wasm.0, &l.wasm.1, &l.wasm.2);
        let equal = rc == wc && rout == wout && rerr == werr;

        match (equal, l.allow.as_ref()) {
            (true, None) => passed += 1,
            (true, Some(r)) => stale.push(format!("{name}: @xt-allow now MATCHES (was: {r}) — remove the directive")),
            (false, Some(r)) => allowed.push(format!("{name}: {r}")),
            (false, None) => failed.push(format!(
                "{name}: cross-target divergence\n  native: exit={rc} stdout={rout:?} stderr={rerr:?}\n  wasm:   exit={wc} stdout={wout:?} stderr={werr:?}")),
        }
    }

    eprintln!(
        "\nwasm_cross_target_spec (gate): {passed} equal, {} tracked-divergence(s), {} stale-allow(s), {} unexpected",
        allowed.len(), stale.len(), failed.len()
    );
    for a in &allowed { eprintln!("  ~ tracked: {a}"); }

    let mut problems = failed;
    problems.extend(stale);
    if !problems.is_empty() {
        panic!("\n{} cross-target gate problem(s):\n\n{}", problems.len(), problems.join("\n\n"));
    }
}
