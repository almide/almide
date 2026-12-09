//! Every `// wasm:skip` in `spec/` must name a PLATFORM reason, not a gap.
//!
//! `almide test` runs each spec file on the wasm leg and falls back to the
//! native leg for anything wasm can't pass. A fallback is fine when wasm
//! genuinely cannot express the test — a TCP listener, a process spawn, a
//! `@extern` binding, a caught panic — and is debt when the v1 lowering subset
//! merely doesn't cover the shape yet.
//!
//! The count was 30 when #813 was filed and most were debt; it is now 9 and all
//! of them are platform-genuine. This ledger keeps it that way: a new skip must
//! declare which category it falls under, so subset debt cannot be parked here
//! as a comment and forgotten.
//!
//! Adding a genuinely native-only test: put its file in [`GENUINE_SKIPS`] with
//! the category. Adding one because the wasm leg walls: don't — fix the wall,
//! or the ledger will fail and say so.
//!
//! This ledger is blind to the OTHER way a file fails to reach the wasm leg,
//! and by construction: a renderer WALL carries no marker, so it appears in no
//! row here. Four such files were running nowhere on wasm with nothing red
//! (#2121). Those are registered in `tests/wasm_test_lane_wall_test.rs`
//! (`TEST_LANE_WALLS`), shrink-only in both directions, and the two registers
//! must stay disjoint — a file is either something wasm cannot do, or subset
//! debt, never both.

use std::path::{Path, PathBuf};

/// Why a spec file cannot run on the wasm leg.
#[derive(Clone, Copy, Debug, PartialEq)]
enum SkipReason {
    /// The API has no wasm implementation and is not expected to: an OS
    /// socket, a process spawn, a `@extern` binding to a native library.
    NativeOnlyApi,
    /// The file asserts a COMPILE error and has no test blocks, so there is
    /// nothing for either leg to run.
    CompileErrorFixture,
}

/// Every file allowed to carry `// wasm:skip`, and why.
const GENUINE_SKIPS: &[(&str, SkipReason)] = &[
    // `@extern` binds a native symbol; there is no wasm equivalent.
    ("spec/integration/extern/extern_test.almd", SkipReason::NativeOnlyApi),
    // (#1106 / C-215 row RETIRED by this PR's errno-carrying read prim: the
    // WASI floor now DOES expose the errno the _if_exists NotFound
    // classification keys on, so this file runs the wasm leg. The ledger only
    // shrinks — and this hand-written skip is exactly what hid #1368, the
    // read-a-directory-as-ok("") miscompile, from the cross-target gate.)
    // (#1110 polarity row RETIRED by ADR-0029: its wrong-polarity probes ride
    // testing.assert_aborts, which runs the closure in a fresh instance — no
    // catch is needed, and the file runs the wasm leg.)
    ("spec/integration/extern_c/extern_c_test.almd", SkipReason::NativeOnlyApi),
    // OS sockets: outside the WASI surface the runtime targets. (The three
    // subprocess files left this list with #2589: the embedded host serves
    // the private almide:process/spawn capability, ADR-0025, and they run
    // the wasm leg.)
    ("spec/stdlib/net_test.almd", SkipReason::NativeOnlyApi),
    // process.current_exe, output_bytes and spawn_detached are declared
    // `@targets(native)` (#5127, #5128, #5129): the wasm leg refuses them
    // at check time (E081).
    ("spec/stdlib/process_native_test.almd", SkipReason::NativeOnlyApi),
    // The status twins run on the embedded lane (#1710 increment 3,
    // spec/embedded_cross pins them) but the TEST harness's wasm lane is
    // the incumbent brick, which has no http capability — retires with
    // the render_wasm switchover (#1584).
    ("spec/stdlib/http_status_test.almd", SkipReason::NativeOnlyApi),
    // #2631: the fixture's server arm is `net` (no wasm host, #1628) and the
    // stock artifact refuses the handle (E081 on the stock-p1 leg). The
    // handle runs on the embedded lane since #2633 — tests/
    // http_call_handle_test.rs covers it on both legs.
    ("spec/stdlib/http_call_test.almd", SkipReason::NativeOnlyApi),
    // Native-only by ruling (stdlib redesign wave 4B) held two rows, and both
    // have left: `uuid_v7_test` with #4307 (the stamp cell is a guest global
    // on wasm) and `process_start_test` with #4308 (the embedded host keeps
    // the child as a host resource). Both files run the wasm leg.
    // `http.serve` binds a TCP listener.
    ("spec/lang/effect_intrinsic_tail_test.almd", SkipReason::NativeOnlyApi),
    // (wasmhost row RETIRED with ADR-0043's wasm leg: the embedded host runs
    // the guest on the engine native runs, so the file runs the wasm leg.)
    // (zlib row RETIRED 2026-09-01: #1700 implemented DEFLATE in Almide —
    // the C-326 decoder promoted to stdlib plus a stored-block encoder —
    // so the file runs the wasm leg for real.)
    // These assert a compile error and carry no test blocks.
    ("spec/integration/modules/vis_mod_error_test.almd", SkipReason::CompileErrorFixture),
    ("spec/integration/modules/vis_local_error_test.almd", SkipReason::CompileErrorFixture),
    ("spec/integration/modules/phantom_dep_error_test.almd", SkipReason::CompileErrorFixture),
    ("spec/integration/modules/deep_phantom_test.almd", SkipReason::CompileErrorFixture),
    // (coverage_assert_throws row RETIRED with the function, ADR-0029: its
    // successor coverage_assert_aborts_test runs the wasm leg.)
    // (fs_streaming_test's C-220 row retired: the streaming family completed —
    // the String/Int/List[String] fold accumulator twins, the for_each_line
    // visitor, and the ADR-0006 fallible carriers — and the declared-Unit
    // can-err Result ABI landed, so the file runs the wasm leg for real. The
    // old "native-only" claim was about fold_lines_chunked's THREADS, which
    // are a wall-clock property, never an observable; the observables cross.)
];

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// Every `.almd` under `dir`, recursively.
fn almd_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            almd_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "almd") {
            out.push(p);
        }
    }
}

/// The spec files that carry a `// wasm:skip` marker, repo-relative.
fn skipped_files() -> Vec<String> {
    let root = repo_root();
    let mut files = Vec::new();
    almd_files(&root.join("spec"), &mut files);
    let mut out: Vec<String> = files
        .iter()
        .filter(|p| {
            std::fs::read_to_string(p)
                .unwrap_or_default()
                .lines()
                .any(|l| l.trim_start().starts_with("// wasm:skip"))
        })
        .map(|p| {
            p.strip_prefix(&root)
                .unwrap_or(p)
                .to_string_lossy()
                .replace('\\', "/")
        })
        .collect();
    out.sort();
    out
}

#[test]
fn every_wasm_skip_is_a_declared_platform_limit() {
    let listed: std::collections::HashSet<&str> =
        GENUINE_SKIPS.iter().map(|(f, _)| *f).collect();
    let undeclared: Vec<String> = skipped_files()
        .into_iter()
        .filter(|f| !listed.contains(f.as_str()))
        .collect();
    assert!(
        undeclared.is_empty(),
        "these files skip the wasm leg without a declared platform reason: {undeclared:?}\n\
         A skip is for something wasm CANNOT do (an OS API, a `@extern` binding, a caught \
         panic, a compile-error fixture). If the wasm leg merely walls the shape, that is \
         subset debt (#812) — fix the wall rather than parking it here."
    );
}

#[test]
fn the_wasm_skip_ledger_has_no_stale_rows() {
    let actual: std::collections::HashSet<String> = skipped_files().into_iter().collect();
    let stale: Vec<&str> = GENUINE_SKIPS
        .iter()
        .map(|(f, _)| *f)
        .filter(|f| !actual.contains(*f))
        .collect();
    assert!(
        stale.is_empty(),
        "the ledger lists files that no longer skip the wasm leg: {stale:?}\n\
         Remove the row — the ledger only shrinks."
    );
}
