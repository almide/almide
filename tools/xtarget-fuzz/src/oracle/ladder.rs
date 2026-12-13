use std::path::Path;

use almide::fmt::format_program;

use super::runner::{ProcResult, Toolchain};
use super::ReferenceOracle;
use crate::findings::{quoted_excerpt, SUMMARY_SIDE_CAP};

/// Which rung a program reached / failed at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rung {
    Check,
    FmtRoundTrip,
    NativeBuild,
    WasmBuild,
    Run,
    /// The by-construction oracle (#1332): the program's own source
    /// declares the stdout it must produce, so a leg is judged ALONE.
    SelfCheck,
}

/// The classified result of running the full ladder on one program.
#[derive(Debug, Clone)]
pub enum Outcome {
    /// Passed every rung; native and WASM agreed byte-for-byte. Carries
    /// the native evidence so post-rungs (the metamorphic gate) can
    /// compare variant behavior without re-running the original.
    Clean { native: RunEvidence },

    /// `almide check` rejected the program. This is a *generator* bug
    /// (we promised well-typed-by-construction), not a compiler finding.
    /// The driver buckets these separately and they gate generator
    /// quality. `diagnostics` is the check stderr.
    GeneratorReject { diagnostics: String },

    /// A genuine compiler/runtime finding worth a repro.
    Finding(Finding),

    /// The v1 wasm renderer declined the program with an HONEST wall
    /// (#782: a wall is a clean error, never a silent fallback). This is
    /// SUBSET-COVERAGE debt, not a divergence bug: the program has no wasm
    /// leg to compare. Counted separately (the wall rate is its own
    /// metric); `reason` is the wall reason for the burn-down histogram.
    /// Recognized by the `almide::WASM_WALL_MARKER` stderr line — a shared
    /// constant, not a copied string: the first classifier here matched a
    /// diagnostic form (`wall: Unsupported(...)`) that #931's rework then
    /// removed, so every wall was misfiled as a WasmBuildFailure finding
    /// and the nightly went red on subset debt.
    Walled { reason: String },

    /// The program could not be evaluated to a comparison (e.g. wasm
    /// runtime missing) — skipped, not counted against anything.
    Skipped { reason: String },
}

/// A reproducible finding: the rung it surfaced at plus the evidence.
#[derive(Debug, Clone)]
pub struct Finding {
    pub rung: Rung,
    pub kind: FindingKind,
    /// Human-readable summary for the issue/report.
    pub summary: String,
    /// Native side evidence (stdout/stderr/exit), when relevant.
    pub native: Option<RunEvidence>,
    /// WASM side evidence, when relevant.
    pub wasm: Option<RunEvidence>,
}

/// The category of a finding — drives triage and dedup.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FindingKind {
    /// fmt(parse(fmt(parse(src)))) was not stable.
    FmtInstability,
    /// Native build failed (rustc rejected generated Rust, or ICE).
    NativeBuildFailure,
    /// WASM build failed or the module did not validate.
    WasmBuildFailure,
    /// One side outran the budget AND a confirm re-run at
    /// [`SLOW_CONFIRM_FACTOR`]× the budget still did not finish.
    Hang,
    /// One side outran the budget but COMPLETED, byte-identical, within the
    /// [`SLOW_CONFIRM_FACTOR`]× confirm re-run (#1235). Perf-class: the night
    /// verdict routes it to the perf ledger instead of failing on it — the
    /// 0.57.0 release gate classified a 21.7s quadratic-concat run (#1229)
    /// as a Hang, a wrong CLASSIFIER verdict on a right detector.
    Slow,
    /// Native and WASM produced different observable output.
    OutputDivergence,
    /// One side ran, the other failed to run though it built.
    RunFailureDivergence,
    /// A binding-shape rewrite (let⟺var⟺assign) changed acceptance or
    /// observable behavior (#515, completeness §3).
    MetamorphicDivergence,
    /// A leg's observable output did not match the output the program is
    /// KNOWN by construction to produce (#1332). Unlike every other kind
    /// here this needs no second execution to be a verdict, so it fires
    /// even when native and wasm agree — the shared-lowering blind spot
    /// the 2-way vote cannot see.
    SelfCheckFailure,
    /// Both legs agreed and exited 0, but the wasm leg ended with heap
    /// blocks still live: native drops every value, the wasm leg releases
    /// by hand, so a missing release is invisible to output parity (#2932,
    /// #2944). Measured by the embedded host's allocation counters
    /// (`allocs − frees − region_reclaimed`, top-lets released). Its own
    /// nightly class, like Slow: the corpus live-at-exit ledger is the
    /// red gate, the fuzzer finds the programs the corpus does not have.
    LeakAtExit,
}

/// Captured observable behaviour of one execution.
#[derive(Debug, Clone)]
pub struct RunEvidence {
    pub stdout: String,
    pub stderr: String,
    pub exit_code: Option<i32>,
    pub timed_out: bool,
    /// Measured wall clock of this execution — the load-bearing number on
    /// a Slow finding (#1235), informational elsewhere.
    pub duration_secs: f64,
}

impl RunEvidence {
    fn from(p: &super::runner::ProcResult) -> Self {
        RunEvidence {
            stdout: String::from_utf8_lossy(&p.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&p.stderr).into_owned(),
            exit_code: p.exit_code,
            timed_out: p.timed_out,
            duration_secs: p.duration.as_secs_f64(),
        }
    }
}

const SLOW_CONFIRM_FACTOR: u32 = 10;

/// Run the full ladder against a program already written to `file`.
/// `wasm_out` is a scratch path for the WASM build artifact. `reference`
/// is the interpreter oracle (the third judge, which abstains freely).
///
/// `expected` is the BY-CONSTRUCTION oracle (#1332): when the generator
/// knows what the program must print, every leg is judged against it
/// individually. That is the only rung here that can convict two legs at
/// once, so it runs before the differential comparison.
pub fn run_ladder(
    tc: &Toolchain,
    source: &str,
    file: &Path,
    wasm_out: &Path,
    reference: Option<&dyn ReferenceOracle>,
    expected: Option<&str>,
) -> Outcome {
    let tc_confirm = tc.with_timeout(tc.timeout * SLOW_CONFIRM_FACTOR);

    let check = tc.check(file);
    if check.timed_out {
        let check2 = tc_confirm.check(file);
        if !check2.timed_out && !check2.spawn_failed {
            return Outcome::Finding(Finding {
                rung: Rung::Check,
                kind: FindingKind::Slow,
                summary: "almide check outlived the budget but completed at 10x (slow, not hung)"
                    .into(),
                native: Some(RunEvidence::from(&check2)),
                wasm: None,
            });
        }
        return Outcome::Finding(Finding {
            rung: Rung::Check,
            kind: FindingKind::Hang,
            summary: "almide check hung".into(),
            native: None,
            wasm: None,
        });
    }
    if !check.success() {
        return Outcome::GeneratorReject {
            diagnostics: String::from_utf8_lossy(&check.stderr).into_owned(),
        };
    }

    if let Some(finding) = fmt_round_trip(source) {
        return Outcome::Finding(finding);
    }

    let native_bin = wasm_out.with_extension("nativebin");
    let nbuild = tc.build_native(file, &native_bin);
    if nbuild.spawn_failed {
        return Outcome::Skipped {
            reason: format!(
                "could not spawn almide: {}",
                String::from_utf8_lossy(&nbuild.stderr)
            ),
        };
    }
    if nbuild.timed_out {
        return Outcome::Skipped {
            reason: "native BUILD timed out (rustc under load) — no program ran, \
                     so there is no hang or divergence oracle"
                .into(),
        };
    }
    if !nbuild.success() {
        let stderr = String::from_utf8_lossy(&nbuild.stderr);
        if stderr.contains("Compile error")
            || stderr.contains("error[E")
            || stderr.contains("internal compiler error")
            || stderr.contains("[COMPILER BUG]")
            || stderr.contains("panicked at")
        {
            return Outcome::Finding(Finding {
                rung: Rung::NativeBuild,
                kind: FindingKind::NativeBuildFailure,
                summary: "native build failed after check accepted".into(),
                native: Some(RunEvidence::from(&nbuild)),
                wasm: None,
            });
        }
        return Outcome::Skipped {
            reason: format!(
                "native build failed without a compile diagnostic (toolchain \
                 event): {}",
                stderr.lines().last().unwrap_or("")
            ),
        };
    }
    let native = tc.run_native_bin(&native_bin);
    if super::runner::native_hit_memory_cap(&native) {
        return Outcome::Skipped {
            reason: "native run hit the fuzz memory cap (a resource-unbounded program) — \
                     no divergence oracle"
                .into(),
        };
    }
    if native.timed_out {
        let wasm_build = tc.build_wasm(file, wasm_out);
        if wasm_build.success() {
            let wasm_run = tc.run_wasm(wasm_out);
            if native_hang_is_finding(true, wasm_run.timed_out, wasm_run.success()) {
                let native2 = tc_confirm.run_native_bin(&native_bin);
                if super::runner::native_hit_memory_cap(&native2) {
                    return Outcome::Skipped {
                        reason:
                            "native confirm re-run hit the fuzz memory cap — no divergence oracle"
                                .into(),
                    };
                }
                if !native2.timed_out && !native2.spawn_failed {
                    return match compare_runs(source, &native2, &wasm_run, reference, expected) {
                        Outcome::Clean { .. } => Outcome::Finding(Finding {
                            rung: Rung::Run,
                            kind: FindingKind::Slow,
                            summary: "native run outlived the budget but completed at 10x, \
                                      byte-identical to wasm (slow, not hung)"
                                .into(),
                            native: Some(RunEvidence::from(&native2)),
                            wasm: Some(RunEvidence::from(&wasm_run)),
                        }),
                        other => other,
                    };
                }
                return Outcome::Finding(Finding {
                    rung: Rung::Run,
                    kind: FindingKind::Hang,
                    summary: "native run hung while wasm succeeded".into(),
                    native: Some(RunEvidence::from(&native)),
                    wasm: Some(RunEvidence::from(&wasm_run)),
                });
            }
        }
        return Outcome::Skipped {
            reason: "native hung and wasm did not cleanly succeed (a non-terminating or \
                     resource-unbounded program by construction) — no divergence oracle"
                .into(),
        };
    }

    let wasm_build = tc.build_wasm(file, wasm_out);
    if !wasm_build.success() {
        let stderr = String::from_utf8_lossy(&wasm_build.stderr);
        if let Some(line) = stderr
            .lines()
            .map(str::trim)
            .find(|l| l.starts_with(almide::WASM_WALL_MARKER))
        {
            return Outcome::Walled {
                reason: line[almide::WASM_WALL_MARKER.len()..].to_string(),
            };
        }
        return Outcome::Finding(Finding {
            rung: Rung::WasmBuild,
            kind: FindingKind::WasmBuildFailure,
            summary: "wasm build failed".into(),
            native: Some(RunEvidence::from(&native)),
            wasm: Some(RunEvidence::from(&wasm_build)),
        });
    }

    let wasm = tc.run_wasm(wasm_out);
    if let Some(reason) = embedded_wall(wasm_out, &wasm) {
        return Outcome::Walled { reason };
    }
    if wasm.spawn_failed {
        return Outcome::Skipped {
            reason: "could not spawn wasmtime (is it installed?)".into(),
        };
    }
    if wasm.timed_out {
        if !native.success() {
            return Outcome::Skipped {
                reason: "wasm hung while native also failed (a non-terminating or \
                         resource-unbounded program by construction) — no divergence \
                         oracle"
                    .into(),
            };
        }
        if reference.is_some_and(|r| r.exhausts_fuel(source)) {
            return Outcome::Skipped {
                reason: "wasm hung on a program the reference interpreter cannot \
                         terminate either (native completes only because LLVM elides \
                         the loop) — no termination oracle"
                    .into(),
            };
        }
        let wasm2 = tc_confirm.run_wasm(wasm_out);
        if !wasm2.timed_out && !wasm2.spawn_failed {
            return match compare_runs(source, &native, &wasm2, reference, expected) {
                Outcome::Clean { .. } => Outcome::Finding(Finding {
                    rung: Rung::Run,
                    kind: FindingKind::Slow,
                    summary: "wasm run outlived the budget but completed at 10x, \
                              byte-identical to native (slow, not hung)"
                        .into(),
                    native: Some(RunEvidence::from(&native)),
                    wasm: Some(RunEvidence::from(&wasm2)),
                }),
                other => other,
            };
        }
        return Outcome::Finding(Finding {
            rung: Rung::Run,
            kind: FindingKind::Hang,
            summary: "wasm run hung".into(),
            native: Some(RunEvidence::from(&native)),
            wasm: Some(RunEvidence::from(&wasm)),
        });
    }

    match compare_runs(source, &native, &wasm, reference, expected) {
        Outcome::Clean { native }
            if tc.leak_check
                && wasm.exit_code == Some(0)
                && !crate::generator::ends_without_unwinding(source) =>
        {
            match leak_at_exit(tc, file) {
                Some(finding) => Outcome::Finding(finding),
                None => Outcome::Clean { native },
            }
        }
        other => other,
    }
}

fn compare_runs(
    source: &str,
    native: &super::runner::ProcResult,
    wasm: &super::runner::ProcResult,
    reference: Option<&dyn ReferenceOracle>,
    expected: Option<&str>,
) -> Outcome {
    let nat_ev = RunEvidence::from(native);
    let wasm_ev = RunEvidence::from(wasm);

    if let Some(reason) = resource_class(native, wasm) {
        return Outcome::Skipped { reason };
    }
    let killed_silent = |r: &super::runner::ProcResult| {
        r.exit_code.is_none() && !r.timed_out && r.stdout.is_empty()
    };
    if (killed_silent(native) && !wasm.success()) || (killed_silent(wasm) && !native.success()) {
        return Outcome::Skipped {
            reason: "one leg was killed without a code or output while the other \
                     failed — the resource-limit family (C-196/C-197) with the \
                     slower leg cut mid-grind; a kill is not a semantic verdict"
                .into(),
        };
    }
    if let Some(exp) = expected {
        let nat_ok = native.success() && nat_ev.stdout == exp;
        let wasm_ok = wasm.success() && wasm_ev.stdout == exp;
        if !nat_ok || !wasm_ok {
            let which = match (nat_ok, wasm_ok) {
                (false, false) => "both legs",
                (false, true) => "native",
                (true, false) => "wasm",
                (true, true) => unreachable!("guarded by the branch above"),
            };
            let summary = format!(
                "self-check failed on {which}: {}",
                self_check_diff(exp, if nat_ok { &wasm_ev } else { &nat_ev })
            );
            return Outcome::Finding(Finding {
                rung: Rung::SelfCheck,
                kind: FindingKind::SelfCheckFailure,
                summary,
                native: Some(nat_ev),
                wasm: Some(wasm_ev),
            });
        }
    }

    if native.success() != wasm.success() {
        let summary = if native.success() {
            "wasm run failed while native succeeded"
        } else {
            "native run failed while wasm succeeded"
        };
        return Outcome::Finding(Finding {
            rung: Rung::Run,
            kind: FindingKind::RunFailureDivergence,
            summary: summary.into(),
            native: Some(nat_ev),
            wasm: Some(wasm_ev),
        });
    }

    if nat_ev.stdout != wasm_ev.stdout || nat_ev.exit_code != wasm_ev.exit_code {
        return Outcome::Finding(Finding {
            rung: Rung::Run,
            kind: FindingKind::OutputDivergence,
            summary: divergence_summary(&nat_ev, &wasm_ev),
            native: Some(nat_ev),
            wasm: Some(wasm_ev),
        });
    }

    if let (Some(nt), Some(wt)) = (&native.tree, &wasm.tree) {
        if nt != wt {
            return Outcome::Finding(Finding {
                rung: Rung::Run,
                kind: FindingKind::OutputDivergence,
                summary: format!(
                    "the files left in the sandbox differ ({})",
                    first_line_diff(nt, wt)
                ),
                native: Some(nat_ev),
                wasm: Some(wasm_ev),
            });
        }
    }

    if let Some(reference) = reference {
        if let Some(expected) = reference.evaluate(source) {
            if expected != nat_ev.stdout {
                return Outcome::Finding(Finding {
                    rung: Rung::Run,
                    kind: FindingKind::OutputDivergence,
                    summary: format!(
                        "both targets disagree with reference interpreter ({})",
                        first_line_diff(&expected, &nat_ev.stdout)
                    ),
                    native: Some(nat_ev),
                    wasm: Some(wasm_ev),
                });
            }
        }
    }

    Outcome::Clean { native: nat_ev }
}

/// The live-heap rung: re-run on the embedded host with the allocation
/// counters armed. A run that does not reproduce the clean exit, or whose
/// report line is missing, is not judged (the rung only convicts on a
/// measured `live=N > 0`).
pub fn leak_at_exit(tc: &Toolchain, file: &Path) -> Option<Finding> {
    let run = tc.run_wasm_counted(file);
    if run.timed_out || run.spawn_failed || run.exit_code != Some(0) {
        return None;
    }
    let stderr = String::from_utf8_lossy(&run.stderr);
    let live = parse_live(&stderr)?;
    (live > 0).then(|| Finding {
        rung: Rung::Run,
        kind: FindingKind::LeakAtExit,
        summary: "wasm leg exits with heap blocks still live (native drops them)".into(),
        native: None,
        wasm: Some(RunEvidence::from(&run)),
    })
}

fn parse_live(stderr: &str) -> Option<i64> {
    stderr
        .lines()
        .find(|l| l.starts_with("__ALMD_WASM_ALLOC "))?
        .split_whitespace()
        .find_map(|w| w.strip_prefix("live="))?
        .parse()
        .ok()
}

fn fmt_round_trip(source: &str) -> Option<Finding> {
    let first = parse_then_format(source)?;
    let second = parse_then_format(&first)?;
    if first != second {
        return Some(Finding {
            rung: Rung::FmtRoundTrip,
            kind: FindingKind::FmtInstability,
            summary: "fmt is not idempotent (parse∘fmt∘parse∘fmt diverged)".into(),
            native: None,
            wasm: None,
        });
    }
    None
}

fn parse_then_format(src: &str) -> Option<String> {
    let tokens = almide::lexer::Lexer::tokenize(src);
    let mut parser = almide::parser::Parser::new(tokens);
    let program = parser.parse().ok()?;
    Some(format_program(&program))
}

fn divergence_summary(native: &RunEvidence, wasm: &RunEvidence) -> String {
    if native.exit_code != wasm.exit_code {
        return format!(
            "exit code differs: native={:?} wasm={:?}",
            native.exit_code, wasm.exit_code
        );
    }
    for (n, w) in native.stdout.lines().zip(wasm.stdout.lines()) {
        if n != w {
            return format!(
                "stdout differs: native={} wasm={}",
                quoted_excerpt(n, SUMMARY_SIDE_CAP),
                quoted_excerpt(w, SUMMARY_SIDE_CAP)
            );
        }
    }
    format!(
        "stdout length differs: native={}B wasm={}B",
        native.stdout.len(),
        wasm.stdout.len()
    )
}

fn native_hang_is_finding(wasm_built: bool, wasm_timed_out: bool, wasm_succeeded: bool) -> bool {
    wasm_built && !wasm_timed_out && wasm_succeeded
}

fn self_check_diff(expected: &str, actual: &RunEvidence) -> String {
    if actual.timed_out {
        return "the leg outran the budget without producing its known output".to_string();
    }
    if actual.exit_code != Some(0) {
        let last = actual.stderr.lines().last().unwrap_or("").trim();
        return format!(
            "the leg exited {:?} (expected a clean run): {}",
            actual.exit_code,
            quoted_excerpt(last, SUMMARY_SIDE_CAP)
        );
    }
    for (i, (e, a)) in expected.lines().zip(actual.stdout.lines()).enumerate() {
        if e != a {
            return format!(
                "line {}: expected {} got {}",
                i + 1,
                quoted_excerpt(e, SUMMARY_SIDE_CAP),
                quoted_excerpt(a, SUMMARY_SIDE_CAP)
            );
        }
    }
    format!(
        "line counts differ: expected {} got {}",
        expected.lines().count(),
        actual.stdout.lines().count()
    )
}

fn first_line_diff(expected: &str, actual: &str) -> String {
    for (i, (e, a)) in expected.lines().zip(actual.lines()).enumerate() {
        if e != a {
            return format!("line {}: interp={e:?} vs targets={a:?}", i + 1);
        }
    }
    format!(
        "line counts differ: interp={} vs targets={}",
        expected.lines().count(),
        actual.lines().count()
    )
}

fn embedded_wall(art: &Path, run: &ProcResult) -> Option<String> {
    if run.success() || !super::runner::is_embedded_artifact(art) {
        return None;
    }
    let stderr = String::from_utf8_lossy(&run.stderr);
    let line = stderr
        .lines()
        .map(str::trim)
        .find(|l| l.starts_with(almide::WASM_WALL_MARKER))?;
    Some(line[almide::WASM_WALL_MARKER.len()..].to_string())
}

#[cfg(test)]
mod first_line_diff_tests {
    use super::first_line_diff;

    #[test]
    fn names_the_first_differing_line() {
        assert_eq!(
            first_line_diff("a\nb\nc\n", "a\nX\nc\n"),
            "line 2: interp=\"b\" vs targets=\"X\""
        );
    }

    #[test]
    fn prefix_case_reports_line_counts() {
        assert_eq!(
            first_line_diff("a\n", "a\nb\n"),
            "line counts differ: interp=1 vs targets=2"
        );
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Leg {
    Native,
    Wasm,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ResourceLimit {
    Stack,
    Memory,
    HostOom,
}

impl ResourceLimit {
    fn describe(self, leg: Leg) -> &'static str {
        match (leg, self) {
            (Leg::Native, ResourceLimit::Stack) => "native overflowed its stack (guard page)",
            (Leg::Wasm, ResourceLimit::Stack) => "wasm exhausted its call stack (wasmtime trap)",
            (Leg::Native, ResourceLimit::Memory) => {
                "native failed a memory allocation (the C-197 out-of-memory abort or std's alloc-error abort)"
            }
            (Leg::Wasm, ResourceLimit::Memory) => {
                "wasm32 exhausted its linear memory (the defined out-of-memory abort)"
            }
            (Leg::Native, ResourceLimit::HostOom) => {
                "native was SIGKILLed by the host's out-of-memory killer (oom_kill advanced)"
            }
            (Leg::Wasm, ResourceLimit::HostOom) => {
                "the wasm runtime was SIGKILLed by the host's out-of-memory killer (oom_kill advanced)"
            }
        }
    }
}

fn resource_limit(leg: Leg, r: &super::runner::ProcResult) -> Option<ResourceLimit> {
    if r.success() || r.timed_out || r.spawn_failed {
        return None;
    }
    if super::runner::killed_by_host_oom(r) {
        return Some(ResourceLimit::HostOom);
    }
    let stderr = String::from_utf8_lossy(&r.stderr);
    match leg {
        Leg::Native => {
            if stderr.contains("stack overflow") {
                Some(ResourceLimit::Stack)
            } else if (stderr.contains("memory allocation of") && stderr.contains("bytes failed"))
                || stderr.contains("Error: out of memory")
            {
                Some(ResourceLimit::Memory)
            } else {
                None
            }
        }
        Leg::Wasm => {
            if stderr.contains("call stack exhausted") {
                Some(ResourceLimit::Stack)
            } else if stderr.contains("Error: out of memory") {
                Some(ResourceLimit::Memory)
            } else {
                None
            }
        }
    }
}

fn outputs_agree_up_to_abort(aborted: &[u8], sibling: &[u8]) -> bool {
    sibling.starts_with(aborted)
}

fn resource_class(
    native: &super::runner::ProcResult,
    wasm: &super::runner::ProcResult,
) -> Option<String> {
    let nat = resource_limit(Leg::Native, native);
    let was = resource_limit(Leg::Wasm, wasm);
    match (nat, was) {
        (None, None) => None,
        (Some(limit), None) => outputs_agree_up_to_abort(&native.stdout, &wasm.stdout).then(|| {
            format!(
                "{} while wasm {} — the {} resource-limit divergence, not a semantic oracle",
                limit.describe(Leg::Native),
                sibling_fate(wasm),
                contract_of(limit),
            )
        }),
        (None, Some(limit)) => outputs_agree_up_to_abort(&wasm.stdout, &native.stdout).then(|| {
            format!(
                "{} while native {} — the {} resource-limit divergence, not a semantic oracle",
                limit.describe(Leg::Wasm),
                sibling_fate(native),
                contract_of(limit),
            )
        }),
        (Some(nl), Some(wl)) => {
            let (short, long) = if native.stdout.len() <= wasm.stdout.len() {
                (&native.stdout, &wasm.stdout)
            } else {
                (&wasm.stdout, &native.stdout)
            };
            outputs_agree_up_to_abort(short, long).then(|| {
                let same = if nl == wl { "the same" } else { "a different" };
                format!(
                    "both legs died at a resource limit ({}; {}) — {} limit on each side, \
                     resource-bound by construction, no semantic oracle",
                    nl.describe(Leg::Native),
                    wl.describe(Leg::Wasm),
                    same,
                )
            })
        }
    }
}

fn contract_of(limit: ResourceLimit) -> &'static str {
    match limit {
        ResourceLimit::Stack => "C-196",
        ResourceLimit::Memory | ResourceLimit::HostOom => "C-197",
    }
}

fn sibling_fate(r: &super::runner::ProcResult) -> String {
    if r.success() {
        "completed".into()
    } else {
        format!(
            "aborted for a non-resource reason (exit {:?}, {}B of stdout)",
            r.exit_code,
            r.stdout.len()
        )
    }
}

#[cfg(test)]
mod resource_class_tests {
    use super::super::runner::ProcResult;
    use super::{resource_class, resource_limit, Leg, ResourceLimit};

    fn leg(stdout: &str, stderr: &str, exit: Option<i32>) -> ProcResult {
        ProcResult {
            stdout: stdout.as_bytes().to_vec(),
            stderr: stderr.as_bytes().to_vec(),
            exit_code: exit,
            timed_out: false,
            spawn_failed: false,
            duration: std::time::Duration::from_millis(5),
            tree: None,
            signal: None,
            host_oom_kills: None,
        }
    }

    const WASM_OOM: &str = "Error: out of memory\n";
    const WASM_STACK: &str =
        "Error: failed to run main module\n\nCaused by:\n    0: wasm trap: call stack exhausted\n";
    const NATIVE_STACK: &str =
        "\nthread 'main' has overflowed its stack\nfatal runtime error: stack overflow\n";
    const NATIVE_OOM: &str = "memory allocation of 2147483647 bytes failed\n";
    const NATIVE_CLAMP: &str =
        "thread 'main' panicked at src/main.rs:9:5:\nclamp requires min <= max\n";

    #[test]
    fn signals_are_per_leg_and_exact() {
        assert_eq!(
            resource_limit(Leg::Wasm, &leg("", WASM_OOM, Some(1))),
            Some(ResourceLimit::Memory)
        );
        assert_eq!(
            resource_limit(Leg::Wasm, &leg("", WASM_STACK, Some(134))),
            Some(ResourceLimit::Stack)
        );
        assert_eq!(
            resource_limit(Leg::Native, &leg("", NATIVE_STACK, None)),
            Some(ResourceLimit::Stack)
        );
        assert_eq!(
            resource_limit(Leg::Native, &leg("", NATIVE_OOM, None)),
            Some(ResourceLimit::Memory)
        );
        assert_eq!(
            resource_limit(Leg::Native, &leg("", NATIVE_CLAMP, Some(1))),
            None
        );
        assert_eq!(
            resource_limit(
                Leg::Wasm,
                &leg("", "Error: clamp requires min <= max\n", Some(1))
            ),
            None
        );
        assert_eq!(
            resource_limit(
                Leg::Native,
                &leg("", "thread 'main' panicked: capacity overflow\n", Some(101))
            ),
            None
        );
    }

    #[test]
    fn a_marker_on_a_successful_leg_is_not_an_abort() {
        assert_eq!(
            resource_limit(Leg::Wasm, &leg("Error: out of memory\n", WASM_OOM, Some(0))),
            None
        );
        assert_eq!(
            resource_limit(Leg::Native, &leg("", NATIVE_STACK, Some(0))),
            None
        );
    }

    #[test]
    fn the_wasm_marker_does_not_classify_native_and_vice_versa() {
        assert_eq!(
            resource_limit(Leg::Native, &leg("", WASM_OOM, Some(1))),
            Some(ResourceLimit::Memory)
        );
        assert_eq!(
            resource_limit(Leg::Native, &leg("", "Error: index out of bounds\n", Some(1))),
            None
        );
        assert!(resource_class(
            &leg("", "Error: index out of bounds\n", Some(1)),
            &leg("a\n", "", Some(0))
        )
        .is_none());
        assert!(resource_class(&leg("", WASM_OOM, Some(1)), &leg("a\n", "", Some(0))).is_some());
        assert_eq!(
            resource_limit(Leg::Native, &leg("", WASM_STACK, Some(134))),
            None
        );
        assert_eq!(
            resource_limit(Leg::Wasm, &leg("", NATIVE_STACK, None)),
            None
        );
        assert_eq!(resource_limit(Leg::Wasm, &leg("", NATIVE_OOM, None)), None);
    }

    #[test]
    fn both_answer_equal_is_not_this_rule() {
        assert!(resource_class(&leg("a\n", "", Some(0)), &leg("a\n", "", Some(0))).is_none());
    }

    #[test]
    fn both_answer_different_is_not_this_rule() {
        assert!(resource_class(&leg("a\n", "", Some(0)), &leg("b\n", "", Some(0))).is_none());
    }

    #[test]
    fn one_aborts_without_a_signature_is_not_this_rule() {
        assert!(resource_class(
            &leg("a\n", "", Some(0)),
            &leg("", "Error: index out of bounds\n", Some(1))
        )
        .is_none());
        assert!(
            resource_class(&leg("", NATIVE_CLAMP, Some(1)), &leg("a\n", "", Some(0))).is_none()
        );
    }

    #[test]
    fn one_aborts_at_a_limit_before_printing_is_a_skip() {
        let r = resource_class(&leg("a\n", "", Some(0)), &leg("", WASM_OOM, Some(1)));
        assert!(r.as_deref().is_some_and(|s| s.contains("C-197")), "{r:?}");
        assert!(
            resource_class(&leg("a\n", "", Some(0)), &leg("", WASM_STACK, Some(134))).is_some()
        );
        assert!(resource_class(&leg("", NATIVE_STACK, None), &leg("a\n", "", Some(0))).is_some());
        assert!(resource_class(&leg("", NATIVE_OOM, None), &leg("a\n", "", Some(0))).is_some());
    }

    fn host_oom_killed(stdout: &str, signal: i32, oom: Option<u64>) -> ProcResult {
        let mut r = leg(stdout, "", None);
        r.signal = Some(signal);
        r.host_oom_kills = oom;
        r
    }

    #[test]
    fn the_native_c197_abort_beside_a_completed_wasm_is_a_skip() {
        let r = resource_class(&leg("", WASM_OOM, Some(1)), &leg("268435456\n", "", Some(0)));
        assert!(r.as_deref().is_some_and(|s| s.contains("C-197")), "{r:?}");
        assert!(resource_class(&leg("X\n", WASM_OOM, Some(1)), &leg("a\n", "", Some(0))).is_none());
    }

    #[test]
    fn a_host_oom_kill_beside_a_completed_sibling_is_a_skip() {
        let r = resource_class(&host_oom_killed("", 9, Some(1)), &leg("ok\n", "", Some(0)));
        assert!(
            r.as_deref()
                .is_some_and(|s| s.contains("C-197") && s.contains("out-of-memory killer")),
            "{r:?}"
        );
        assert!(resource_class(
            &host_oom_killed("a\n", 9, Some(3)),
            &leg("a\nb\n", "", Some(0))
        )
        .is_some());
    }

    #[test]
    fn a_kill_without_oom_evidence_or_a_crash_stays_a_finding() {
        let done = leg("a\n", "", Some(0));
        assert!(resource_class(&host_oom_killed("", 9, Some(0)), &done).is_none());
        assert!(resource_class(&host_oom_killed("", 9, None), &done).is_none());
        assert!(resource_class(&host_oom_killed("", libc::SIGSEGV, Some(1)), &done).is_none());
        assert!(resource_class(&host_oom_killed("X\n", 9, Some(1)), &done).is_none());
    }

    #[test]
    fn one_aborts_at_a_limit_after_agreeing_output_is_a_skip() {
        assert!(resource_class(
            &leg("a\nb\nc\n", "", Some(0)),
            &leg("a\nb\n", WASM_OOM, Some(1))
        )
        .is_some());
    }

    #[test]
    fn one_aborts_at_a_limit_after_diverging_output_is_a_finding() {
        assert!(resource_class(
            &leg("a\nb\n", "", Some(0)),
            &leg("a\nX\n", WASM_OOM, Some(1))
        )
        .is_none());
        assert!(
            resource_class(&leg("a\n", "", Some(0)), &leg("a\nb\n", WASM_OOM, Some(1))).is_none()
        );
        assert!(
            resource_class(&leg("a\n", "", Some(0)), &leg("z\n", WASM_STACK, Some(134))).is_none()
        );
        assert!(
            resource_class(&leg("z\n", NATIVE_STACK, None), &leg("a\n", "", Some(0))).is_none()
        );
    }

    #[test]
    fn the_2382_reproducer_is_a_skip() {
        let native_stdout = "x".repeat(91);
        let r = resource_class(
            &leg(&native_stdout, NATIVE_CLAMP, Some(1)),
            &leg("", WASM_OOM, Some(1)),
        );
        assert!(
            r.as_deref()
                .is_some_and(|s| s.contains("C-197") && s.contains("non-resource")),
            "{r:?}"
        );
    }

    #[test]
    fn a_non_resource_abort_on_the_sibling_does_not_rescue_a_diverged_leg() {
        assert!(resource_class(
            &leg("a\n", NATIVE_CLAMP, Some(1)),
            &leg("b\n", WASM_OOM, Some(1))
        )
        .is_none());
    }

    #[test]
    fn both_abort_same_non_resource_reason_is_not_this_rule() {
        assert!(resource_class(
            &leg("a\n", NATIVE_CLAMP, Some(1)),
            &leg("a\n", "Error: clamp requires min <= max\n", Some(1))
        )
        .is_none());
    }

    #[test]
    fn both_abort_at_the_same_limit_is_a_skip() {
        let r = resource_class(
            &leg("", NATIVE_STACK, None),
            &leg("", WASM_STACK, Some(134)),
        );
        assert!(
            r.as_deref().is_some_and(|s| s.contains("the same limit")),
            "{r:?}"
        );
        let r = resource_class(&leg("", NATIVE_OOM, None), &leg("", WASM_OOM, Some(1)));
        assert!(
            r.as_deref().is_some_and(|s| s.contains("the same limit")),
            "{r:?}"
        );
    }

    #[test]
    fn both_abort_at_different_limits_is_a_skip() {
        let r = resource_class(&leg("", NATIVE_STACK, None), &leg("", WASM_OOM, Some(1)));
        assert!(
            r.as_deref()
                .is_some_and(|s| s.contains("a different limit")),
            "{r:?}"
        );
        assert!(resource_class(
            &leg("a\nb\n", NATIVE_STACK, None),
            &leg("a\n", WASM_OOM, Some(1))
        )
        .is_some());
        assert!(resource_class(
            &leg("a\n", NATIVE_OOM, None),
            &leg("a\nb\n", WASM_STACK, Some(134))
        )
        .is_some());
    }

    #[test]
    fn both_abort_at_limits_after_diverging_output_is_a_finding() {
        assert!(resource_class(
            &leg("a\n", NATIVE_STACK, None),
            &leg("b\n", WASM_OOM, Some(1))
        )
        .is_none());
    }
}

#[cfg(test)]
mod compare_runs_tests {
    use super::super::runner::ProcResult;
    use super::{compare_runs, FindingKind, Outcome};

    fn run(stdout: &str, stderr: &str, exit: i32) -> ProcResult {
        ProcResult {
            stdout: stdout.as_bytes().to_vec(),
            stderr: stderr.as_bytes().to_vec(),
            exit_code: Some(exit),
            timed_out: false,
            spawn_failed: false,
            duration: std::time::Duration::from_millis(5),
            tree: None,
            signal: None,
            host_oom_kills: None,
        }
    }

    #[test]
    fn the_same_stdout_with_different_files_left_behind_is_a_divergence() {
        let mut nat = run("ok\n", "", 0);
        let mut was = run("ok\n", "", 0);
        nat.tree = Some("f data.txt 27 aa\nf out.txt 1 bb\n".into());
        was.tree = Some("f data.txt 27 aa\n".into());
        match compare_runs("fn main() -> Unit = ()", &nat, &was, None, None) {
            Outcome::Finding(f) => {
                assert!(matches!(f.kind, FindingKind::OutputDivergence));
                assert!(f.summary.contains("sandbox"), "{}", f.summary);
            }
            _ => panic!("a different tree must be a finding"),
        }
        was.tree = nat.tree.clone();
        assert!(matches!(
            compare_runs("fn main() -> Unit = ()", &nat, &was, None, None),
            Outcome::Clean { .. }
        ));
    }

    #[test]
    fn identical_completed_runs_are_clean() {
        let out = compare_runs("", &run("a\n", "", 0), &run("a\n", "", 0), None, None);
        assert!(matches!(out, Outcome::Clean { .. }));
    }

    #[test]
    fn differing_stdout_is_an_output_divergence() {
        let out = compare_runs("", &run("a\n", "", 0), &run("b\n", "", 0), None, None);
        let Outcome::Finding(f) = out else {
            panic!("expected a finding")
        };
        assert_eq!(f.kind, FindingKind::OutputDivergence);
    }

    #[test]
    fn wasm_oom_skip_survives_the_extraction() {
        let out = compare_runs(
            "",
            &run("a\n", "", 0),
            &run("", "Error: out of memory", 134),
            None,
            None,
        );
        assert!(matches!(out, Outcome::Skipped { .. }));
    }

    #[test]
    fn agreeing_legs_that_are_both_wrong_are_convicted() {
        let both = run("a0=99\n", "", 0);
        assert!(matches!(
            compare_runs("", &both, &both, None, None),
            Outcome::Clean { .. }
        ));
        let out = compare_runs("", &both, &both, None, Some("a0=41\n"));
        let Outcome::Finding(f) = out else {
            panic!("expected a finding")
        };
        assert_eq!(f.kind, FindingKind::SelfCheckFailure);
        assert!(f.summary.contains("both legs"), "summary: {}", f.summary);
        assert!(f.summary.contains("a0=41"), "summary: {}", f.summary);
    }

    #[test]
    fn one_sided_self_check_names_the_leg() {
        let out = compare_runs(
            "",
            &run("a0=41\n", "", 0),
            &run("a0=42\n", "", 0),
            None,
            Some("a0=41\n"),
        );
        let Outcome::Finding(f) = out else {
            panic!("expected a finding")
        };
        assert_eq!(f.kind, FindingKind::SelfCheckFailure);
        assert!(f.summary.contains("wasm"), "summary: {}", f.summary);
    }

    #[test]
    fn legs_matching_the_oracle_stay_clean() {
        let ok = run("a0=41\n", "", 0);
        assert!(matches!(
            compare_runs("", &ok, &ok, None, Some("a0=41\n")),
            Outcome::Clean { .. }
        ));
    }

    #[test]
    fn resource_skips_still_precede_the_oracle() {
        let out = compare_runs(
            "",
            &run("a0=41\n", "", 0),
            &run("", "Error: out of memory", 134),
            None,
            Some("a0=41\n"),
        );
        assert!(matches!(out, Outcome::Skipped { .. }));
    }

    #[test]
    fn wasm_oom_while_native_aborts_elsewhere_is_a_skip() {
        let out = compare_runs(
            "",
            &run(&"x".repeat(91), "clamp requires min <= max", 1),
            &run("", "Error: out of memory", 1),
            None,
            None,
        );
        assert!(matches!(out, Outcome::Skipped { .. }), "{out:?}");
    }

    #[test]
    fn wasm_that_diverged_before_the_oom_is_still_an_output_divergence() {
        let out = compare_runs(
            "",
            &run("a\nb\n", "", 0),
            &run("a\nX\n", "Error: out of memory", 1),
            None,
            None,
        );
        assert!(
            matches!(out, Outcome::Finding(ref f) if f.kind == FindingKind::RunFailureDivergence),
            "{out:?}"
        );
        let out = compare_runs(
            "",
            &run("a\nb\n", "clamp requires min <= max", 1),
            &run("a\nX\n", "Error: out of memory", 1),
            None,
            None,
        );
        assert!(
            matches!(out, Outcome::Finding(ref f) if f.kind == FindingKind::OutputDivergence),
            "{out:?}"
        );
    }

    #[test]
    fn one_leg_answering_while_the_other_aborts_without_a_signature_is_a_finding() {
        let out = compare_runs(
            "",
            &run("a\n", "", 0),
            &run("", "Error: index out of bounds", 1),
            None,
            None,
        );
        assert!(
            matches!(out, Outcome::Finding(ref f) if f.kind == FindingKind::RunFailureDivergence),
            "{out:?}"
        );
    }

    #[test]
    fn both_aborting_the_same_way_is_clean() {
        let out = compare_runs(
            "",
            &run("a\n", "clamp requires min <= max", 1),
            &run("a\n", "Error: clamp requires min <= max", 1),
            None,
            None,
        );
        assert!(matches!(out, Outcome::Clean { .. }), "{out:?}");
    }

    #[test]
    fn both_aborting_at_different_limits_is_a_skip() {
        let out = compare_runs(
            "",
            &run("", "fatal runtime error: stack overflow", 134),
            &run("", "Error: out of memory", 1),
            None,
            None,
        );
        assert!(matches!(out, Outcome::Skipped { .. }), "{out:?}");
    }
}

#[cfg(test)]
mod self_check_diff_tests {
    use super::{self_check_diff, RunEvidence};

    fn ev(stdout: &str, stderr: &str, exit: i32) -> RunEvidence {
        RunEvidence {
            stdout: stdout.into(),
            stderr: stderr.into(),
            exit_code: Some(exit),
            timed_out: false,
            duration_secs: 0.01,
        }
    }

    #[test]
    fn names_the_first_wrong_line() {
        assert_eq!(
            self_check_diff("a0=41\na1=-7\n", &ev("a0=41\na1=13\n", "", 0)),
            "line 2: expected \"a1=-7\" got \"a1=13\""
        );
    }

    #[test]
    fn a_nonzero_exit_is_reported_as_such() {
        let s = self_check_diff("a0=41\n", &ev("", "Error: division by zero", 1));
        assert!(s.contains("exited Some(1)"), "{s}");
        assert!(s.contains("division by zero"), "{s}");
    }

    #[test]
    fn a_truncated_run_reports_line_counts() {
        assert_eq!(
            self_check_diff("a0=41\na1=-7\n", &ev("a0=41\n", "", 0)),
            "line counts differ: expected 2 got 1"
        );
    }
}

#[cfg(test)]
mod hang_classification_tests {
    use super::native_hang_is_finding;

    #[test]
    fn wasm_clean_success_is_a_finding() {
        assert!(native_hang_is_finding(true, false, true));
    }

    #[test]
    fn wasm_hang_is_a_skip() {
        assert!(!native_hang_is_finding(true, true, false));
    }

    #[test]
    fn wasm_failure_exit_is_a_skip() {
        assert!(!native_hang_is_finding(true, false, false));
    }

    #[test]
    fn wasm_build_failure_is_a_skip() {
        assert!(!native_hang_is_finding(false, false, false));
    }
}

#[cfg(test)]
mod leak_rung_tests {
    use super::parse_live;

    #[test]
    fn the_live_count_is_read_from_the_report_line() {
        let err = "some warning\n__ALMD_WASM_ALLOC allocs=12 reused=3 bytes=96 frees=9 reclaimed=1 live=2 heap_end=4096\n";
        assert_eq!(parse_live(err), Some(2));
    }

    #[test]
    fn no_report_line_is_not_a_verdict() {
        assert_eq!(
            parse_live("__ALMD_WASM_ALLOC absent (the module carries no counters)\n"),
            None
        );
        assert_eq!(parse_live(""), None);
    }
}
