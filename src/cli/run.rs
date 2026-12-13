use std::process::Command;
use crate::err;
use super::{hash64, cargo_build_generated_with_native, cargo_build_test_with_native};
use super::build_dir::{evict_stale_artifacts, shared_run_project_dir, touch_used, BuildDirLock};

/// Compile an .almd file to a native binary, returning the path to the executable.
/// Uses incremental caching: if the generated Rust code hasn't changed, skips cargo build.
pub fn compile_to_binary(file: &str, no_check: bool, test_mode: bool, release: bool, project_dir_override: Option<&std::path::Path>) -> Result<std::path::PathBuf, String> {
    compile_to_binary_with(file, no_check, test_mode, release, project_dir_override, false)
}

/// `compile_to_binary` with the NATIVE trust-spine opt-in (#764): when
/// `native_verified`, try the v1 MIR renderer first (same Perceus MIR as the
/// wasm leg; Drop erased to Rust scope-end, ownership verified pre-render) and
/// fall back to the v0 source on a WALL — a v1-rendered program is never wrong.
pub fn compile_to_binary_with(file: &str, no_check: bool, test_mode: bool, release: bool, project_dir_override: Option<&std::path::Path>, native_verified: bool) -> Result<std::path::PathBuf, String> {
    let t = PhaseTimer::start();
    let src = generate_native_source(file, no_check, test_mode, native_verified, &t)?;
    let out = src.build(test_mode, release, project_dir_override);
    t.lap("cargo");
    out
}

pub(crate) struct NativeSource {
    pub rs_code: String,
    pub native_deps: Vec<crate::project::NativeDep>,
    /// The directory holding the package's almide.toml (where native/ lives).
    pub source_root: Option<std::path::PathBuf>,
}

impl NativeSource {
    pub(crate) fn build(&self, test_mode: bool, release: bool, project_dir_override: Option<&std::path::Path>) -> Result<std::path::PathBuf, String> {
        let use_test_harness = test_mode || !super::cargo_build::defines_entry_point(&self.rs_code);
        build_native_cached(&self.rs_code, use_test_harness, release, project_dir_override, &self.native_deps, self.source_root.as_deref())
    }
}

pub(crate) fn native_test_source(file: &str, no_check: bool) -> Result<NativeSource, String> {
    generate_native_source(file, no_check, true, false, &PhaseTimer::start())
}

pub(crate) fn native_program_source(file: &str) -> Result<NativeSource, String> {
    generate_native_source(file, false, false, true, &PhaseTimer::start())
}

fn generate_native_source(file: &str, no_check: bool, test_mode: bool, native_verified: bool, t: &PhaseTimer) -> Result<NativeSource, String> {
    let opts = crate::codegen::CodegenOptions::default();
    let (pending, metered, _) = crate::try_compile_pending(file, no_check, &opts)
        .map_err(|_| "compile failed".to_string())?;
    t.lap("frontend");
    if !test_mode && super::native_extern_gate::check(pending.ir(), file).is_err() {
        return Err("compile failed".to_string());
    }
    let rs_code = if test_mode {
        pending.generate_tests(metered)?
    } else if native_verified {
        super::render_v1_native_or_fallback(pending, metered, &opts)
    } else {
        pending.generate()
    };
    t.lap("v1-native-render");
    let rs_code = super::build::arm_alloc_count(rs_code);
    let rs_code = super::build::inject_fs_scope(rs_code, super::fs_scope_for(file));

    let (native_deps, source_root) = super::load_native_build_config(file);
    Ok(NativeSource { rs_code, native_deps, source_root })
}

pub(crate) struct PhaseTimer {
    on: bool,
}

static PHASE_CLOCK: std::sync::Mutex<Option<(std::time::Instant, std::time::Instant)>> = std::sync::Mutex::new(None);

impl PhaseTimer {
    pub(crate) fn start() -> Self {
        let on = almide_base::env::flag("ALMIDE_TIME_PHASES");
        if on {
            let now = std::time::Instant::now();
            PHASE_CLOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get_or_insert((now, now));
        }
        Self { on }
    }
    pub(crate) fn lap(&self, label: &str) {
        if !self.on { return; }
        let now = std::time::Instant::now();
        let mut clock = PHASE_CLOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let (origin, last) = clock.get_or_insert((now, now));
        crate::err(&format!("[phase] {:<18} {:>7.0}ms   (cumulative {:>7.0}ms)",
            label,
            now.duration_since(*last).as_secs_f64() * 1000.0,
            now.duration_since(*origin).as_secs_f64() * 1000.0));
        *last = now;
    }
}

pub(crate) fn phase_lap(label: &str) {
    PhaseTimer::start().lap(label);
}

pub(crate) fn build_native_cached(
    rs_code: &str,
    use_test_harness: bool,
    release: bool,
    project_dir_override: Option<&std::path::Path>,
    native_deps: &[crate::project::NativeDep],
    source_root: Option<&std::path::Path>,
) -> Result<std::path::PathBuf, String> {
    build_native_cached_in(rs_code, use_test_harness, release, project_dir_override, native_deps, source_root, None)
}

pub(crate) fn build_native_cached_locked(
    rs_code: &str,
    release: bool,
    native_deps: &[crate::project::NativeDep],
    source_root: Option<&std::path::Path>,
    held: &BuildDirLock,
) -> Result<std::path::PathBuf, String> {
    build_native_cached_in(rs_code, false, release, None, native_deps, source_root, Some(held))
}

fn build_native_cached_in(
    rs_code: &str,
    use_test_harness: bool,
    release: bool,
    project_dir_override: Option<&std::path::Path>,
    native_deps: &[crate::project::NativeDep],
    source_root: Option<&std::path::Path>,
    held: Option<&BuildDirLock>,
) -> Result<std::path::PathBuf, String> {
    let project_dir = project_dir_override.map(std::path::PathBuf::from)
        .unwrap_or_else(shared_run_project_dir);
    std::fs::create_dir_all(&project_dir)
        .map_err(|e| format!("Failed to create temp directory: {}", e))?;

    let dep_key = native_deps.iter()
        .map(|d| format!("{}={}@{}", d.name, d.spec, d.target.as_deref().unwrap_or("")))
        .collect::<Vec<_>>()
        .join(",");
    let inputs = super::crate_inputs::CrateInputs::collect(source_root)?;
    let native_key = inputs.cache_key();
    let triple = super::native_target::cross_target().unwrap_or_default();
    let env_key = super::crate_inputs::build_environment_key(&project_dir);
    let cpu = release.then(super::native_target::release_target_cpu).flatten().unwrap_or_default();
    let hash_input = format!(
        "{}:test={}:release={}:deps={}:root={:?}:native={}:target={}:cpu={}:env={}",
        rs_code, use_test_harness, release, dep_key, source_root, native_key, triple, cpu, env_key
    );
    let code_hash = format!("{:016x}", hash64(hash_input.as_bytes()));
    let profile_dir = if release { "release" } else { "debug" };
    let bin_path = project_dir.join("target").join(profile_dir).join(format!("almide-{}", code_hash));
    phase_lap("cache-key");

    if cached_binary_intact(&bin_path) {
        touch_used(&bin_path);
        touch_used(&binary_digest_path(&bin_path));
        return Ok(bin_path);
    }

    static BUILD_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = project_dir_override
        .is_none()
        .then(|| BUILD_LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
    let _flock = match held {
        Some(_) => None,
        None => Some(BuildDirLock::acquire(&project_dir)?),
    };
    phase_lap("lock");

    if cached_binary_intact(&bin_path) {
        touch_used(&bin_path);
        touch_used(&binary_digest_path(&bin_path));
        return Ok(bin_path);
    }

    evict_stale_artifacts(&project_dir);
    if let Some(cap) = super::cache_bound::cache_max_bytes() {
        super::cache_bound::bound_build_artifacts(&project_dir, cap);
    }

    let result = super::cargo_ice::build_recovering_from_ice(&project_dir, || {
        if use_test_harness {
            cargo_build_test_with_native(rs_code, &project_dir, native_deps, source_root, &inputs)
        } else {
            cargo_build_generated_with_native(rs_code, &project_dir, release, native_deps, source_root, &inputs)
        }
    });

    match result {
        Ok(built_path) => {
            if let Some(parent) = bin_path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let staged = bin_path.with_extension(format!("stage-{}", std::process::id()));
            if let Err(e) = std::fs::copy(&built_path, &staged) {
                return Err(format!("failed to stage built binary {} -> {}: {}",
                    built_path.display(), staged.display(), e));
            }
            if let Err(e) = std::fs::rename(&staged, &bin_path) {
                let _ = std::fs::remove_file(&staged);
                return Err(format!("failed to stage built binary {} -> {}: {}",
                    built_path.display(), bin_path.display(), e));
            }
            phase_lap("stage");
            record_binary_digest(&bin_path)?;
            phase_lap("digest");
            Ok(bin_path)
        }
        Err(e) => Err(e),
    }
}

pub(super) fn binary_digest_path(bin: &std::path::Path) -> std::path::PathBuf {
    let mut name = bin.file_name().unwrap_or_default().to_os_string();
    name.push(".blake3");
    bin.with_file_name(name)
}

fn file_digest(path: &std::path::Path) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    Some(blake3::hash(&bytes).to_hex().to_string())
}

pub(crate) fn cached_binary_intact(bin: &std::path::Path) -> bool {
    let Ok(want) = std::fs::read_to_string(binary_digest_path(bin)) else { return false };
    file_digest(bin).is_some_and(|got| got == want.trim())
}

pub(super) fn record_binary_digest(bin: &std::path::Path) -> Result<(), String> {
    let digest = file_digest(bin).ok_or_else(|| format!("cannot read the built binary {}", bin.display()))?;
    let path = binary_digest_path(bin);
    let staged = path.with_extension(format!("stage-{}", std::process::id()));
    std::fs::write(&staged, digest).map_err(|e| format!("cannot record the binary digest {}: {e}", staged.display()))?;
    std::fs::rename(&staged, &path).map_err(|e| {
        let _ = std::fs::remove_file(&staged);
        format!("cannot record the binary digest {}: {e}", path.display())
    })
}

/// The launcher's own working directory, exported to the child as
/// `ALMIDE_CWD` on BOTH targets. The wasm guest resolves relative fs paths
/// against it (the `PWD` env var can be STALE when a parent process sets the
/// child cwd without updating it — Node `execFileSync(..., {cwd})`, IDE run
/// configs — #874); the native child gets the same variable so `env.get`
/// observes an identical environment across targets.
pub fn almide_cwd() -> Option<String> {
    std::env::current_dir()
        .ok()
        .and_then(|d| d.to_str().map(|s| s.to_string()))
}

fn binary_command(bin: &std::path::Path, program_args: &[String]) -> Command {
    let mut cmd = Command::new(bin);
    cmd.envs(launcher_env());
    cmd.args(program_args);
    cmd
}

fn launcher_env() -> Vec<(String, String)> {
    let mut vars = vec![("RUST_MIN_STACK".to_string(), "8388608".to_string())];
    if let Some(cwd) = almide_cwd() {
        vars.push(("ALMIDE_CWD".to_string(), cwd));
    }
    vars
}

fn with_exec_retry<T>(mut attempt: impl FnMut() -> std::io::Result<T>) -> Option<T> {
    let mut delay = std::time::Duration::from_millis(20);
    for _ in 0..6 {
        match attempt() {
            Ok(v) => return Some(v),
            Err(e) if e.raw_os_error() == Some(26) => {
                std::thread::sleep(delay);
                delay *= 2;
            }
            Err(e) => {
                err(&format!("Failed to execute: {}", e));
                std::process::exit(1);
            }
        }
    }
    err(&format!("Failed to execute: Text file busy (persisted after retries)"));
    None
}

/// Run a compiled binary with the given args, returning exit code. Unix
/// execs instead ([`exec_binary`]).
#[cfg(not(unix))]
pub fn run_binary(bin: &std::path::Path, program_args: &[String]) -> i32 {
    with_exec_retry(|| binary_command(bin, program_args).status())
        .map_or(1, |s| s.code().unwrap_or(1))
}

#[cfg(unix)]
fn exec_binary(bin: &std::path::Path, program_args: &[String]) -> i32 {
    use std::os::unix::process::CommandExt as _;
    crate::flush_out();
    let _: Option<()> = with_exec_retry(|| Err(binary_command(bin, program_args).exec()));
    1
}

#[cfg(not(unix))]
fn exec_binary(bin: &std::path::Path, program_args: &[String]) -> i32 {
    #[cfg(windows)]
    let _ = ctrlc::set_handler(|| {});
    run_binary(bin, program_args)
}

/// [`run_binary`], capturing stdout+stderr instead of inheriting them.
///
/// `almide test` needs the bytes to build its structured failure report, and
/// capturing is what makes a parallel suite's output DETERMINISTIC: each file's
/// output is printed whole, in sorted file order, instead of interleaving live
/// with every other worker (agents diff one run against the next).
pub fn run_binary_captured(bin: &std::path::Path, program_args: &[String]) -> (i32, String) {
    let (code, stdout, stderr) = run_binary_captured_io(bin, program_args);
    (code, stdout + &stderr)
}

/// [`run_binary_captured`] with the two streams kept apart: `almide test`
/// attributes a test's stdout to the test from libtest's markers, which only
/// the stdout stream carries (#2538).
pub fn run_binary_captured_io(bin: &std::path::Path, program_args: &[String]) -> (i32, String, String) {
    run_binary_captured_io_env(bin, program_args, &[])
}

/// [`run_binary_captured_io`] with extra environment for the child — the
/// test harness's completion ledger path (#4255).
pub fn run_binary_captured_io_env(bin: &std::path::Path, program_args: &[String], env: &[(&str, &std::ffi::OsStr)]) -> (i32, String, String) {
    let Some(out) = with_exec_retry(|| {
        let mut cmd = binary_command(bin, program_args);
        cmd.envs(env.iter().copied());
        cmd.output()
    }) else {
        return (1, String::new(), String::new());
    };
    (
        out.status.code().unwrap_or(1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn cmd_run_native(args: &RunArgs) -> i32 {
    let RunArgs { file, program_args, no_check, release, native_verified, time_report, .. } = *args;
    match compile_to_binary_with(file, no_check, false, release, None, native_verified) {
        Ok(bin) => {
            if time_report {
                let mut cmd = Command::new(&bin);
                cmd.env("RUST_MIN_STACK", "8388608");
                if let Some(cwd) = almide_cwd() {
                    cmd.env("ALMIDE_CWD", cwd);
                }
                cmd.args(program_args);
                run_with_time_report(cmd)
            } else {
                exec_binary(&bin, program_args)
            }
        }
        Err(e) => {
            err(&format!("Compile error:\n{}", e));
            1
        }
    }
}

fn run_with_time_report(mut cmd: Command) -> i32 {
    let probe_out = probe_out_path();
    let _ = std::fs::remove_file(&probe_out);
    cmd.env(almide_mir::charge_probe::PROBE_OUT_ENV, &probe_out);
    let t0 = std::time::Instant::now();
    let status = match cmd.status() {
        Ok(s) => s,
        Err(e) => {
            err(&format!("Failed to execute: {}", e));
            return 1;
        }
    };
    let wall_ns = t0.elapsed().as_nanos() as i64;
    let reading = std::fs::read_to_string(&probe_out).ok();
    let _ = std::fs::remove_file(&probe_out);
    let consumed: Option<i64> = reading
        .as_deref()
        .and_then(|r| r.strip_prefix("__ALMD_PROBE "))
        .and_then(|rest| rest.split_whitespace().next())
        .and_then(|s| s.parse().ok());
    match consumed {
        Some(units) => {
            let det_ms =
                units as f64 * almide_mir::charge_probe::CM1_NS_PER_CHARGE as f64 / 1e6;
            let wall_ms = wall_ns as f64 / 1e6;
            crate::err(&format!("time: {det_ms:.3}ms deterministic (≈{wall_ms:.3}ms wall here)"));
        }
        None => {
            crate::err("time: no deterministic meter in this run (probe line missing)");
        }
    }
    status.code().unwrap_or(1)
}

fn probe_out_path() -> std::path::PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    std::env::temp_dir().join(format!("almide-probe-{}-{nanos}.txt", std::process::id()))
}

/// Flags for [`cmd_run`] — bundled into one struct (was 7 positional
/// params, a max-params violation) so the function signature stays under
/// the params threshold. Field names match `dispatch_run`'s locals 1:1.
#[derive(Clone, Copy)]
pub struct RunArgs<'a> {
    pub file: &'a str,
    pub program_args: &'a [String],
    pub no_check: bool,
    pub release: bool,
    pub target: Option<&'a str>,
    pub verified: bool,
    pub native_verified: bool,
    /// ADR-0001 D5 dual-time report: compile with the deterministic meter and
    /// print `time: <det>ms deterministic (≈<wall>ms wall here)` after the run.
    pub time_report: bool,
}

pub fn cmd_run(args: RunArgs) {
    let RunArgs { file, program_args, target, verified, time_report, no_check, .. } = args;
    let wasm_leg = matches!(target, Some("wasm" | "wasm32" | "wasi"));
    if (wasm_leg || matches!(target, None | Some("rust" | "native"))) && declares_no_main(file) {
        run_mainless(file, wasm_leg, no_check);
        std::process::exit(0);
    }
    let code = match target {
        None | Some("rust") | Some("native") => cmd_run_native(&args),
        Some("wasm") | Some("wasm32") | Some("wasi") => cmd_run_wasm(file, program_args, verified, time_report),
        Some(other) => {
            err(&format!(
                "error: unknown run target '{}'\n  \
                 in `almide run --target {}`\n  \
                 supported targets: rust (default, native binary), wasm (wasmtime)\n  \
                 hint: drop --target to run natively, or use `--target wasm`",
                other, other
            ));
            1
        }
    };
    std::process::exit(code);
}

fn declares_no_main(file: &str) -> bool {
    let (program, _, parse_errors) = crate::parse_file(file);
    parse_errors.is_empty()
        && !program
            .decls
            .iter()
            .any(|d| matches!(d, crate::ast::Decl::Fn { name, .. } if name.as_str() == "main"))
}

fn run_mainless(file: &str, wasm_leg: bool, no_check: bool) {
    let leg = if wasm_leg { "wasm" } else { "rust" };
    err(&format!("note: {file} declares no `main`; running its test blocks (as `almide test {file} --target {leg}`)"));
    if wasm_leg {
        super::cmd_test_wasm(file, None, false, false);
    } else {
        super::cmd_test(file, no_check, None, false, false);
    }
}

pub(crate) fn wasmtime_fs_args(cmd: &mut Command, scope: Option<&[String]>, reads: bool, writes: bool) -> Result<(), String> {
    use crate::project::{FS_SCOPE_EXCEPT, FS_SCOPE_READ, FS_SCOPE_WRITE};
    if let Some(roots) = scope {
        if roots.iter().any(|root| root.starts_with(FS_SCOPE_EXCEPT)) {
            return Err("a stock runtime judges no exception, so it cannot hold a [permissions.except] fs".to_string());
        }
        let one_kind_only = roots.iter().any(|root| root.starts_with(FS_SCOPE_READ) || root.starts_with(FS_SCOPE_WRITE));
        if one_kind_only && reads && writes {
            return Err("a stock runtime opens a directory for reading and writing alike, so it cannot hold a [permissions] fs that lists different places to read and to write when FS.read and FS.write are both granted".to_string());
        }
        for root in roots {
            let (granted, dir) = match (root.strip_prefix(FS_SCOPE_READ), root.strip_prefix(FS_SCOPE_WRITE)) {
                (Some(dir), _) => (reads, dir),
                (_, Some(dir)) => (writes, dir),
                _ => (true, root.as_str()),
            };
            if granted {
                cmd.arg(format!("--dir={dir}"));
            }
        }
        return Ok(());
    }
    if cfg!(windows) {
        cmd.arg("--dir=.");
        let tmp = std::env::temp_dir();
        let tmp = tmp.to_string_lossy();
        cmd.arg(format!("--dir={}::/tmp", tmp.trim_end_matches(['\\', '/'])));
        cmd.arg("--env=TMPDIR=/tmp");
        cmd.arg("--env=ALMIDE_CWD=.");
    } else {
        cmd.arg("--dir=/");
    }
    Ok(())
}

pub(super) fn foreign_import(bytes: &[u8]) -> Option<(String, String)> {
    for payload in wasmparser::Parser::new(0).parse_all(bytes) {
        if let Ok(wasmparser::Payload::ImportSection(r)) = payload {
            for i in r.into_imports().flatten() {
                if matches!(i.ty, wasmparser::TypeRef::Func(_)) && i.module != "almide" {
                    return Some((i.module.to_string(), i.name.to_string()));
                }
            }
        }
    }
    None
}

pub(super) fn no_host_for_import(file: &str, module: &str, name: &str, lane: &str) -> String {
    format!(
        "error: this program imports `{module}.{name}` (an `@extern(wasm, \"{module}\", \"{name}\")` declaration), and {lane} has no host for it\n  \
         hint: `almide build {file} --target wasm --host js` writes the module with a JS host next to it — run it under node or in a page, where `init({{ {module}: {{ {name} }} }})` serves the import"
    )
}

fn run_wasm_component(bytes: &[u8], host_ops: &[i32], program_args: &[String]) -> i32 {
    let component = match almide_wasm_run::wasi_p3::to_p3(bytes, host_ops) {
        Ok(c) => c,
        Err(e) => {
            err(&format!("error: p3 component transform failed — this is an Almide bug: {e}"));
            return 1;
        }
    };
    match almide_wasm_run::run_component(&component, program_args) {
        Ok(code) => code.clamp(0, 255),
        Err(e) => {
            err(&format!("error: embedded wasm host: {e}"));
            1
        }
    }
}

fn cmd_run_wasm(file: &str, program_args: &[String], verified: bool, time_report: bool) -> i32 {
    if time_report || almide_base::env::flag("ALMIDE_FUEL_PROBE") {
        err("error: `--time-report` (the ALMIDE_FUEL_PROBE charge meter) is native-only: its deterministic meter has no wasm twin since the incumbent wasm renderer was retired (#2752)");
        err(&format!("  hint: `almide run {file} --time-report` reports both times natively; `ALMIDE_WASM_ALLOC_COUNT=1 almide run {file} --target wasm` measures the wasm run's allocations"));
        return 2;
    }
    let (bytes, host_ops) = match super::verify::certified(file, || super::wasm_compile::compile_to_wasm_bytes(file, false, verified, false, true)) {
        Ok(b) => b,
        Err(()) => return 1,
    };
    if let Some(refusal) = almide_wasm_run::component_availability::embedded_split(&host_ops) {
        err(&refusal);
        let first = refusal.lines().next().unwrap_or_default();
        err(&format!("{}{}", crate::WASM_WALL_MARKER, first.trim_start_matches("error[E081]: ")));
        return 1;
    }
    if almide_wasm_run::component_availability::embedded_runs_component(&host_ops) {
        return run_wasm_component(&bytes, &host_ops, program_args);
    }

    if let Some((module, name)) = foreign_import(&bytes) {
        err(&no_host_for_import(file, &module, &name, "`almide run --target wasm`"));
        return 1;
    }
    almide_wasm_run::export_launcher_env(launcher_env());
    match almide_wasm_run::run_wasm_real_stdin_args(&bytes, program_args) {
        Ok(r) => {
            crate::relay_program_output(&r.stdout, &r.stderr);
            if almide_base::env::flag("ALMIDE_WASM_ALLOC_COUNT") {
                match r.alloc_count {
                    Some(c) => crate::err(&format!("__ALMD_WASM_ALLOC {c} heap_end={}",
                        r.heap_end.map_or_else(|| "?".to_string(), |h| h.to_string()))),
                    None => crate::err("__ALMD_WASM_ALLOC absent (the module carries no counters)"),
                }
            }
            r.exit.clamp(0, 255)
        }
        Err(e) => {
            err(&format!("error: embedded wasm host: {e}"));
            1
        }
    }
}
