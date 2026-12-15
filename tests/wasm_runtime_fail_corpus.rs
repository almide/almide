//! (`// @expect-fail:`), and break the SAME way on both — the section comment

#![allow(dead_code)]

include!("wasm_runtime_test_parts/common.rs");

//   // @expect-fail: <substring of stderr>
//   // @xf-allow: <reason + tracking ref>

#[test]
fn wasm_fail_corpus() {
    let bin = almide_bin();
    if Command::new(&bin).arg("--version").output().is_err() {
        return;
    }
    if Command::new("wasmtime").arg("--version").output().is_err() {
        return;
    }
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("spec/wasm_fail");
    if !dir.exists() {
        return;
    }
    let mut entries: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.path().extension().map(|x| x == "almd").unwrap_or(false))
        .collect();
    entries.sort_by_key(|e| e.path());
    assert!(
        !entries.is_empty(),
        "spec/wasm_fail exists but holds no fixtures — an empty failure corpus \
         is the 9.8% problem this gate was built to end (#1411)"
    );

    let mut passed = 0;
    let mut allowed: Vec<String> = Vec::new();
    let mut stale: Vec<String> = Vec::new();
    let mut failed: Vec<String> = Vec::new();

    for e in entries {
        let path = e.path();
        let name = path.file_stem().unwrap().to_string_lossy().to_string();
        let source = std::fs::read_to_string(&path).unwrap();

        let Some(expect) = source
            .lines()
            .find_map(|l| l.trim().strip_prefix("// @expect-fail:").map(|r| r.trim().to_string()))
        else {
            failed.push(format!(
                "{name}: missing `// @expect-fail:` header — a wasm_fail fixture must \
                 declare the failure it exists to demonstrate"
            ));
            continue;
        };
        let allow = source
            .lines()
            .find_map(|l| l.trim().strip_prefix("// @xf-allow:").map(|r| r.trim().to_string()));

        let (nc, nout, nerr) = run_native_capture(&source);
        let wasm = match std::panic::catch_unwind(|| run_wasm_capture(&source)) {
            Ok(Some(w)) => w,
            Ok(None) => {
                failed.push(format!("{name}: wasmtime could not be spawned mid-run"));
                continue;
            }
            Err(_) => {
                failed.push(format!("{name}: WASM build/run panicked"));
                continue;
            }
        };
        let (wc, wout, werr) = (wasm.0, &wasm.1, &wasm.2);

        let native_fails_right = nc != 0 && nerr.contains(&expect);
        if !native_fails_right {
            failed.push(format!(
                "{name}: the native leg did not fail as declared\n  \
                 expected: nonzero exit, stderr containing {expect:?}\n  \
                 got: exit={nc} stdout={nout:?} stderr={nerr:?}"
            ));
            continue;
        }

        let legs_equal = nc == wc && nout == *wout && nerr == *werr;
        match (legs_equal, allow.as_ref()) {
            (true, None) => passed += 1,
            (true, Some(r)) => stale.push(format!(
                "{name}: @xf-allow now MATCHES (was: {r}) — remove the directive"
            )),
            (false, Some(r)) => allowed.push(format!("{name}: {r}")),
            (false, None) => failed.push(format!(
                "{name}: the two legs break DIFFERENTLY\n  \
                 native: exit={nc} stdout={nout:?} stderr={nerr:?}\n  \
                 wasm:   exit={wc} stdout={wout:?} stderr={werr:?}"
            )),
        }
    }

    eprintln!(
        "\nwasm_fail_corpus (gate): {passed} fail-identically, {} tracked-divergence(s), {} stale-allow(s), {} problem(s)",
        allowed.len(),
        stale.len(),
        failed.len()
    );
    for a in &allowed {
        eprintln!("  ~ tracked: {a}");
    }

    let mut problems = failed;
    problems.extend(stale);
    if !problems.is_empty() {
        panic!(
            "\n{} wasm_fail gate problem(s):\n\n{}",
            problems.len(),
            problems.join("\n\n")
        );
    }
}
