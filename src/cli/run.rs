use std::process::Command;
use crate::err;
use super::{hash64, cargo_build_generated_with_native, cargo_build_test_with_native};
use super::build_dir::{dir_for_program, evict_stale_artifacts, shared_run_project_dir, touch_used, BuildDirLock};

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

/// One file's generated native crate, before cargo: its Rust source and the
/// package context that shapes the crate around it.
pub(crate) struct NativeSource {
    pub rs_code: String,
    pub native_deps: Vec<crate::project::NativeDep>,
    /// The directory holding the package's almide.toml (where native/ lives).
    pub source_root: Option<std::path::PathBuf>,
}

impl NativeSource {
    /// Build this source through the content-keyed cache.
    pub(crate) fn build(&self, test_mode: bool, release: bool, project_dir_override: Option<&std::path::Path>) -> Result<std::path::PathBuf, String> {
        // #2370: one predicate, shared with the auto-`main` guards. This site was
        // already anchored; the guards were not, and they drifted apart.
        let use_test_harness = test_mode || !super::cargo_build::defines_entry_point(&self.rs_code);
        build_native_cached(&self.rs_code, use_test_harness, release, project_dir_override, &self.native_deps, self.source_root.as_deref())
    }
}

/// The native test harness's source for one test file (#4441: generated per
/// file, built per file or merged into one crate per run).
pub(crate) fn native_test_source(file: &str, no_check: bool) -> Result<NativeSource, String> {
    generate_native_source(file, no_check, true, false, &PhaseTimer::start())
}

/// The program `almide run` builds for `file` (the v1-rendered, verified
/// route), for `almide bench`, which must time that same program.
pub(crate) fn native_program_source(file: &str) -> Result<NativeSource, String> {
    generate_native_source(file, false, false, true, &PhaseTimer::start())
}

fn generate_native_source(file: &str, no_check: bool, test_mode: bool, native_verified: bool, t: &PhaseTimer) -> Result<NativeSource, String> {
    let opts = crate::codegen::CodegenOptions::default();
    // `metered`: from the IR, not the text — a user literal spelled like a
    // prim is emitted into `rs_code` verbatim (#3486).
    let (pending, metered, _) = crate::try_compile_pending(file, no_check, &opts)
        .map_err(|_| "compile failed".to_string())?;
    t.lap("frontend");
    // C-461: the program route refuses a reachable `@extern` fn with no
    // native binding and no Almide body (the test harness keeps its holes).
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
    // ALMIDE_ALLOC_COUNT (#2228): the counting allocator, when armed.
    let rs_code = super::build::arm_alloc_count(rs_code);
    let rs_code = super::build::inject_fs_scope(rs_code, super::fs_scope_for(file));

    // Load native deps from almide.toml (search in input file's directory, then CWD).
    // source_root is the directory containing almide.toml (where native/ lives).
    let (native_deps, source_root) = super::load_native_build_config(file);
    Ok(NativeSource { rs_code, native_deps, source_root })
}

/// Phase timing for the edit loop, behind `ALMIDE_TIME_PHASES=1`.
///
/// Unit 0.49 spent two retractions attributing the ~4s edit-loop cost by re-running the
/// phases as separate commands and summing them: the parts came to 0.86s against a 3.98s
/// whole, because a separately-invoked phase can hit a cache the real pipeline misses. This
/// measures the pipeline itself, which is the only thing that can be wrong about it.
///
/// Every timer reads ONE process-wide clock (#4683): the first timer started
/// sets its origin, and each lap is the time since the previous lap anywhere
/// in the process. So nested timers and [`phase_lap`] calls deep in the build
/// partition one timeline, and the laps sum to the cumulative figure. Before
/// that, each timer kept its own origin, and everything after the frontend's
/// last lap (the v1 render, the crate write, rustc, the digest) was in no lap.
pub(crate) struct PhaseTimer {
    on: bool,
}

/// The process's phase clock: (origin, previous lap). Set by the first timer
/// started while `ALMIDE_TIME_PHASES` is on.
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

/// One lap on the process clock, from a site that holds no timer (#4683).
pub(crate) fn phase_lap(label: &str) {
    PhaseTimer::start().lap(label);
}

/// Build a native binary from GENERATED Rust source through a content-addressed
/// cache: the key is the generated code itself (+ harness/profile/deps/target and every
/// file copied into the crate, see `CrateInputs`), never
/// the caller's source path. Identical generated code from ANY entry point —
/// `almide run`, `almide build`, a test harness compiling from a fresh tempdir —
/// reuses one cached binary and skips cargo entirely. (The hit test was
/// previously gated on a per-source-path side file, so path-unstable callers
/// like the 268-fixture cross-target gate paid a full rustc per fixture per
/// run even when the generated code was byte-identical.)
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

/// [`build_native_cached`] in the program's dir ([`dir_for_program`]) whose
/// [`BuildDirLock`] the caller already holds (#4269): `almide build` takes it before the cache check and
/// keeps it through the copy to `-o`, so the whole write-source → cargo →
/// copy window is one critical section. A concurrent build or `almide run`
/// in the same dir waits for it, and none can evict or rebuild the binary
/// between this build and its install.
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
    // Scratch dir. A per-call `project_dir_override` (one dir per test file)
    // gives each parallel worker its own `src/main.rs`, so cold rustc builds
    // run truly in parallel instead of serializing on the shared dir's
    // `BUILD_LOCK`. Otherwise: `ALMIDE_RUN_PROJECT_DIR`, else a shared default,
    // or the guest engine's dir inside either (`dir_for_program`).
    let project_dir = project_dir_override.map(std::path::PathBuf::from)
        .unwrap_or_else(|| dir_for_program(shared_run_project_dir(), rs_code));
    std::fs::create_dir_all(&project_dir)
        .map_err(|e| format!("Failed to create temp directory: {}", e))?;

    // Deps and source_root shape the generated Cargo.toml (and thus the built
    // binary), so they are part of the key: the same rs_code built against
    // different [native-deps] must not collide on one cache entry.
    let dep_key = native_deps.iter()
        .map(|d| format!("{}={}@{}", d.name, d.spec, d.target.as_deref().unwrap_or("")))
        .collect::<Vec<_>>()
        .join(",");
    // Everything copied INTO the crate besides `rs_code` — the package's and
    // every dependency package's `native/` tree, and the dependencies'
    // `[native-deps]` — is collected once here, hashed into the key, and the
    // SAME value is what the build writes (#887, #3091). Keyed by anything
    // narrower, editing an input the key did not see was a cache hit that
    // shipped the previous binary with exit 0.
    let inputs = super::crate_inputs::CrateInputs::collect(source_root)?;
    let native_key = inputs.cache_key();
    // The target triple (#2772) is part of the identity too: a musl build of
    // the same code is a different binary, and keyed without it `almide build
    // --target x86_64-unknown-linux-musl` would be a hit on the host binary.
    let triple = super::native_target::cross_target().unwrap_or_default();
    // And what shapes the binary from OUTSIDE the crate (#3091): the build
    // recipe, the toolchain, the flags and cargo config it reads.
    let env_key = super::crate_inputs::build_environment_key(&project_dir);
    // The release CPU tuning (#3604): a `--target-cpu portable` build of the
    // same code is a different binary from the default `native` one.
    let cpu = release.then(super::native_target::release_target_cpu).flatten().unwrap_or_default();
    let hash_input = format!(
        "{}:test={}:release={}:deps={}:root={:?}:native={}:target={}:cpu={}:env={}",
        rs_code, use_test_harness, release, dep_key, source_root, native_key, triple, cpu, env_key
    );
    let code_hash = format!("{:016x}", hash64(hash_input.as_bytes()));
    let profile_dir = if release { "release" } else { "debug" };
    let bin_path = project_dir.join("target").join(profile_dir).join(format!("almide-{}", code_hash));
    phase_lap("cache-key");

    // The binary's NAME is its full content key and it lands via atomic rename
    // (below). A hit is a binary whose bytes still hash to the digest recorded
    // when it was built (#4180): existence alone would execute whatever sits
    // under that name. The touch is what keeps a hit out of the age-based
    // eviction (#2500).
    if cached_binary_intact(&bin_path) {
        touch_used(&bin_path);
        touch_used(&binary_digest_path(&bin_path));
        return Ok(bin_path);
    }

    // Serialize cargo builds: the shared project dir has a single src/main.rs
    // and one generated binary, overwritten per compilation. Parallel writes
    // corrupt them. `BUILD_LOCK` serializes threads in this process; the
    // `flock` extends that across separate `almide` processes. The lock spans
    // the whole write→build→copy window — without covering the copy, a
    // concurrent build could overwrite the generated binary between our build
    // and our copy-out.
    static BUILD_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    // A unique per-call dir has its own src/main.rs, so the global mutex (which
    // only exists to serialize the shared default dir) isn't needed — the
    // per-dir flock still guards a separate process reusing the same dir.
    // The mutex guards no data — only the window — so a lock poisoned by a
    // build that panicked inside it is still the right lock to take.
    let _guard = project_dir_override
        .is_none()
        .then(|| BUILD_LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
    // A second flock on the same file from this process would wait on itself.
    let _flock = match held {
        Some(_) => None,
        None => Some(BuildDirLock::acquire(&project_dir)?),
    };
    phase_lap("lock");

    // Re-check the cache under the lock: another process/thread may have built
    // this exact binary while we waited, making a rebuild redundant. A binary
    // whose digest is missing or wrong is rebuilt over (#4180).
    if cached_binary_intact(&bin_path) {
        touch_used(&bin_path);
        touch_used(&binary_digest_path(&bin_path));
        return Ok(bin_path);
    }

    // Housekeeping before the build, so a dir full of week-old binaries is
    // relieved before rustc needs the space (#2500). Under the lock: no
    // build is writing here, and the removal never touches a directory.
    evict_stale_artifacts(&project_dir);
    // And by total size (#2608): the age rule never fires inside a burst of
    // distinct programs. Same lock, oldest artifacts first.
    if let Some(cap) = super::cache_bound::cache_max_bytes() {
        super::cache_bound::bound_build_artifacts(&project_dir, cap);
    }

    // One rustc ICE on a stale incremental session clears the session store
    // (under this same lock) and rebuilds once; see `build_recovering_from_ice`.
    let result = super::cargo_ice::build_recovering_from_ice(&project_dir, || {
        if use_test_harness {
            cargo_build_test_with_native(rs_code, &project_dir, native_deps, source_root, &inputs)
        } else {
            cargo_build_generated_with_native(rs_code, &project_dir, release, native_deps, source_root, &inputs)
        }
    });

    match result {
        Ok(built_path) => {
            // Copy the built binary to its content-keyed cached path. The
            // bare-rustc fast path doesn't create a cargo `target/<profile>/`
            // dir, so ensure bin_path's parent exists, and surface a copy
            // failure instead of silently leaving bin_path missing (→ "Failed
            // to execute" at run).
            if let Some(parent) = bin_path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            // Stage via copy-to-temp + ATOMIC RENAME: a direct fs::copy onto the
            // cached path leaves a window where the file is open for writing while
            // a PARALLEL test thread execs it — ETXTBSY ("Text file busy") on
            // Linux, the CI examples-suite flake. The rename swaps a fully-written
            // inode into place atomically, so an exec sees either the complete old
            // binary or the complete new one, never a half-staged file.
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

/// Where the content digest of a cached binary is kept (#4180). The suffix
/// names the algorithm: a sidecar from before #4682 (`.sha256`) is not read,
/// so its binary is a miss and is rebuilt; the age and size sweeps then evict
/// the orphaned sidecar like any other artifact.
pub(super) fn binary_digest_path(bin: &std::path::Path) -> std::path::PathBuf {
    let mut name = bin.file_name().unwrap_or_default().to_os_string();
    name.push(".blake3");
    bin.with_file_name(name)
}

/// The lowercase hex BLAKE3 of the file at `path` (#4682). BLAKE3 replaced
/// SHA-256 here: the same 256-bit collision and preimage margin against a
/// planted binary (#4180's threat), at about a tenth of the time on CPUs
/// without SHA extensions, where SHA-256 took about 15 ms of every native
/// build and every cache hit.
fn file_digest(path: &std::path::Path) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    Some(blake3::hash(&bytes).to_hex().to_string())
}

/// Is the cached binary at `bin` the one this compiler built there: present,
/// with a recorded digest its bytes still hash to (#4180)?
pub(crate) fn cached_binary_intact(bin: &std::path::Path) -> bool {
    let Ok(want) = std::fs::read_to_string(binary_digest_path(bin)) else { return false };
    file_digest(bin).is_some_and(|got| got == want.trim())
}

/// Record the digest of the binary just installed at `bin`, through a staged
/// file and a rename like the binary itself.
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

/// The launch command for a compiled binary — shared by the inheriting and the
/// capturing runners so they cannot drift in environment.
fn binary_command(bin: &std::path::Path, program_args: &[String]) -> Command {
    let mut cmd = Command::new(bin);
    cmd.envs(launcher_env());
    cmd.args(program_args);
    cmd
}

/// The variables `almide run` exports to the program on top of its own
/// environment, the same on both targets (#4774): the native child's thread
/// stack and the launcher's cwd. The wasm guest's environment is the
/// embedded host's, which takes the same list (`cmd_run_wasm`), so
/// `env.vars` lists the same names on both.
fn launcher_env() -> Vec<(String, String)> {
    let mut vars = vec![("RUST_MIN_STACK".to_string(), "8388608".to_string())];
    if let Some(cwd) = almide_cwd() {
        vars.push(("ALMIDE_CWD".to_string(), cwd));
    }
    vars
}

/// Run `attempt` through the ETXTBSY back-off. Belt for the parallel-test race
/// (the staging rename in `build_native_cached` is the root fix): if another
/// thread's stale write handle still overlaps the exec, back off briefly and
/// retry instead of failing the whole suite.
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

/// `almide run`'s native launch (#2809): the program REPLACES the launcher.
///
/// A launcher that spawned the program and waited kept a pid of its own, and a
/// signal sent to that pid alone — a supervisor's SIGTERM, a `kill <pid>` —
/// ended the launcher and left the program running, so the shutdown drain
/// `http.serve` does on SIGTERM/SIGINT (#2692) never started. Forwarding the
/// signal from a waiting launcher was the other design, and it is wrong the
/// moment the signal also reaches the program directly: a terminal Ctrl-C and
/// a `kill -- -<pgid>` or cgroup-wide stop signal the whole group, so the
/// program would see each signal TWICE — and a second signal is the forced
/// stop (exit 1, no drain). `exec` has no such double: the launcher's pid is
/// the program's, every signal (SIGTERM, SIGINT, SIGHUP, …) arrives once with
/// the program's own disposition, and the status the caller reaps is the
/// program's own — an exit code as C-350 passes it, or a death by signal
/// reported as a death by signal, never folded into a 128+n that C-350 lets
/// `process.exit` produce on purpose.
///
/// Only a failed exec returns: then the ETXTBSY back-off retries it, and any
/// other failure is reported and exits 1 as before.
#[cfg(unix)]
fn exec_binary(bin: &std::path::Path, program_args: &[String]) -> i32 {
    use std::os::unix::process::CommandExt as _;
    // exec discards the launcher's unflushed buffers.
    crate::flush_out();
    let _: Option<()> = with_exec_retry(|| Err(binary_command(bin, program_args).exec()));
    1
}

/// Windows has no exec: the launcher waits for the program. A console Ctrl-C
/// or Ctrl-Break reaches every process attached to the console, the program
/// included, so nothing is forwarded; the launcher only ignores it, so that it
/// does not exit before the program has drained and exited (#2809).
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

/// `almide run`'s native leg: compile + run one file, with the D5 dual-time
/// report leg (`--time-report`).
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

/// Run `cmd` and print the ADR-0001 D5 dual-time line after it: the
/// deterministic time (consumed charge units × CM-1) next to the measured
/// wall clock. The two never claim to be the same quantity — the declared
/// band between them is D5's ratio-only contract.
///
/// The meter reading comes back on a channel of its own (#3489): the probed
/// binary writes its `__ALMD_PROBE` line to the file
/// [`almide_mir::charge_probe::PROBE_OUT_ENV`] names, and the program's
/// stdout and stderr are both inherited untouched. Reading the line back out
/// of the program's stderr took a line the PROGRAM printed in that spelling
/// as the reading — and swallowed it from the program's output.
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

/// A path no other run uses: this process's id plus a clock reading.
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
        // Default and explicit native target: the cargo/rustc path.
        None | Some("rust") | Some("native") => cmd_run_native(&args),
        // WASM target: build the same module `almide build --target wasm`
        // emits, then execute it on the `wasmtime` CLI. Both targets must
        // produce byte-identical stdout/stderr/exit — the cross-target gate.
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

/// Does `file` parse and declare no `main`? A file that does not parse is
/// left to the leg's own compile, which reports the parse error.
fn declares_no_main(file: &str) -> bool {
    let (program, _, parse_errors) = crate::parse_file(file);
    parse_errors.is_empty()
        && !program
            .decls
            .iter()
            .any(|d| matches!(d, crate::ast::Decl::Fn { name, .. } if name.as_str() == "main"))
}

/// `almide run` on a file without `main`: both legs run its `test` blocks,
/// exactly as `almide test <file> --target <leg>` does — the same verdicts,
/// the same count line, and the zero rule's exit 5 when the file has no
/// `test` block either (there was nothing to run, #2204). The native leg used
/// to exec the raw libtest harness and the wasm leg refused the file; one
/// behaviour now holds on both. Returns only when every test passed.
fn run_mainless(file: &str, wasm_leg: bool, no_check: bool) {
    let leg = if wasm_leg { "wasm" } else { "rust" };
    err(&format!("note: {file} declares no `main`; running its test blocks (as `almide test {file} --target {leg}`)"));
    if wasm_leg {
        super::cmd_test_wasm(file, None, false, false);
    } else {
        super::cmd_test(file, no_check, None, false, false);
    }
}

/// The preopen strategy per host OS (#1066). Unix mirrors native absolute
/// paths by preopening the host root (`--dir=/`). Windows has no "/" to
/// preopen: the guest gets the CWD (relative fs paths keep working) plus the
/// host's real temp dir mapped at the WASI `/tmp` convention, with `TMPDIR`
/// steering `fs.temp_dir` there (the guest-side rule is
/// `$TMPDIR ?? "/tmp"`, C-189 — the explicit `--env` wins over inherit-env,
/// which on Windows would carry no TMPDIR at all). Shared by `cmd_run_wasm`
/// and the wasm test harness so both legs see one filesystem contract.
///
/// Under `[permissions] fs` (`scope`), the preopens are exactly the granted
/// roots instead (#4842: `--dir=/` turned the scope off on this route). A
/// place listed for one kind only is opened when the other kind is not
/// granted (`reads`, `writes`): the runtime opens a directory for both.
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
        // GetTempPath answers with a trailing separator; wasmtime's
        // `HOST::GUEST` mapping wants the bare directory.
        let tmp = std::env::temp_dir();
        let tmp = tmp.to_string_lossy();
        cmd.arg(format!("--dir={}::/tmp", tmp.trim_end_matches(['\\', '/'])));
        cmd.arg("--env=TMPDIR=/tmp");
        // The #874 cwd pin, Windows spelling: a host-absolute ALMIDE_CWD
        // (`D:\a\…`) can never match a guest preopen, and the inherited PWD
        // is a git-bash unix-style host path — equally unmatchable. "." IS
        // the launcher cwd here (the `--dir=.` preopen), so the guest's
        // relative-path prefix becomes `./…` and resolves inside it.
        cmd.arg("--env=ALMIDE_CWD=.");
    } else {
        cmd.arg("--dir=/");
    }
    Ok(())
}

/// The first function import of `bytes` outside the `almide.*` host contract
/// (#2275): a program's own `@extern(wasm, ..)` declaration.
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

/// The refusal for a program whose `@extern(wasm, module, name)` import the
/// embedded host does not serve (#2275) — one text for `almide run --target
/// wasm` and `almide test`'s wasm leg (#4324), which run on the same host: the
/// import is missing from the HOST, nothing was miscompiled.
pub(super) fn no_host_for_import(file: &str, module: &str, name: &str, lane: &str) -> String {
    format!(
        "error: this program imports `{module}.{name}` (an `@extern(wasm, \"{module}\", \"{name}\")` declaration), and {lane} has no host for it\n  \
         hint: `almide build {file} --target wasm --host js` writes the module with a JS host next to it — run it under node or in a page, where `init({{ {module}: {{ {name} }} }})` serves the import"
    )
}

/// Build `file` to a wasm module and execute it on the embedded host.
///
/// The same host `almide test`'s wasm leg runs on (#3046), so the observable
/// behavior matches `almide test --target wasm` and the `spec/wasm_cross`
/// gate. Program args after `--` are forwarded to the guest.
/// `wasmtime`'s own exit code is propagated unchanged, so a guest
/// `proc_exit(n)` surfaces as `n` exactly as a native binary's exit would.
/// `almide run --target wasm` over the program's p3 component (ADR-0023
/// step 7): the bytes `ALMIDE_COMPONENT_P3=1 almide build --component` ships,
/// with the run's real stdio, environment and arguments. Under
/// ALMIDE_WASM_ALLOC_COUNT the armed component writes the counter line
/// itself (the core host's globals are out of a host's reach in a component).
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
    // #2752: the deterministic meter (ADR-0001 D5, the `time:` line) is
    // native-only now — its wasm twin was the incumbent renderer's Σ-probe
    // instrumentation, and the structural leg carries no charge trace.
    // Refuse by name rather than print a report with half its line missing.
    if time_report || almide_base::env::flag("ALMIDE_FUEL_PROBE") {
        err("error: `--time-report` (the ALMIDE_FUEL_PROBE charge meter) is native-only: its deterministic meter has no wasm twin since the incumbent wasm renderer was retired (#2752)");
        err(&format!("  hint: `almide run {file} --time-report` reports both times natively; `ALMIDE_WASM_ALLOC_COUNT=1 almide run {file} --target wasm` measures the wasm run's allocations"));
        return 2;
    }
    // `run` does not expose the `--emit-unverified` waiver: running a module that
    // failed the Perceus RC gate would silently execute leaky/double-freeing code,
    // so a verification failure is always a hard error here. The waiver is
    // build-only (you opt into shipping a known-bad artifact, not into running it).
    let (bytes, host_ops) = match super::verify::certified(file, || super::wasm_compile::compile_to_wasm_bytes(file, false, verified, false, true)) {
        Ok(b) => b,
        Err(()) => return 1,
    };
    // ADR-0023 step 7: a program naming an op only the WASI 0.3 shim serves
    // runs as its p3 component — the stock artifact itself — on the embedded
    // host's wasi:http, whose transport is native's client.
    if let Some(refusal) = almide_wasm_run::component_availability::embedded_split(&host_ops) {
        err(&refusal);
        // The fuzzer's honest-wall line, as every wall path prints it.
        let first = refusal.lines().next().unwrap_or_default();
        err(&format!("{}{}", crate::WASM_WALL_MARKER, first.trim_start_matches("error[E081]: ")));
        return 1;
    }
    if almide_wasm_run::component_availability::embedded_runs_component(&host_ops) {
        return run_wasm_component(&bytes, &host_ops, program_args);
    }

    // The module imports `almide.*` and executes on the EMBEDDED host — the
    // exact host the corpus acceptance measured (fs, env and stdin
    // included), so `run --target wasm` reproduces the measured bytes
    // without an external runtime.
    // #2275: a declared `@extern(wasm, ..)` import has no host here — say
    // so, instead of wasmtime's "unknown import" at instantiation.
    if let Some((module, name)) = foreign_import(&bytes) {
        err(&no_host_for_import(file, &module, &name, "`almide run --target wasm`"));
        return 1;
    }
    // The environment `binary_command` gives the native child (#4774).
    almide_wasm_run::export_launcher_env(launcher_env());
    match almide_wasm_run::run_wasm_real_stdin_args(&bytes, program_args) {
        Ok(r) => {
            // The program's own output, byte for byte (not a compiler echo).
            crate::relay_program_output(&r.stdout, &r.stderr);
            // ALMIDE_WASM_ALLOC_COUNT (#2407): the counters the armed
            // module carried, in native's `__ALMD_ALLOC` line form.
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
