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
mod build_allocator;
mod crate_inputs;
mod native_lock;
pub(crate) use crate_inputs::native_rust_text;
mod native_target;
mod native_extern_gate;
pub(crate) mod grant_gate;
mod grant_exact;
pub use grant_exact::cmd_entry_reach;
pub(crate) mod place_gate;
pub(crate) mod permission_section;
mod place_guard;
pub(crate) use grant_gate::RunKind;
mod grant;
pub use grant::cmd_grant;
mod std_split;
mod js_host;
mod wasm_debug;
mod explain_copies;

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
    let ir = &almide::ir::exit_code::without_exit_guards(ir);
    let map = &effect_map_of(ir);
    Ok((grant_gate::refusals(ir, map, proj, kind)?, grant_gate::unreached_past_the_grant(map, proj, kind)))
}

pub(crate) const ENFORCE_UNWRITTEN_ENV: &str = "ALMIDE_ENFORCE_PERMISSIONS";

pub(crate) fn permissions_enforced(proj: &crate::project::Project) -> bool {
    proj.permissions_written || almide_base::env::flag(ENFORCE_UNWRITTEN_ENV)
}

fn warn_unwritten_table(refused: &[grant_gate::Refusal], proj: &crate::project::Project, kind: RunKind) {
    if refused.is_empty() {
        return;
    }
    static WARNED: std::sync::Mutex<Vec<(std::path::PathBuf, bool)>> = std::sync::Mutex::new(Vec::new());
    let mut seen = WARNED.lock().unwrap_or_else(|p| p.into_inner());
    let key = (proj.root.clone(), kind == RunKind::Tests);
    if seen.contains(&key) {
        return;
    }
    seen.push(key);
    let manifest = proj.root.join("almide.toml");
    grant_gate::print_as(&refused, &manifest, "warning");
    err(&format!(
        "\nwarning: {} writes no [permissions] table, so what is above is reported and not enforced in this release; the next release refuses it. `almide grant` writes the table (set {ENFORCE_UNWRITTEN_ENV}=1 to be refused now)",
        manifest.display(),
    ));
}

pub(crate) fn check_permissions(ir: &almide::ir::IrProgram, proj: &crate::project::Project, kind: RunKind) -> Result<(), String> {
    almide::wasm_leg::leave_out(Vec::new());
    let (refused, unreached) = judged(ir, proj, kind).inspect_err(|e| err(e))?;
    if !permissions_enforced(proj) {
        warn_unwritten_table(&refused, proj, kind);
        return Ok(());
    }
    if !refused.is_empty() {
        grant_gate::print(&refused, &proj.root.join("almide.toml"));
        err(&format!("\n{} capability violation(s)", refused.len()));
        return Err(format!("{} capability violation(s)", refused.len()));
    }
    almide::wasm_leg::leave_out(unreached);
    Ok(())
}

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

pub fn unchecked_dependencies(proj: &crate::project::Project) -> Result<(), String> {
    let found = crate::project_fetch::unvouched_deps(proj).inspect_err(|e| err(e))?;
    if found.unchecked.is_empty() && found.outside_ledger.is_empty() {
        return Ok(());
    }
    for (_, why) in found.unchecked.iter().chain(&found.outside_ledger) {
        err(&format!("error: --profile critical refuses a dependency nobody vouches for: {why}"));
    }
    if !found.unchecked.is_empty() {
        err("  hint: use a version of the package that requires it whose repository has a complete almide.lock, or name the dependency in this project's own almide.toml (ADR-0045)");
    }
    if !found.outside_ledger.is_empty() {
        err("  hint: depend on a tag the ledger records (a tag of a github.com/almide package released before this almide), or vendor the package as a `path =` dependency (ADR-0047)");
    }
    Err("a dependency nobody vouches for under --profile critical".to_string())
}

fn every_command(list: Option<&[String]>) -> bool {
    list.is_some_and(|l| l.iter().any(|c| c == crate::project::EVERY_PLACE))
}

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
    let fs_scope = proj.fs_scope(kind == RunKind::Tests);
    almide_rt_core::fs_beneath_core::fs_scope_platform_check(fs_scope.is_some())?;
    almide_wasm_run::set_fs_scope(fs_scope);
    check_permissions(ir, proj, kind)?;
    enforce_proc_allowlist(proj.proc_allow.as_deref());
    Ok(())
}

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

pub(crate) fn package_evidence_or_exit(entry: &str) {
    let Some(proj) = crate::project::permissions_project_for(entry) else { return };
    let policy = almide::review_trust::Policy::of(&proj.trust_policy);
    if policy.evidence != almide::review_trust::Evidence::Require || proj.dependencies.is_empty() {
        return;
    }
    let fetched = match crate::project_fetch::fetch_all_deps(&proj) {
        Ok(f) => f,
        Err(e) => {
            err(&e);
            std::process::exit(1);
        }
    };
    let mut refused = false;
    for dep in fetched {
        let reached = almide::package_evidence::Reached { name: dep.pkg_id.mod_name(), version: dep.version.clone(), root: dep.package_dir.clone() };
        if let Some(d) = almide::package_evidence::judge(&reached, &proj.root, &policy) {
            refused = true;
            err(&crate::diagnostic_render::display(&d));
        }
    }
    if refused {
        std::process::exit(1);
    }
}

pub(crate) fn review_records_or_exit(entry: &str) {
    let proj = crate::project::permissions_project_for(entry);
    let policy = match &proj {
        Some(proj) => almide::review_trust::Policy::of(&proj.trust_policy),
        None => almide::review_trust::Policy::of(&Default::default()),
    };
    let mut refused = false;
    let mut reviewed = Vec::new();
    let mut take = |diagnostics: Vec<crate::diagnostic::Diagnostic>| {
        for d in diagnostics {
            refused |= matches!(d.level, crate::diagnostic::Level::Error);
            err(&crate::diagnostic_render::display(&d));
        }
    };
    for (record, text) in crate::review::SDK_RECORDS {
        let (diagnostics, covered, signed) = crate::review::shipped_sdk(record, text);
        take(diagnostics);
        let distrust = policy.vouch_for(&signed, record).err();
        reviewed.extend(covered.into_iter().map(|c| crate::ir::native_review::Reviewed {
            package: String::new(),
            module: c.module,
            file: c.file,
            name: c.name,
            key: c.key,
            effects: c.effects,
            fetched: false,
            distrust: distrust.clone(),
        }));
    }
    let mut roots = Vec::new();
    if let Some(proj) = &proj {
        roots.push((proj.root.clone(), String::new(), true));
        if !proj.dependencies.is_empty()
            && let Ok(fetched) = crate::project_fetch::fetch_all_deps(proj)
        {
            roots.extend(fetched.into_iter().map(|d| (d.package_dir, d.pkg_id.mod_name(), false)));
        }
    }
    for (root, package, is_root) in roots {
        let pkg = crate::review::Package::at(&root);
        let (diagnostics, covered, signed) = crate::review::judge(&pkg, is_root);
        take(diagnostics);
        let distrust = policy.vouch(&signed).err();
        reviewed.extend(covered.into_iter().map(|c| crate::ir::native_review::Reviewed {
            package: package.clone(),
            module: c.module,
            file: c.file,
            name: c.name,
            key: c.key,
            effects: c.effects,
            fetched: true,
            distrust: distrust.clone(),
        }));
    }
    if refused {
        std::process::exit(1);
    }
    crate::ir::native_review::install(reviewed);
    crate::ir::native_review::install_debt(almide::review_trust::Policy::debt_modules(), policy.sdk_debt == almide::review_trust::Debt::Refuse);
}

fn enforce_media_grants_or_exit(proj: &crate::project::Project, fetched: &[crate::project::FetchedDep]) {
    let deps = crate::media_grant::survey(proj, fetched);
    if let Some(refusal) = crate::media_grant::refusal(proj, &deps) {
        err(&refusal);
        std::process::exit(1);
    }
}

pub(crate) fn check_media_grants_or_exit(entry: &str) {
    let Some(proj) = crate::project::permissions_project_for(entry) else { return };
    if proj.dependencies.is_empty() && proj.media_grants.is_empty() {
        return;
    }
    let Ok(fetched) = crate::project_fetch::fetch_all_deps(&proj) else { return };
    enforce_media_grants_or_exit(&proj, &fetched);
}

pub fn enforce_proc_allowlist(allow: Option<&[String]>) {
    let allow = allow.filter(|_| !every_command(allow));
    almide_wasm_run::set_proc_allowlist(allow.map(<[String]>::to_vec));
}

pub(crate) fn allowed_permissions_or_report(
    permissions: &[String],
) -> Result<std::collections::HashSet<almide::ir::effect::Effect>, String> {
    crate::project::allowed_effects(permissions).inspect_err(|e| err(&format!("error: {e}")))
}

fn hash64(data: &[u8]) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    data.hash(&mut hasher);
    hasher.finish()
}

fn incremental_cache_dir() -> std::path::PathBuf {
    std::path::PathBuf::from(".almide/cache")
}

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
        None => almide_mir::pipeline::try_render_rust_source_certified(&source_text),
    };
    (callbacks, source_text, rendered)
}

pub(crate) fn render_v1_native_or_fallback(
    mut pending: crate::compile_driver::PendingRust,
    metered: Option<almide::ir::IrProgram>,
    opts: &crate::codegen::CodegenOptions,
) -> String {
    let (_callbacks, source_text, rendered) = render_v1_native_certified(&mut pending);
    let rs_code = move || pending.generate();
    let metered = match metered {
        Some(ir) if almide_base::env::flag("ALMIDE_FORCE_METER_CODEGEN") => {
            return meter_in_codegen(ir, opts, "forced by ALMIDE_FORCE_METER_CODEGEN");
        }
        other => other,
    };
    let force_splice = metered.is_some() && almide_base::env::flag("ALMIDE_FORCE_METER_SPLICE");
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
            if almide_mir::charge_probe::probe_enabled() {
                err(&format!(
                    "error: ALMIDE_FUEL_PROBE / --time-report require the v1 native render, but it walled\n  reason: {e}\n  hint: the deterministic meter cannot measure a v0-codegen binary; fix the wall or drop the flag"
                ));
                std::process::exit(1);
            }
            if let Some(ir) = metered {
                return link_metered_regions(&source_text, rs_code(), &e.to_string(), ir, opts);
            }
            if almide_base::env::flag("ALMIDE_VERBOSE") || almide_base::env::flag("ALMIDE_VERIFIED_DEBUG") {
                err(&format!("note: verified native render walled — building via the standard codegen\n  reason: {e}"));
            }
            rs_code()
        }
    }
}

pub(crate) fn warn_unverified_route(route: &str) {
    err(&format!(
        "warning: {route} is an unverified route: it ships the standard codegen's Rust, which no certificate covers (#4006); `almide build` / `almide run` ship the verified native render"
    ));
}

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

fn meter_in_codegen(metered: almide::ir::IrProgram, opts: &crate::codegen::CodegenOptions, why: &str) -> String {
    if verbose() {
        err(&format!("note: metered program built via the standard codegen, its regions metered by the standard codegen\n  reason: {why}"));
    }
    crate::codegen_metered(metered, opts)
}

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

pub(crate) fn fs_scope_for(file: &str) -> Option<Vec<String>> {
    crate::project::permissions_project_for(file).and_then(|p| p.fs_scope(run_kind() == RunKind::Tests))
}

pub(crate) fn load_native_build_config(file: &str) -> (Vec<crate::project::NativeDep>, Option<std::path::PathBuf>) {
    let Some(toml_path) = crate::project::manifest_for_entry(file) else { return (Vec::new(), None) };
    let parsed = crate::project::governing_manifest(&toml_path);
    let native_deps = parsed.native_deps.clone();
    let toml_dir = toml_path.parent().map(std::path::Path::to_path_buf).unwrap_or_else(|| std::path::PathBuf::from("."));
    let has_deps = !parsed.dependencies.is_empty();
    let has_native_dir = toml_dir.join("native").is_dir();
    let has_allocator = build_allocator::for_this_build(parsed.allocator).is_some();
    let source_root =
        if !native_deps.is_empty() || has_deps || has_native_dir || has_allocator { Some(toml_dir) } else { None };
    (native_deps, source_root)
}

fn collect_test_files_entry(path: &std::path::Path, walk: &Walk, files: &mut Vec<String>) {
    let is_link = std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink());
    if path.is_dir() && !is_link {
        if project_scope::has_ignore_marker(path) || (walk.one_project && path.join("almide.toml").is_file()) {
            return;
        }
        files.extend(collect_almd_files(path, walk));
    } else if path.extension().map(|e| e == "almd").unwrap_or(false) {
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
