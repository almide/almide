/// CLI command implementations.

mod proc_spawn;
mod run;
mod build_dir;
pub(crate) mod build;
mod build_wasm;
mod wasm_compile;
mod wasm_run_cache;
mod bench;
mod compile;
mod emit;
mod check;
mod dialect_stamp;
mod commands;
mod test_wasm;
mod fmt_command;
mod clean;
mod worker_pool;
mod test_scratch;
mod test_native;
mod cache_bound;
pub mod test_report;
mod test_output;
pub mod snapshot;
mod install;
mod selfupdate;
mod verify;
pub mod lsp;
pub mod mcp;
mod mcp_tools;
pub(crate) mod project_scope;
pub mod repl;
mod ide;
mod fix;
pub mod explain;
mod survive;
pub(crate) mod envelope;
mod remove;
mod survive_delta;
mod survive_edit;
mod survive_legs;
mod docs_gen;
mod cargo_build;
mod v1_rustc_build;
mod module_files;
pub(crate) mod rustc_floor;
mod cargo_ice;
mod cargo_toml;
mod crate_inputs;
pub(crate) use crate_inputs::native_rust_text;
mod native_target;
mod native_extern_gate;
pub(crate) mod grant_gate;
mod grant_exact;
pub use grant_exact::cmd_entry_reach;
pub(crate) mod place_gate;
mod place_guard;
pub(crate) use grant_gate::RunKind;
mod grant;
pub use grant::cmd_grant;
mod std_split;
mod js_host;
mod wasm_debug;

// `cargo_build_cdylib`/`cargo_build_generated`/`cargo_build_generated_with_native`/
// `cargo_build_test_with_native` are called from sibling modules (`build.rs`,
// `repl.rs`, `run.rs`) as `super::cargo_build_*` — re-exported here (private,
// visible to `cli`'s descendants) so those call sites don't need to change.
use cargo_build::{cargo_build_cdylib, cargo_build_generated, cargo_build_generated_with_native, cargo_build_test_with_native};

pub use run::{cmd_run, RunArgs};
pub(crate) use run::{phase_lap, PhaseTimer};
pub(crate) use build_dir::private_path;
pub use build::{cmd_build, BuildArgs};
pub use bench::cmd_bench;
pub use compile::cmd_compile;
pub use emit::{cmd_emit, EmitArgs};
pub use check::{cmd_check, cmd_check_package, cmd_check_json, cmd_check_json_package, cmd_check_effects, CheckTarget};
pub use commands::{cmd_init, cmd_test, cmd_test_fast, cmd_test_json, cmd_test_update_snapshots};
pub use test_wasm::cmd_test_wasm;
pub use fmt_command::{cmd_fmt, FmtMode};
pub use clean::cmd_clean;
pub use install::{cmd_install, InstallGrants};
pub use selfupdate::cmd_self_update;
pub use verify::cmd_verify;
pub(crate) use verify::set_allow_incomplete;
pub use ide::{cmd_ide_outline, cmd_ide_doc, cmd_ide_stdlib_snapshot};
pub use fix::cmd_fix;
pub use survive::{cmd_apply, cmd_survive, SurviveArgs};
pub use remove::cmd_remove;
pub use survive_legs::cmd_survive_test_leg;
pub use test_native::cmd_test_run_compile;
pub use docs_gen::cmd_docs_gen;

use std::hash::{Hash, Hasher};
use crate::err;

static TEST_RUN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(crate) fn mark_test_run() {
    TEST_RUN.store(true, std::sync::atomic::Ordering::Relaxed);
}

static STOCK_ARTIFACT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(crate) fn mark_stock_artifact() {
    STOCK_ARTIFACT.store(true, std::sync::atomic::Ordering::Relaxed);
}

pub(crate) fn stock_artifact() -> bool {
    STOCK_ARTIFACT.load(std::sync::atomic::Ordering::Relaxed)
}

pub(crate) fn run_kind() -> RunKind {
    if TEST_RUN.load(std::sync::atomic::Ordering::Relaxed) { RunKind::Tests } else { RunKind::Program }
}

pub(crate) fn run_kind_of_entry(file: &str) -> RunKind {
    let test_file = std::path::Path::new(file).file_stem().and_then(|s| s.to_str()).is_some_and(|s| s.ends_with("_test"));
    if test_file {
        return RunKind::Tests;
    }
    if run_kind() == RunKind::Program && is_module_of_an_application(file) { RunKind::Module } else { run_kind() }
}

fn is_module_of_an_application(file: &str) -> bool {
    let Some(proj) = crate::project::permissions_project_for(file) else { return false };
    let (Ok(src), Ok(file)) = (proj.root.join("src").canonicalize(), std::path::Path::new(file).canonicalize()) else { return false };
    let main = src.join("main.almd");
    main.is_file() && file != main && file.starts_with(&src)
}

pub(crate) fn permission_refusals(
    ir: &almide::ir::IrProgram,
    proj: &crate::project::Project,
    kind: RunKind,
) -> Result<Vec<grant_gate::Refusal>, String> {
    judged(ir, proj, kind).map(|(refused, _)| refused)
}

pub(crate) fn effect_map_of(ir: &almide::ir::IrProgram) -> almide::ir::effect::EffectMap {
    use almide::codegen::pass_effect_inference::EffectInferencePass;
    use almide::codegen::pass::NanoPass;

    EffectInferencePass.run(ir.clone(), almide::codegen::pass::Target::Rust).program.effect_map
}

fn judged(ir: &almide::ir::IrProgram, proj: &crate::project::Project, kind: RunKind) -> Result<(Vec<grant_gate::Refusal>, Vec<String>), String> {
    let map = &effect_map_of(ir);
    Ok((grant_gate::refusals(ir, map, proj, kind)?, grant_gate::unreached_past_the_grant(map, proj, kind)))
}

pub(crate) fn check_permissions(ir: &almide::ir::IrProgram, proj: &crate::project::Project, kind: RunKind) -> Result<(), String> {
    almide::wasm_leg::leave_out(Vec::new());
    let (refused, unreached) = judged(ir, proj, kind).inspect_err(|e| err(e))?;
    if !refused.is_empty() {
        grant_gate::print(&refused, &proj.root.join("almide.toml"));
        err(&format!("\n{} capability violation(s)", refused.len()));
        return Err(format!("{} capability violation(s)", refused.len()));
    }
    almide::wasm_leg::leave_out(unreached);
    Ok(())
}

/// What a manifest written before dialect epoch 15 meant by a name that now
/// means less (#4155, ADR-0026 D2): `IO` was files and the standard streams
/// and is the streams only, `Env` admitted starting a process and no longer
/// does. Said once per refused leaf the old name would have covered.
pub(crate) fn epoch15_category_note(
    e: almide::ir::effect::Effect,
    allowed: &std::collections::HashSet<almide::ir::effect::Effect>,
) -> Option<&'static str> {
    use almide::ir::effect::Effect;
    match e {
        Effect::FsRead | Effect::FsWrite if allowed.contains(&Effect::IoStdout) => Some(
            "files are `FS` (`FS.read`, `FS.write`) since dialect epoch 15; `IO` is the standard streams only",
        ),
        Effect::Proc if allowed.contains(&Effect::EnvRead) => Some(
            "starting a process is `Proc` since dialect epoch 15 — `Env` no longer grants it, because a started \
             command can reach every other capability",
        ),
        _ => None,
    }
}

pub fn proc_grant_of_every_command(proj: &crate::project::Project) -> Result<(), String> {
    let Ok(allowed) = crate::project::allowed_effects(&proj.permissions) else { return Ok(()) };
    if !allowed.contains(&almide::ir::effect::Effect::Proc) || !every_command(proj.proc_allow.as_deref()) {
        return Ok(());
    }
    err("error: [permissions] proc = [\"*\"] lets the program start any command, and a started command can reach every other capability");
    err("  hint: list the commands it may start — `proc = [\"git\"]` under [permissions] (ADR-0025)");
    Err("`Proc` granted for every command under --profile critical".to_string())
}

fn every_command(list: Option<&[String]>) -> bool {
    list.is_some_and(|l| l.iter().any(|c| c == crate::project::EVERY_PLACE))
}

/// The command a `@signals_process` stdlib fn (#4125: it starts no child but
/// signals or probes a pid) is bounded as by `[permissions] proc` — the one
/// it used to run. The embedded host applies the same rule at run time
/// (host_process.rs, ops 87 / 88).
const PROC_SIGNAL_COMMAND: &str = "kill";
/// The subprocess fns that START a child, and which argument of a call names
/// its command (#2589, R-process-02), are read off what each stdlib fn
/// reaches (#4817: a name list missed the `__os_*` leaves): `proc_spawn`.
use proc_spawn::CommandAt as ProcCommandAt;

/// The command literal a spawning call names, if it names one.
fn proc_command_literal<'a>(at: &ProcCommandAt, args: &'a [almide::ir::IrExpr]) -> Option<&'a str> {
    use almide::ir::IrExprKind;
    let cmd = match at {
        ProcCommandAt::Arg(i) => &args.get(*i)?.kind,
        ProcCommandAt::Field(i, f) => match &args.get(*i)?.kind {
            IrExprKind::Record { fields, .. } => &fields.iter().find(|(n, _)| n.as_str() == f)?.1.kind,
            _ => return None,
        },
    };
    match cmd {
        IrExprKind::LitStr { value } => Some(value.as_str()),
        _ => None,
    }
}

/// `[permissions] proc` (#2589, ADR-0025), statically: every call that starts
/// a child must name its command as a string literal on the list. A command
/// computed at run time, or a spawning fn passed as a value, cannot be checked
/// here and is refused too — so a program that compiles never starts a
/// command outside the list, on any target.
pub fn check_proc_allowlist(ir: &almide::ir::IrProgram, allow: &[String]) -> Result<(), String> {
    use almide::ir::visit::IrVisitor;
    use almide::ir::{CallTarget, IrExpr, IrExprKind};
    struct Scan<'a> {
        allow: &'a [String],
        bad: Vec<String>,
    }
    impl IrVisitor for Scan<'_> {
        fn visit_expr(&mut self, e: &IrExpr) {
            match &e.kind {
                IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. } => {
                    if almide_types::stdlib_info::is_signals_process_stdlib_fn(module.as_str(), func.as_str())
                        && !self.allow.iter().any(|c| c == PROC_SIGNAL_COMMAND)
                    {
                        let line = e.span.map_or(String::new(), |s| format!(" (line {})", s.line));
                        self.bad.push(format!(
                            "{module}.{func}(\"{PROC_SIGNAL_COMMAND}\"){line}: `{PROC_SIGNAL_COMMAND}` is not in [permissions] proc"
                        ));
                    }
                    if let Some(at) = proc_spawn::spawning().get(&(module.to_string(), func.to_string())) {
                        let line = e.span.map_or(String::new(), |s| format!(" (line {})", s.line));
                        match at.as_ref().and_then(|at| proc_command_literal(at, args)) {
                            Some(value) if self.allow.iter().any(|c| c == value) => {}
                            Some(value) => {
                                self.bad.push(format!("{module}.{func}(\"{value}\"){line}: `{value}` is not in [permissions] proc"))
                            }
                            None => self.bad.push(format!(
                                "{module}.{func}{line}: the command is not a string literal{}, so [permissions] proc cannot check it",
                                if matches!(at, Some(ProcCommandAt::Field(..))) { " in a `process.ProcessCommand { cmd: \"…\", … }` written at the call" } else { "" }
                            )),
                        }
                    }
                }
                IrExprKind::FnRef { name } => {
                    let n = name.as_str();
                    if let Some((m, f)) = n.split_once('.').filter(|(m, f)| proc_spawn::spawning().contains_key(&(m.to_string(), f.to_string()))) {
                        self.bad.push(format!("{m}.{f} passed as a value: [permissions] proc cannot check its command"));
                    }
                    if let Some(f) = n.strip_prefix("process.").filter(|f| almide_types::stdlib_info::is_signals_process_stdlib_fn("process", f)) {
                        if !self.allow.iter().any(|c| c == PROC_SIGNAL_COMMAND) {
                            self.bad.push(format!(
                                "process.{f} passed as a value: `{PROC_SIGNAL_COMMAND}` is not in [permissions] proc"
                            ));
                        }
                    }
                }
                _ => {}
            }
            almide::ir::visit::walk_expr(self, e);
        }
    }
    let mut scan = Scan { allow, bad: Vec::new() };
    // The bundled stdlib's own bodies (a wrapper handing its record's `cmd`
    // to its leaf) are judged at the program's calls into them, not here.
    let user_modules = ir.modules.iter().filter(|m| !almide_types::stdlib_info::BUNDLED_MODULES.contains(&m.name.as_str()));
    for f in ir.functions.iter().chain(user_modules.flat_map(|m| m.functions.iter())) {
        scan.visit_expr(&f.body);
    }
    if scan.bad.is_empty() {
        return Ok(());
    }
    for b in &scan.bad {
        err(&format!("error: {b}"));
    }
    err(&format!("  hint: [permissions] proc = {allow:?} in almide.toml lists the commands process.* may start"));
    Err(format!("{} [permissions] proc violation(s)", scan.bad.len()))
}

/// Apply `[permissions] proc`: the static gate above, and the same list as
/// the embedded wasm host's run-time bound (`almide:process/spawn` answers a
/// command outside it with an err naming the command).
/// The whole `[permissions]` gate: the capability allow-list (`allow`, via
/// [`check_permissions`]) and the subprocess allow-list (`proc`, #2589).
/// `[permissions]` is a property of the program, not of the target (#3275):
/// the build routes reach it through `compile_driver::optimize_gate_and_link`,
/// and `check` calls it directly. Each violation is printed as it is found.
pub fn enforce_project_permissions(ir: &almide::ir::IrProgram, proj: &crate::project::Project) -> Result<(), String> {
    enforce_project_permissions_as(ir, proj, run_kind())
}

static ONLY_LOOKS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(crate) fn only_look() {
    ONLY_LOOKS.store(true, std::sync::atomic::Ordering::Relaxed);
    crate::project_fetch::set_cache_only(true);
}

pub(crate) fn install_place_guards(file: &str) {
    if ONLY_LOOKS.load(std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    place_guard::install_for(file)
}

pub(crate) fn places_held(proj: &crate::project::Project) -> Result<(), String> {
    place_guard::held(proj, run_kind())
}

pub(crate) fn enforce_project_permissions_as(ir: &almide::ir::IrProgram, proj: &crate::project::Project, kind: RunKind) -> Result<(), String> {
    // `[permissions] fs` (#4022): the directories the program may touch. Paths
    // are run-time values, so the bound is enforced where they are used: the
    // embedded wasm host checks every fs op and preopens only these roots, and
    // the native build embeds them in `main` (`build::inject_fs_scope`).
    // A platform whose build has no descriptor-relative fs calls cannot hold
    // the bound against a concurrent rewrite: the key is refused here, before
    // anything is built or run, rather than enforced by a racy path check.
    let fs_scope = proj.fs_scope(kind == RunKind::Tests);
    almide_rt_core::fs_beneath_core::fs_scope_platform_check(fs_scope.is_some())?;
    almide_wasm_run::set_fs_scope(fs_scope);
    check_permissions(ir, proj, kind)?;
    enforce_proc_allowlist(ir, proj.proc_allow.as_deref())
}

/// `[permissions] native` (#4093): `Err` with the refusal when a fetched
/// dependency of `proj` brings native code the manifest does not grant.
/// With `announce`, a native build names each granted dependency that brings
/// native code, once per package per process (a test run builds many files).
pub(crate) fn enforce_native_grants(
    proj: &crate::project::Project,
    fetched: &[crate::project::FetchedDep],
    announce: bool,
) -> Result<(), String> {
    let deps = crate::native_grant::survey(proj, fetched);
    if let Some(refusal) = crate::native_grant::refusal(proj, &deps) {
        return Err(refusal);
    }
    if announce {
        static ANNOUNCED: std::sync::Mutex<Vec<std::path::PathBuf>> = std::sync::Mutex::new(Vec::new());
        let mut seen = ANNOUNCED.lock().unwrap_or_else(|p| p.into_inner());
        if !seen.contains(&proj.root) {
            seen.push(proj.root.clone());
            for line in crate::native_grant::granted_lines(&deps) {
                err(&line);
            }
        }
    }
    Ok(())
}

/// Resolve the dependencies of the project governing `entry` (the one
/// lookup, `project::manifest_for_entry`; #4830: it read `./almide.toml`
/// while the build compiled the entry's own project) before a command that
/// builds runs (#4093): a fetch error (an untrusted owner, a source changed
/// under the lock, a `--locked` miss, a missing repository) and an ungranted
/// native dependency ([`enforce_native_grants`]) are printed and exit 1.
/// Several build routes read the dependencies with errors swallowed (the
/// wasm test lane resolved against an empty set), so the refusal is made
/// once, here, for every route.
pub(crate) fn resolve_deps_or_exit(entry: &str) {
    let Some(proj) = crate::project::permissions_project_for(entry) else { return };
    if proj.dependencies.is_empty() && proj.media_grants.is_empty() {
        return;
    }
    let fetched = crate::project_fetch::fetch_all_deps(&proj).unwrap_or_else(|e| {
        err(&e);
        std::process::exit(1);
    });
    if let Err(refusal) = enforce_native_grants(&proj, &fetched, false) {
        err(&refusal);
        std::process::exit(1);
    }
    enforce_media_grants_or_exit(&proj, &fetched);
}

/// `[trust] media` (ADR-0032 D7): exit 1 with the E118 refusal when a
/// dependency owns a script-capable media type the root manifest does not
/// grant, a grant names a type its package does not declare, or two owners
/// overlap.
fn enforce_media_grants_or_exit(proj: &crate::project::Project, fetched: &[crate::project::FetchedDep]) {
    let deps = crate::media_grant::survey(proj, fetched);
    if let Some(refusal) = crate::media_grant::refusal(proj, &deps) {
        err(&refusal);
        std::process::exit(1);
    }
}

/// `almide check`'s share of the dependency gate: the media grant only, as
/// it is a check-time rule (ADR-0032 D7). Fetch errors are left to the check.
pub(crate) fn check_media_grants_or_exit(entry: &str) {
    let Some(proj) = crate::project::permissions_project_for(entry) else { return };
    if proj.dependencies.is_empty() && proj.media_grants.is_empty() {
        return;
    }
    let Ok(fetched) = crate::project_fetch::fetch_all_deps(&proj) else { return };
    enforce_media_grants_or_exit(&proj, &fetched);
}

pub fn enforce_proc_allowlist(ir: &almide::ir::IrProgram, allow: Option<&[String]>) -> Result<(), String> {
    let allow = allow.filter(|_| !every_command(allow));
    almide_wasm_run::set_proc_allowlist(allow.map(<[String]>::to_vec));
    match allow {
        Some(list) => check_proc_allowlist(ir, list),
        None => Ok(()),
    }
}

/// `[permissions].allow` → the categories it grants, via the one shared
/// matcher (`project::allowed_effects`). The manifest gate in `main` refuses
/// an unknown name on its line before any command runs; this reports it
/// again for a caller that reached here without that gate (#3247).
pub(crate) fn allowed_permissions_or_report(
    permissions: &[String],
) -> Result<std::collections::HashSet<almide::ir::effect::Effect>, String> {
    crate::project::allowed_effects(permissions).inspect_err(|e| err(&format!("error: {e}")))
}

/// Compute a 64-bit hash of a byte slice (using DefaultHasher).
fn hash64(data: &[u8]) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    data.hash(&mut hasher);
    hasher.finish()
}

/// Cache directory for incremental compilation.
fn incremental_cache_dir() -> std::path::PathBuf {
    std::path::PathBuf::from(".almide/cache")
}

/// The native v1 render of `pending`'s checked input — or of its source when
/// it carries none — with the certificates of the MIR it renders from, in the
/// native route's own family (native-calls with its runtime blocks, bounds).
/// The one render both the build ([`render_v1_native_or_fallback`]) and
/// `verify --mir` (#4909) take, so the certificates are of the MIR that ships.
/// Returns the source text it took from `pending` and the callbacks scope,
/// which must outlive whatever else is generated from `pending`.
#[allow(clippy::type_complexity)]
pub(crate) fn render_v1_native_certified(
    pending: &mut crate::compile_driver::PendingRust,
) -> (
    almide_mir::native_callbacks::Scope,
    String,
    Result<(String, Vec<(String, String, String)>), almide_mir::lower::LowerError>,
) {
    let source_text = std::mem::take(&mut pending.source);
    let native_input = pending.native_input.take();
    let fs_scope = pending.fs_scope.clone();
    let host = pending.host_source();
    let callbacks = almide_mir::native_callbacks::Scope::enter(std::mem::take(&mut pending.native_text)).with_host_source(host);
    let rendered = match native_input {
        Some((ir, checker)) => almide_mir::pipeline::try_render_rust_checked_scoped_certified(&source_text, ir, checker, fs_scope),
        // A caller without checked IR retains the standalone source route.
        None => almide_mir::pipeline::try_render_rust_source_certified(&source_text),
    };
    (callbacks, source_text, rendered)
}

/// The v1 MIR trust-spine render used by `--verified`/`--native-verified`:
/// try `almide_mir::pipeline::try_render_rust_source`, falling back to the v0
/// `rs_code` on any WALL — a v1-rendered program is never wrong, so a wall
/// just means "build via v0 exactly as without the flag". Shared by
/// `cmd_build`'s native path (`build.rs`) and `compile_to_binary_with`
/// (`run.rs`), which had identical copies of this try/fallback logic gated
/// behind their own (different) `native_verified` conditions.
///
/// `metered` is the linked IR of a program that calls the meter prims
/// (`almide_ir::runtime_use::uses_metered_prims`, read from the IR, never
/// from `rs_code`: a user string literal is emitted into that text verbatim,
/// and `println("almide_rt_prim_budget_x")` was refused here, #3486).
///
/// `pending` retains the checked frontend input and produces the standard codegen's Rust. It runs only on a route
/// that ships it (a wall, a bounded fs program, a metered splice): a program
/// the v1 render covers never pays for it (#4595).
pub(crate) fn render_v1_native_or_fallback(
    mut pending: crate::compile_driver::PendingRust,
    metered: Option<almide::ir::IrProgram>,
    opts: &crate::codegen::CodegenOptions,
) -> String {
    let (_callbacks, source_text, rendered) = render_v1_native_certified(&mut pending);
    let rs_code = move || pending.generate();
    // ALMIDE_FORCE_METER_CODEGEN=1 meters the program in the standard
    // codegen even when the whole program renders — the differential that
    // holds the codegen meter to the v1 render (tests/fan_region_floor_test.rs).
    let metered = match metered {
        Some(ir) if almide_base::env::flag("ALMIDE_FORCE_METER_CODEGEN") => {
            return meter_in_codegen(ir, opts, "forced by ALMIDE_FORCE_METER_CODEGEN");
        }
        other => other,
    };
    // ALMIDE_FORCE_METER_SPLICE=1 takes the region-splice route even when the
    // whole program renders — the differential that holds the two routes'
    // spends equal (tests/fan_meter_splice_test.rs).
    let force_splice = metered.is_some() && almide_base::env::flag("ALMIDE_FORCE_METER_SPLICE");
    // #4828, #4930 (owner ruling 2026-11-24 W2): the v1 render's own
    // certificates — of the MIR it rendered — are judged by the linked
    // verifier against the exact Rust text that ships, before rustc sees it.
    // A rejection is a compiler bug: the build stops.
    let rendered = rendered.map(|(rust, certs)| {
        if let Err(e) = almide::certificate_gate_native::judge_native(&format!("almide {}", env!("ALMIDE_VERSION_LINE")), "native v1 render", &rust, &certs) {
            err(&format!(
                "error[certificate-rejected]: the native v1 render's own certificate does not hold, which is a compiler bug — please report it\n  {e}"
            ));
            std::process::exit(1);
        }
        rust
    });
    match rendered {
        Ok(_) if force_splice => {
            let ir = metered.expect("force_splice implies a metered program");
            link_metered_regions(&source_text, rs_code(), "forced by ALMIDE_FORCE_METER_SPLICE", ir, opts)
        }
        Ok(v1_code) => {
            if almide_base::env::flag("ALMIDE_VERIFIED_DEBUG") {
                err(&format!("native: v1 trust-spine render"));
            }
            v1_code
        }
        Err(e) => {
            record_native_wall(if metered.is_some() { "metered" } else { "program" }, &source_text, &e.to_string());
            // Stage 1 probe: fuel is built on the trust spine ONLY. A v0
            // fallback has no Charge ops, so the probe would silently report
            // nothing — the exact silent-miss the probe exists to prevent.
            // Hard error instead of a quiet unmeasured run.
            if almide_mir::charge_probe::probe_enabled() {
                err(&format!(
                    "error: ALMIDE_FUEL_PROBE / --time-report require the v1 native render, but it walled\n  reason: {e}\n  hint: the deterministic meter cannot measure a v0-codegen binary; fix the wall or drop the flag"
                ));
                std::process::exit(1);
            }
            // Budget semantics (fan.bounded / fan.race / fan.timeout): the
            // program walled on the whole-program v1 render, so the standard
            // codegen builds it with the v1-rendered regions linked in
            // (#3669), or meters the regions itself (#3673).
            if let Some(ir) = metered {
                return link_metered_regions(&source_text, rs_code(), &e.to_string(), ir, opts);
            }
            // #931 made this note loud because verified was an explicit
            // opt-in; #1074 makes it opt-in again because verified is now the
            // DEFAULT and a wall is normal operation for a large legitimate
            // class of programs (every derived Codec returns Value). The
            // routing changes nothing observable — the standard codegen
            // produces a correct binary — so ambient stderr noise reads as a
            // false warning. `-v` / ALMIDE_VERBOSE=1 (or the deeper
            // ALMIDE_VERIFIED_DEBUG) surfaces it for native-rung-coverage
            // debugging. The wasm leg is untouched: there a wall IS an error.
            if almide_base::env::flag("ALMIDE_VERBOSE") || almide_base::env::flag("ALMIDE_VERIFIED_DEBUG") {
                err(&format!("note: verified native render walled — building via the standard codegen\n  reason: {e}"));
            }
            rs_code()
        }
    }
}

/// W3 (#4006, owner ruling 2026-11-24): a route the verified native render
/// does not serve — `--target rust` source, `--repr-c` / `--cdylib`, the
/// rustc `--target wasi` route, the REPL — ships the standard codegen's Rust,
/// which no certificate covers. It stays, declared unverified (decision row
/// witness.native-verified-fallback), and says so on every use.
pub(crate) fn warn_unverified_route(route: &str) {
    err(&format!(
        "warning: {route} is an unverified route: it ships the standard codegen's Rust, which no certificate covers (#4006); `almide build` / `almide run` ship the verified native render"
    ));
}

/// #4006: one line per verified native render wall into the file
/// `ALMIDE_NATIVE_WALL_LOG` names, `wall<TAB>route<TAB>hash<TAB>reason<TAB>caller`
/// (the caller: the executable that started this compiler, a test binary
/// where the process table says so), so a whole test run's walls are counted (scripts/check-native-walls.sh
/// --cli-log), not only the corpus programs the gate builds itself. When a
/// directory `<log>.src` exists, the program's source is kept there under its
/// hash, for triage.
pub(crate) fn record_native_wall(route: &str, source_text: &str, reason: &str) {
    let Some(log) = almide_base::env::var("ALMIDE_NATIVE_WALL_LOG") else { return };
    let hash = format!("{:016x}", hash64(source_text.as_bytes()));
    let reason = reason.replace(['\n', '\t'], " ");
    use std::io::Write as _;
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&log) {
        let _ = f.write_all(format!("wall\t{route}\t{hash}\t{reason}\t{}\n", wall_caller()).as_bytes());
    }
    let src_dir = std::path::PathBuf::from(format!("{log}.src"));
    if src_dir.is_dir() {
        let _ = std::fs::write(src_dir.join(format!("{hash}.almd")), source_text);
    }
}

/// The file name of the executable that started this process, for the wall
/// log's caller column (empty where the platform does not say).
fn wall_caller() -> String {
    #[cfg(target_os = "linux")]
    {
        let ppid = std::os::unix::process::parent_id();
        if let Ok(cmd) = std::fs::read(format!("/proc/{ppid}/cmdline")) {
            let first = cmd.split(|b| *b == 0).next().unwrap_or_default();
            let path = String::from_utf8_lossy(first);
            return path.rsplit('/').next().unwrap_or_default().to_string();
        }
    }
    String::new()
}

fn verbose() -> bool {
    almide_base::env::flag("ALMIDE_VERBOSE") || almide_base::env::flag("ALMIDE_VERIFIED_DEBUG")
}

/// #3669: link the v1-rendered metered regions of `source_text` into the
/// standard codegen's `rs_code` (whose region fns already delegate to them —
/// `MeteredRegionDelegatePass`). `whole_wall` is why the whole-program render
/// was not used. When a region itself is outside the v1 subset, the program
/// `metered` is built again with the codegen's own meter (#3673) — never
/// without one, which would change which arm wins.
pub(crate) fn link_metered_regions(
    source_text: &str,
    rs_code: String,
    whole_wall: &str,
    metered: almide::ir::IrProgram,
    opts: &crate::codegen::CodegenOptions,
) -> String {
    match almide_mir::pipeline::try_render_metered_splice(source_text) {
        Ok(splice) => {
            if verbose() {
                err(&format!("note: metered program built via the standard codegen, its regions rendered by the trust spine\n  reason: {whole_wall}"));
            }
            rs_code + &splice
        }
        Err(e) => meter_in_codegen(metered, opts, &format!("a region is outside the v1 native render: {e}")),
    }
}

/// #3673: build the metered program with the standard codegen's own
/// deterministic meter (`MeterChargePass` + its runtime).
fn meter_in_codegen(metered: almide::ir::IrProgram, opts: &crate::codegen::CodegenOptions, why: &str) -> String {
    if verbose() {
        err(&format!("note: metered program built via the standard codegen, its regions metered by the standard codegen\n  reason: {why}"));
    }
    crate::codegen_metered(metered, opts)
}

/// The `[dependencies]` search paths of `entry`'s own project (the one
/// lookup, `project::manifest_for_entry`: never the working directory's,
/// #4830), exiting the process on a fetch failure; none outside a package.
/// Shared by `check`, `emit`, `fix`, `compile` and `survive`.
pub(crate) fn dep_paths_for(entry: &str) -> Vec<(crate::project::PkgId, std::path::PathBuf)> {
    match crate::project::permissions_project_for(entry) {
        Some(proj) => crate::project_fetch::fetch_all_deps(&proj)
            .unwrap_or_else(|e| { err(&format!("{}", e)); std::process::exit(1); })
            .into_iter()
            .map(|fd| (fd.pkg_id, fd.source_dir))
            .collect(),
        None => vec![],
    }
}

/// The `[permissions] fs` roots of `file`'s own project (the one lookup):
/// what a native build of `file` bakes in (#4833: it read the process-wide
/// copy, which a parallel check of another file could have set).
pub(crate) fn fs_scope_for(file: &str) -> Option<Vec<String>> {
    crate::project::permissions_project_for(file).and_then(|p| p.fs_scope(run_kind() == RunKind::Tests))
}

/// Load `[native-deps]` and dependency-presence info from the `almide.toml`
/// governing `file` (the one lookup, `project::manifest_for_entry`, #4830:
/// it used to read only `file`'s own directory and then the cwd, so a
/// `src/main.almd` entry got no `source_root` and the `CrateInputs` native-
/// grant backstop never ran). `source_root` (the directory containing
/// `almide.toml`, where `native/*.rs` lives) is `Some` whenever there's
/// anything to inject — native deps or `[dependencies]` — `None` otherwise.
/// Shared by `cmd_build` (`build.rs`) and `compile_to_binary_with` (`run.rs`).
pub(crate) fn load_native_build_config(file: &str) -> (Vec<crate::project::NativeDep>, Option<std::path::PathBuf>) {
    let Some(toml_path) = crate::project::manifest_for_entry(file) else { return (Vec::new(), None) };
    // A broken almide.toml is refused (#4829): ignoring it with a warning
    // dropped its [permissions] and [native-deps] alike.
    let parsed = crate::project::governing_manifest(&toml_path);
    let native_deps = parsed.native_deps.clone();
    let toml_dir = toml_path.parent().map(std::path::Path::to_path_buf).unwrap_or_else(|| std::path::PathBuf::from("."));
    let has_deps = !parsed.dependencies.is_empty();
    // A `native/` DIRECTORY is itself something to inject (#886): a package
    // whose only native requirement is a `native/*.rs` module — no
    // [native-deps], no [dependencies] — got `None` here, so the module was
    // never copied into the generated crate and the build failed with an
    // opaque `E0433: could not find <mod> in the crate root` pointing at
    // generated code the user cannot see.
    let has_native_dir = toml_dir.join("native").is_dir();
    let source_root =
        if !native_deps.is_empty() || has_deps || has_native_dir { Some(toml_dir) } else { None };
    (native_deps, source_root)
}

/// `collect_test_files`'s per-entry body: recurse into subdirectories, or
/// check a `.almd` file for a `test` block. A symlinked directory is not
/// descended (#4140): a link loop would collect the same files at every
/// level, and a link out would run tests from outside the tree. A directory
/// holding an `.almideignore` marker is not descended either: it holds `.almd`
/// files that are not tests to run (answer corpora, deliberately broken
/// diagnostics fixtures).
fn collect_test_files_entry(path: &std::path::Path, walk: &Walk, files: &mut Vec<String>) {
    let is_link = std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink());
    if path.is_dir() && !is_link {
        if project_scope::has_ignore_marker(path) || (walk.one_project && path.join("almide.toml").is_file()) {
            return;
        }
        files.extend(collect_almd_files(path, walk));
    } else if path.extension().map(|e| e == "almd").unwrap_or(false) {
        // Check if file contains a test block
        if let Ok(content) = almide::source_overlay::read_to_string(path) {
            if (walk.keep)(&content) {
                files.push(path.to_string_lossy().to_string());
            }
        }
    }
}

struct Walk {
    keep: fn(&str) -> bool,
    one_project: bool,
}

pub(crate) fn has_test_block(content: &str) -> bool {
    content.contains("\ntest ") || content.starts_with("test ")
}

fn has_main(content: &str) -> bool {
    content.lines().any(|line| {
        let line = line.strip_prefix("pub ").unwrap_or(line);
        line.strip_prefix("effect ").unwrap_or(line).starts_with("fn main(")
    })
}

/// Recursively collect .almd files that contain `test` blocks.
fn collect_test_files(dir: &std::path::Path) -> Vec<String> {
    collect_almd_files(dir, &Walk { keep: has_test_block, one_project: false })
}

pub(crate) fn collect_entry_files(root: &std::path::Path) -> Vec<String> {
    fn is_entry(content: &str) -> bool {
        has_test_block(content) || has_main(content)
    }
    collect_almd_files_under(root, &Walk { keep: is_entry, one_project: true })
}

fn collect_almd_files(dir: &std::path::Path, walk: &Walk) -> Vec<String> {
    // Skip hidden directories, target/, node_modules/, etc.
    let dir_name = dir.file_name().and_then(|n| n.to_str()).unwrap_or("");
    if project_scope::is_skipped_dir(dir_name) {
        return Vec::new();
    }
    collect_almd_files_under(dir, walk)
}

fn collect_almd_files_under(dir: &std::path::Path, walk: &Walk) -> Vec<String> {
    let mut files = Vec::new();
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.filter_map(|e| e.ok()) {
            if entry.file_type().is_ok_and(|t| t.is_symlink()) && entry.path().is_dir() {
                continue;
            }
            collect_test_files_entry(&entry.path(), walk, &mut files);
        }
    }
    files
}
