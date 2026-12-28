use std::sync::{Arc, Mutex};
use crate::host_race::Stream;

#[path = "host_fan.rs"]
mod fan;

#[path = "host_budget.rs"]
mod budget;

/// One wasm run's cross-target observables: stdout, stderr, exit code.
/// A trap WITHOUT a recorded `almide.exit` code is a runtime abort
/// (unreachable / div-by-zero / OOB) — exit 1, the native abort contract,
/// and (#1826) ONE stderr line naming it, `Error: wasm trap: <reason>`,
/// never a silent exit 1. Not every gate reads every field (the run
/// manifest hashes stdout only).
#[allow(dead_code)]
pub struct RunResult {
    /// The captured stdout as text — [`RunResult::stdout_bytes`] decoded
    /// lossily, for the harness gates that compare text.
    pub stdout: String,
    pub stderr: String,
    /// The captured stdout EXACTLY as the guest wrote it (C-399): a byte
    /// writer's non-UTF-8 bytes are kept here, never replaced.
    pub stdout_bytes: Vec<u8>,
    pub stderr_bytes: Vec<u8>,
    pub exit: i32,
    /// `main` RETURNED (#4255) — as opposed to the run ending through
    /// `almide.exit` (`process.exit`, an abort) or a trap. Exit status 0 does
    /// not imply it: `process.exit(0)` ends the run with 0 before `main` is
    /// done, so a harness that needs `main` to have run to its end (the test
    /// runner: every test reported) reads this, never the status.
    pub main_returned: bool,
    /// The bump-heap watermark (exported `__heap` global) after the run:
    /// total bytes the module ever allocated plus the fixed base — the
    /// allocation-ledger observable (#1586). None if the module predates
    /// the export.
    pub heap_end: Option<u64>,
    /// The allocation counters (#2407), read from the `__alloc_count` /
    /// `__alloc_reused` / `__alloc_bytes` / `__free_count` /
    /// `__region_reclaimed` globals a module
    /// emitted under the `ALMIDE_WASM_ALLOC_COUNT` switch carries. None for
    /// a shipped (unarmed) module — the counters are absent, not zero.
    pub alloc_count: Option<AllocCount>,
    /// Wall time of the `main` call alone, in seconds (#2980): entering the
    /// guest's `main` to its return (or trap) — no validation, compile,
    /// instantiate or linking. The steady-state boundary `almide bench`
    /// draws on both legs (the native leg times its own `main` in-process).
    pub main_secs: f64,
}

/// What the structural leg's allocator did during one run (#2407): the
/// churn the `__heap` watermark cannot show. `allocs` is every allocation
/// (a `$alloc` call or a fixed-size constructor's inlined bump, #2318),
/// `reused` the ones a size-class free-list pop served (the rest bumped
/// the heap), `bytes` the payload bytes requested in total, `frees`
/// every `$free` call, and `reclaimed` the blocks a region window's restore
/// took back wholesale without a `$free` (#1961).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AllocCount {
    pub allocs: u64,
    pub reused: u64,
    pub bytes: u64,
    pub frees: u64,
    pub reclaimed: u64,
}

impl AllocCount {
    /// The heap blocks still live when the run ended: `allocs − frees −
    /// reclaimed`. An armed `main` releases its top-let globals before it
    /// returns (almide_wasm::alloc_count), so after a normal exit a
    /// non-zero value is a leak; negative would be a double release.
    pub fn live(&self) -> i64 {
        self.allocs as i64 - self.frees as i64 - self.reclaimed as i64
    }
}

impl std::fmt::Display for AllocCount {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "allocs={} reused={} bytes={} frees={} reclaimed={} live={}",
            self.allocs,
            self.reused,
            self.bytes,
            self.frees,
            self.reclaimed,
            self.live()
        )
    }
}

struct Host {
    out: Arc<Mutex<Vec<u8>>>,
    err: Arc<Mutex<Vec<u8>>>,
    exit: Arc<Mutex<Option<i32>>>,
    fs_buf: Arc<Mutex<Vec<u8>>>,
    stdin: Arc<Mutex<StdinSource>>,
    args: Vec<String>,
    meter: budget::Meter,
    calls: Arc<Mutex<crate::http_call_host::HttpCalls>>,
    serve: Arc<Mutex<crate::host_serve::ServeState>>,
    net: Arc<Mutex<crate::net_host::NetRun>>,
    kv: Arc<Mutex<crate::kv_host::KvRun>>,
    procs: Arc<crate::host_process::RunChildren>,
    live_out: Option<Arc<Mutex<std::io::BufWriter<std::io::Stdout>>>>,
    err_last: Arc<Mutex<String>>,
    par: Option<Arc<fan::ParCtx>>,
    abort_site: i64,
    allowed_ops: AllowedOps,
    contain: Arc<Mutex<Contain>>,
    race: Arc<Mutex<crate::host_race::Race>>,
}

#[derive(Default)]
struct Contain {
    active: bool,
    held: Option<(Vec<u8>, bool)>,
    exit_marked: bool,
    oom: bool,
}

const OP_EXIT_MARK: i32 = 76;

enum Handles {
    Begin,
    End,
    Abort,
}

fn request_handles(host: &Host, h: Handles) -> usize {
    let mut net = host.net.lock().expect("net");
    let mut calls = host.calls.lock().expect("calls");
    match h {
        Handles::Begin => {
            net.request_begin();
            calls.request_begin();
            0
        }
        Handles::End => {
            net.request_end();
            calls.request_end();
            0
        }
        Handles::Abort => net.request_abort() + calls.request_abort(),
    }
}

pub(crate) type AllowedOps = Arc<std::collections::BTreeSet<i32>>;

fn allowed_ops_of(bytes: &[u8]) -> anyhow::Result<AllowedOps> {
    let ops = almide_wasm::cert_project::fs_call_ops_visible(bytes).map_err(anyhow::Error::msg)?;
    Ok(Arc::new(ops))
}

fn op_allowed(host: &Host, op: i32) -> wasmtime::Result<()> {
    if host.allowed_ops.contains(&op) {
        return Ok(());
    }
    Err(wasmtime::Error::msg(format!("almide.fs_call: op {op} is not one this module was built with")))
}

fn mark_oom(host: &Host) {
    host.contain.lock().expect("contain").oom = true;
}

fn stdout_is_terminal() -> bool {
    use std::io::IsTerminal as _;
    std::io::stdout().is_terminal()
}

impl crate::host_process::SpawnHost for Host {
    fn spawn_children(&self) -> &crate::host_process::RunChildren {
        &self.procs
    }
}

impl wasmtime::ResourceLimiter for Host {
    fn memory_growing(&mut self, current: usize, desired: usize, maximum: Option<usize>) -> wasmtime::Result<bool> {
        if maximum.is_some_and(|m| desired > m) {
            mark_oom(self);
            return Ok(false);
        }
        let delta = desired.saturating_sub(current);
        if self.meter.reserve(delta) {
            return Ok(true);
        }
        let granted = match &self.par {
            Some(par) => {
                par.release_pool();
                self.meter.reserve(delta)
            }
            None => false,
        };
        if !granted {
            mark_oom(self);
        }
        Ok(granted)
    }

    fn memory_grow_failed(&mut self, _error: wasmtime::Error) -> wasmtime::Result<()> {
        self.meter.undo_last();
        mark_oom(self);
        Ok(())
    }

    fn table_growing(&mut self, _current: usize, desired: usize, maximum: Option<usize>) -> wasmtime::Result<bool> {
        Ok(maximum.is_none_or(|m| desired <= m))
    }
}

fn kept_for_an_arm(host: &Host, stream: Stream, bytes: &[u8]) -> bool {
    host.race.lock().expect("race").keep(stream, bytes)
}

fn show(host: &Host, printed: crate::host_race::Printed) {
    for (stream, bytes) in printed {
        match stream {
            Stream::Out => emit_out(host, &bytes),
            Stream::ErrLine => emit_err_line_now(host, &bytes),
            Stream::ErrRaw => emit_err_raw_now(host, &bytes),
        }
    }
}

fn show_open_arms(host: &Host) {
    let printed = host.race.lock().expect("race").end();
    show(host, printed);
}

fn emit_out(host: &Host, bytes: &[u8]) {
    if kept_for_an_arm(host, Stream::Out, bytes) {
        return;
    }
    match &host.live_out {
        Some(w) => {
            use std::io::Write as _;
            let mut w = w.lock().expect("live stdout");
            let _ = w.write_all(bytes);
            if bytes.contains(&b'\n') || stdout_is_terminal() {
                let _ = w.flush();
            }
        }
        None => host.out.lock().expect("test harness invariant").extend_from_slice(bytes),
    }
}

fn stderr_write(parts: &[&[u8]]) {
    use std::io::Write as _;
    let mut e = std::io::stderr().lock();
    for p in parts {
        let _ = e.write_all(p);
    }
}

fn emit_err_line(host: &Host, line: &[u8]) {
    if hold_err(host, line, true) {
        return;
    }
    emit_err_line_now(host, line);
}

fn hold_err(host: &Host, bytes: &[u8], line: bool) -> bool {
    release_held(host);
    let mut c = host.contain.lock().expect("contain");
    let abort_shaped = bytes.starts_with(b"PANIC: ") || (line && bytes.starts_with(b"Error: "));
    if c.active && abort_shaped {
        *host.err_last.lock().expect("err last") = String::from_utf8_lossy(bytes).into_owned();
        c.held = Some((bytes.to_vec(), line));
        return true;
    }
    false
}

fn release_held(host: &Host) {
    let held = host.contain.lock().expect("contain").held.take();
    match held {
        Some((b, true)) => emit_err_line_now(host, &b),
        Some((b, false)) => emit_err_raw_now(host, &b),
        None => {}
    }
}

fn emit_err_line_now(host: &Host, line: &[u8]) {
    *host.err_last.lock().expect("err last") = String::from_utf8_lossy(line).into_owned();
    if kept_for_an_arm(host, Stream::ErrLine, line) {
        return;
    }
    if host.live_out.is_some() {
        stderr_write(&[line, b"\n"]);
    } else {
        let mut o = host.err.lock().expect("test harness invariant");
        o.extend_from_slice(line);
        o.push(b'\n');
    }
}

fn emit_err_raw(host: &Host, bytes: &[u8]) {
    if hold_err(host, bytes, false) {
        return;
    }
    emit_err_raw_now(host, bytes);
}

fn emit_err_raw_now(host: &Host, bytes: &[u8]) {
    *host.err_last.lock().expect("err last") = String::from_utf8_lossy(bytes).into_owned();
    if kept_for_an_arm(host, Stream::ErrRaw, bytes) {
        return;
    }
    if host.live_out.is_some() {
        stderr_write(&[bytes]);
    } else {
        host.err.lock().expect("test harness invariant").extend_from_slice(bytes);
    }
}

/// Where op 35 gets its bytes: a fixed buffer (tests, piped runs), or
/// the process's real stdin read at the FIRST guest read — so a program
/// that never touches stdin never blocks on an open terminal.
pub enum StdinSource {
    Buf(Vec<u8>),
    RealOnce,
}

static STDIN_BACK: Mutex<Vec<u8>> = Mutex::new(Vec::new());

thread_local! {
    static STDIN_TAKEN: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn stdin_given_back(n: usize) -> Vec<u8> {
    let mut back = STDIN_BACK.lock().expect("stdin given back");
    let k = n.min(back.len());
    back.drain(..k).collect()
}

fn settle_stdin(over: bool) {
    let taken = STDIN_TAKEN.take();
    if over {
        STDIN_BACK.lock().expect("stdin given back").splice(0..0, taken);
    }
}

impl StdinSource {
    fn take(&mut self, n: usize) -> Vec<u8> {
        if n == 0 {
            return Vec::new();
        }
        match self {
            StdinSource::Buf(b) => {
                let k = n.min(b.len());
                b.drain(..k).collect()
            }
            StdinSource::RealOnce if almide_rt_core::wait_core::almide_rt_wait_until().is_some() => {
                use std::io::BufRead;
                let mut out = stdin_given_back(n);
                while out.len() < n {
                    let ready = almide_rt_core::wait_core::almide_rt_wait_off_thread(|| {}, || std::io::stdin().lock().fill_buf().map(<[u8]>::len));
                    if !matches!(ready, Some(Ok(1..))) {
                        break;
                    }
                    let mut stdin = std::io::stdin().lock();
                    let got = stdin.fill_buf().map(|b| b[..b.len().min(n - out.len())].to_vec()).unwrap_or_default();
                    stdin.consume(got.len());
                    out.extend(got);
                }
                STDIN_TAKEN.with_borrow_mut(|t| t.extend_from_slice(&out));
                out
            }
            StdinSource::RealOnce => {
                use std::io::Read;
                const CHUNK: usize = 64 * 1024;
                let mut out = stdin_given_back(n);
                let mut stdin = std::io::stdin().lock();
                while out.len() < n {
                    let want = (n - out.len()).min(CHUNK);
                    let start = out.len();
                    out.resize(start + want, 0);
                    let got = stdin.read(&mut out[start..]).unwrap_or(0);
                    out.truncate(start + got);
                    if got < want {
                        break;
                    }
                }
                out
            }
        }
    }
}

include!("host_fs.rs");

pub(crate) fn guest_memory<T>(caller: &mut wasmtime::Caller<'_, T>) -> wasmtime::Result<wasmtime::Memory> {
    caller
        .get_export("memory")
        .and_then(|e| e.into_memory())
        .ok_or_else(|| wasmtime::Error::msg("the module exports no memory"))
}

pub(crate) fn read_guest<T>(caller: &wasmtime::Caller<'_, T>, mem: wasmtime::Memory, ptr: i32, len: i32) -> wasmtime::Result<Vec<u8>> {
    let data = mem.data(caller);
    let start = ptr as u32 as usize;
    match start.checked_add(len as u32 as usize) {
        Some(end) if end <= data.len() => Ok(data[start..end].to_vec()),
        _ => Err(wasmtime::Trap::MemoryOutOfBounds.into()),
    }
}

pub(crate) fn guest_span_fits<T>(caller: &wasmtime::Caller<'_, T>, mem: wasmtime::Memory, ptr: i32, len: usize) -> bool {
    (ptr as u32 as usize).checked_add(len).is_some_and(|end| end <= mem.data_size(caller))
}

fn append_line(caller: &mut wasmtime::Caller<'_, Host>, to_err: bool, ptr: i32, len: i32) -> wasmtime::Result<()> {
    let mem = guest_memory(caller)?;
    let mut line = read_guest(caller, mem, ptr, len)?;
    if to_err {
        emit_err_line(caller.data(), &line);
    } else {
        release_held(caller.data());
        line.push(b'\n');
        emit_out(caller.data(), &line);
    }
    Ok(())
}

pub fn run_wasm(bytes: &[u8]) -> anyhow::Result<RunResult> {
    run_wasm_with(bytes, &[])
}

/// Run with a fixed stdin buffer (tests; piped byte streams).
pub fn run_wasm_with(bytes: &[u8], stdin: &[u8]) -> anyhow::Result<RunResult> {
    run_wasm_src(bytes, StdinSource::Buf(stdin.to_vec()), None, &[], Some(harness_watchdog()), false)
}

fn harness_watchdog() -> std::time::Duration {
    let secs = almide_base::env::var("ALMIDE_WASM_WATCHDOG_SECS")
        .and_then(|v| v.trim().parse::<u64>().ok())
        .unwrap_or(30);
    std::time::Duration::from_secs(secs)
}

/// `run_wasm` WITHOUT the epoch watchdog — the timing runner
/// (`almide bench --target wasm`, #2150) and the wasm leg of `almide test`
/// (#3046), which runs a test file to completion as its native twin does. The watchdog is test-harness
/// equipment, and it is not free: epoch interruption makes wasmtime check
/// the epoch at every loop header and function entry, which measured 1.9x
/// on mandelbrot's inner loop and 1.2x on fft (same module, `wasmtime run`
/// with and without `-W timeout`, 2026-09-24). A bench must time the
/// emitted program, as the native leg's bench does and as a stock runtime
/// runs it. A bench of a diverging program hangs, exactly as it does natively.
pub fn run_wasm_unbounded(bytes: &[u8]) -> anyhow::Result<RunResult> {
    run_wasm_src(bytes, StdinSource::Buf(Vec::new()), None, &[], None, false)
}

/// [`run_wasm_unbounded`] with program arguments (the bench's workload
/// size, #2980), exactly as `almide run --target wasm -- args` passes them.
pub fn run_wasm_unbounded_args(bytes: &[u8], args: &[String]) -> anyhow::Result<RunResult> {
    run_wasm_src(bytes, StdinSource::Buf(Vec::new()), None, args, None, false)
}

/// Run under a hard linear-memory budget (bytes). Growth past the cap
/// fails, which the emitted allocator turns into the DEFINED
/// "Error: out of memory" + exit 1 (C-197) — the heap-budget
/// acceptance-gate observable (W-8; the RC arc's floor).
pub fn run_wasm_capped(bytes: &[u8], max_memory_bytes: usize) -> anyhow::Result<RunResult> {
    run_wasm_src(bytes, StdinSource::Buf(Vec::new()), Some(max_memory_bytes), &[], Some(harness_watchdog()), false)
}

/// Run with the process's real stdin, read lazily on first guest read
/// (the product runner — never blocks for programs that skip stdin). No
/// time limit, as native has none (#2615).
pub fn run_wasm_real_stdin(bytes: &[u8]) -> anyhow::Result<RunResult> {
    run_wasm_src(bytes, StdinSource::RealOnce, None, &[], None, false)
}

/// The product runner with program args (#1716), streaming LIVE (#2650):
/// output reaches the real stdout/stderr as the program runs, with native's
/// buffering rule, so a program that never returns — an `http.serve`
/// server — is observable while it runs. op 29 answers
/// [argv0, args...] and the guest's frame walk skips argv0. No time limit:
/// `almide run --target wasm` runs a program to completion exactly as the
/// native binary does (#2615 — it used to arm the test harness's 30 s
/// watchdog, so a program native finished in 36 s trapped with `interrupt`
/// on wasm, and every loop header paid the epoch check).
pub fn run_wasm_real_stdin_args(bytes: &[u8], args: &[String]) -> anyhow::Result<RunResult> {
    run_wasm_src(bytes, StdinSource::RealOnce, None, args, None, true)
}

pub(crate) const EMBEDDED_WASM_STACK: usize = 8 * 1024 * 1024;

pub(crate) const EMBEDDED_HOST_THREAD_STACK: usize = EMBEDDED_WASM_STACK + 56 * 1024 * 1024;

pub(crate) fn spawn_guest_thread<'scope, 'env, T: Send + 'scope>(
    scope: &'scope std::thread::Scope<'scope, 'env>,
    f: impl FnOnce() -> T + Send + 'scope,
) -> std::thread::ScopedJoinHandle<'scope, T> {
    std::thread::Builder::new()
        .name("almide-wasm-guest".to_string())
        .stack_size(EMBEDDED_HOST_THREAD_STACK)
        .spawn_scoped(scope, f)
        .expect("failed to spawn the embedded wasm guest thread")
}

pub(crate) fn spawn_resident_guest_thread(f: impl FnOnce() + Send + 'static) -> std::io::Result<std::thread::JoinHandle<()>> {
    std::thread::Builder::new().name("almide-wasm-fan".to_string()).stack_size(EMBEDDED_HOST_THREAD_STACK).spawn(f)
}

fn run_wasm_src(
    bytes: &[u8],
    stdin: StdinSource,
    max_memory_bytes: Option<usize>,
    args: &[String],
    watchdog: Option<std::time::Duration>,
    live: bool,
) -> anyhow::Result<RunResult> {
    std::thread::scope(|s| {
        spawn_guest_thread(s, || run_wasm_src_here(bytes, stdin, max_memory_bytes, args, watchdog, live))
            .join()
            .unwrap_or_else(|p| std::panic::resume_unwind(p))
    })
}

fn run_wasm_src_here(
    bytes: &[u8],
    stdin: StdinSource,
    max_memory_bytes: Option<usize>,
    args: &[String],
    watchdog: Option<std::time::Duration>,
    live: bool,
) -> anyhow::Result<RunResult> {
    wasmparser::validate(bytes)?;
    with_env_overlay(|o| o.clear());
    let mut cfg = wasmtime::Config::new();
    cfg.epoch_interruption(watchdog.is_some());
    cfg.max_wasm_stack(EMBEDDED_WASM_STACK);
    cfg.async_stack_size(EMBEDDED_WASM_STACK + 1024 * 1024);
    let engine = wasmtime::Engine::new(&cfg)?;
    let module = wasmtime::Module::new(&engine, bytes)?;
    let allowed_ops = allowed_ops_of(bytes)?;
    let budget = budget::Budget::new(max_memory_bytes);
    run_compiled(&engine, &module, Launch { stdin, budget, args, watchdog, live, abort_site: -1, allowed_ops })
}

/// A module compiled once and instantiated per run (#4441): the wasm test
/// run's one program runs a fresh instance per test file, and compiles it
/// (Cranelift) only here.
pub struct CompiledModule {
    engine: wasmtime::Engine,
    module: wasmtime::Module,
    allowed_ops: AllowedOps,
}

impl CompiledModule {
    /// Validate and compile `bytes` with the engine every embedded run uses.
    pub fn new(bytes: &[u8]) -> anyhow::Result<Self> {
        wasmparser::validate(bytes)?;
        let mut cfg = wasmtime::Config::new();
        cfg.epoch_interruption(false);
        cfg.max_wasm_stack(EMBEDDED_WASM_STACK);
        cfg.async_stack_size(EMBEDDED_WASM_STACK + 1024 * 1024);
        let engine = wasmtime::Engine::new(&cfg)?;
        let module = wasmtime::Module::new(&engine, bytes)?;
        let allowed_ops = allowed_ops_of(bytes)?;
        Ok(CompiledModule { engine, module, allowed_ops })
    }

    /// [`run_wasm_unbounded`] on a fresh instance, whose op 118 answers
    /// `selection` (see `almide_base::names::test_run_selection`).
    pub fn run_selected(&self, selection: i64) -> anyhow::Result<RunResult> {
        std::thread::scope(|s| {
            spawn_guest_thread(s, || {
                with_env_overlay(|o| o.clear());
                let launch = Launch {
                    stdin: StdinSource::Buf(Vec::new()),
                    budget: budget::Budget::new(None),
                    args: &[],
                    watchdog: None,
                    live: false,
                    abort_site: selection,
                    allowed_ops: self.allowed_ops.clone(),
                };
                run_compiled(&self.engine, &self.module, launch)
            })
            .join()
            .unwrap_or_else(|p| std::panic::resume_unwind(p))
        })
    }
}

struct Launch<'a> {
    stdin: StdinSource,
    budget: Arc<budget::Budget>,
    args: &'a [String],
    watchdog: Option<std::time::Duration>,
    live: bool,
    abort_site: i64,
    allowed_ops: AllowedOps,
}

fn run_compiled(engine: &wasmtime::Engine, module: &wasmtime::Module, launch: Launch<'_>) -> anyhow::Result<RunResult> {
    let Launch { stdin, budget, args, watchdog, live, abort_site, allowed_ops } = launch;
    let (engine, module) = (engine.clone(), module.clone());
    let out = Arc::new(Mutex::new(Vec::new()));
    let err = Arc::new(Mutex::new(Vec::new()));
    let exit = Arc::new(Mutex::new(None));
    let fs_buf = Arc::new(Mutex::new(Vec::new()));
    let stdin_buf = Arc::new(Mutex::new(stdin));
    let mut store = wasmtime::Store::new(
        &engine,
        Host {
            out: out.clone(),
            err: err.clone(),
            exit: exit.clone(),
            fs_buf: fs_buf.clone(),
            stdin: stdin_buf.clone(),
            args: args.to_vec(),
            meter: budget::Meter::new(budget.clone()),
            calls: Arc::default(),
            serve: Arc::new(Mutex::new(crate::host_serve::ServeState::default())),
            net: Arc::default(),
            kv: Arc::default(),
            procs: Arc::default(),
            live_out: live.then(|| Arc::new(Mutex::new(std::io::BufWriter::with_capacity(65536, std::io::stdout())))),
            err_last: Arc::new(Mutex::new(String::new())),
            par: None,
            abort_site,
            allowed_ops: allowed_ops.clone(),
            contain: Arc::default(),
            race: Arc::default(),
        },
    );
    store.limiter(|h| h as &mut dyn wasmtime::ResourceLimiter);
    let linker = host_linker(&engine)?;
    let ticked = watchdog.map(|_| Arc::new(std::sync::atomic::AtomicBool::new(false)));
    store.data_mut().par = Some(Arc::new(fan::ParCtx::new(
        (engine.clone(), module.clone(), linker.clone()),
        budget,
        ticked.clone(),
        args.to_vec(),
        allowed_ops,
    )));
    let ticker = watchdog.map(|after| {
        store.set_epoch_deadline(1);
        let eng = engine.clone();
        let ticked = ticked.clone();
        std::thread::spawn(move || {
            std::thread::sleep(after);
            if let Some(t) = ticked {
                t.store(true, std::sync::atomic::Ordering::SeqCst);
            }
            eng.increment_epoch();
        })
    });
    let instance = linker.instantiate(&mut store, &module)?;
    let main = instance.get_typed_func::<(), ()>(&mut store, "main")?;
    let main_started = std::time::Instant::now();
    let call = main.call(&mut store, ());
    let main_secs = main_started.elapsed().as_secs_f64();
    show_open_arms(store.data());
    let recorded = exit.lock().expect("test harness invariant").take();
    let main_returned = call.is_ok() && recorded.is_none();
    let exit_code = match (&call, recorded) {
        (Ok(()), None) => 0,
        (Err(_), Some(code)) => code,
        (Err(e), None) => {
            if almide_base::env::flag("ALMIDE_DBG_TRAP") {
                eprintln!("TRAP: {e:?}");
            }
            let named_die = is_unreachable_trap(e)
                && store.data().err_last.lock().expect("err last").starts_with("Error: ");
            if !named_die {
                emit_err_line(store.data(), trap_line(e).trim_end_matches('\n').as_bytes());
            }
            1
        }
        (Ok(()), Some(_)) => {
            anyhow::bail!("almide.exit recorded a code but the run returned normally")
        }
    };
    drop(ticker);
    crate::host_process::stop_unwaited(&store.data().procs);
    if let Some(w) = &store.data().live_out {
        use std::io::Write as _;
        let _ = w.lock().expect("live stdout").flush();
    }
    let read_global = |store: &mut wasmtime::Store<_>, name: &str| {
        instance.get_global(&mut *store, name).map(|g| match g.get(&mut *store) {
            wasmtime::Val::I32(v) => v as u32 as u64,
            wasmtime::Val::I64(v) => v as u64,
            _ => 0,
        })
    };
    let heap_end = read_global(&mut store, "__heap");
    let heap_end = match (heap_end, read_global(&mut store, "__heap_high")) {
        (Some(h), Some(hi)) => Some(h.max(hi)),
        (h, _) => h,
    };
    let alloc_count = match (
        read_global(&mut store, "__alloc_count"),
        read_global(&mut store, "__alloc_reused"),
        read_global(&mut store, "__alloc_bytes"),
        read_global(&mut store, "__free_count"),
        read_global(&mut store, "__region_reclaimed"),
    ) {
        (Some(allocs), Some(reused), Some(bytes), Some(frees), Some(reclaimed)) => {
            Some(AllocCount { allocs, reused, bytes, frees, reclaimed })
        }
        _ => None,
    };
    let stdout_bytes = out.lock().expect("test harness invariant").clone();
    let stderr_bytes = err.lock().expect("test harness invariant").clone();
    Ok(RunResult {
        stdout: String::from_utf8_lossy(&stdout_bytes).into_owned(),
        stderr: String::from_utf8_lossy(&stderr_bytes).into_owned(),
        stdout_bytes,
        stderr_bytes,
        exit: exit_code,
        main_returned,
        heap_end,
        alloc_count,
        main_secs,
    })
}

fn host_linker(engine: &wasmtime::Engine) -> anyhow::Result<wasmtime::Linker<Host>> {
    let mut linker = wasmtime::Linker::new(engine);
    linker.func_wrap(
        "almide",
        "println",
        |mut caller: wasmtime::Caller<'_, Host>, ptr: i32, len: i32| -> wasmtime::Result<()> {
            append_line(&mut caller, false, ptr, len)
        },
    )?;
    linker.func_wrap(
        "almide",
        "eprintln",
        |mut caller: wasmtime::Caller<'_, Host>, ptr: i32, len: i32| -> wasmtime::Result<()> {
            append_line(&mut caller, true, ptr, len)
        },
    )?;
    fn exit_host(caller: wasmtime::Caller<'_, Host>, code: i32) -> wasmtime::Result<()> {
        *caller.data().exit.lock().expect("test harness invariant") = Some(code);
        Err(wasmtime::Error::msg("almide.exit"))
    }
    linker.func_wrap("almide", "exit", exit_host)?;
    crate::host_process::link_spawn_import(&mut linker)?;
    linker.func_wrap(
        "almide",
        "fs_call",
        |mut caller: wasmtime::Caller<'_, Host>,
         op: i32,
         a_ptr: i32,
         a_len: i32,
         b_ptr: i32,
         b_len: i32|
         -> wasmtime::Result<i64> {
            op_allowed(caller.data(), op)?;
            release_held(caller.data());
            if op == crate::host_serve::OP_SERVE_RUN {
                return serve_contained(&mut caller, a_len);
            }
            if op == OP_EXIT_MARK {
                caller.data().contain.lock().expect("contain").exit_marked = true;
                return Ok(0);
            }
            if op == fan::OP_FAN_PAR {
                return fan::serve(&mut caller, (a_ptr, a_len), (b_ptr, b_len));
            }
            if op == 35 {
                let n = i64::from(a_len).max(0) as usize;
                let got = caller.data().stdin.lock().expect("stdin").take(n);
                let len = got.len();
                *caller.data().fs_buf.lock().expect("fs buf") = got;
                return Ok((len as i64) & 0xFFFF_FFFF);
            }
            if op == 36 {
                let ms = i64::from(a_len).max(0) as u64;
                std::thread::sleep(std::time::Duration::from_millis(ms));
                return Ok(0);
            }
            if op == 60 {
                return Ok(monotonic_origin().elapsed().as_nanos() as i64);
            }
            if almide_wasm::host_ops::WAIT_LIMIT.contains(&op) {
                let ns = i64::from(a_ptr as u32) | (i64::from(a_len) << 32);
                let until = (ns != i64::MAX).then(|| monotonic_origin().checked_add(std::time::Duration::from_nanos(ns.max(0) as u64))).flatten();
                if b_ptr != 0 {
                    almide_rt_core::wait_core::almide_rt_wait_set(until);
                    return Ok(0);
                }
                let over = until.is_some_and(|t| std::time::Instant::now() >= t);
                almide_rt_core::wait_core::almide_rt_wait_set(None);
                settle_stdin(over);
                return Ok(i64::from(over));
            }
            if almide_wasm::host_ops::RACE.contains(&op) {
                let took = caller.data().race.lock().expect("race").step(a_ptr, a_len, b_ptr != 0);
                let Some((answer, shown)) = took else { return Err(wasmtime::Error::msg("almide.fs_call: an unknown step of fan.min")) };
                show(caller.data(), shown);
                return Ok(answer);
            }
            if (54..=59).contains(&op) {
                let calls = caller.data().calls.clone();
                let (ret, buf) = crate::http_call_host::by_id(&calls, op, a_len as u32);
                *caller.data().fs_buf.lock().expect("fs buf") = buf;
                return Ok(ret);
            }
            if op == 29 {
                let mut names = vec!["wasm-harness".to_string()];
                names.extend(caller.data().args.iter().cloned());
                let buf = frames(&names);
                let len = buf.len();
                *caller.data().fs_buf.lock().expect("fs buf") = buf;
                return Ok((len as i64) & 0xFFFF_FFFF);
            }
            if op == 117 || op == 118 {
                return Ok(abort_site_op(&caller, op, a_len));
            }
            let mem = guest_memory(&mut caller)?;
            let a = read_guest(&caller, mem, a_ptr, a_len)?;
            let b = read_guest(&caller, mem, b_ptr, b_len)?;
            let a = String::from_utf8_lossy(&a).to_string();
            if op == 34 {
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos() as i64;
                return Ok(now);
            }
            if op == 30 {
                emit_out(caller.data(), &b);
                return Ok(0);
            }
            if op == 73 {
                emit_err_raw(caller.data(), &b);
                return Ok(0);
            }
            if (crate::host_serve::OP_SERVE_BIND..=crate::host_serve::OP_SERVE_REPLY).contains(&op) {
                let (ret, buf) = crate::host_serve::dispatch(&caller.data().serve, caller.data().live_out.as_ref(), op, &a, &b, frames, parse_http_frame);
                if op == crate::host_serve::OP_SERVE_NEXT && !buf.is_empty() {
                    request_handles(caller.data(), Handles::Begin);
                } else if op == crate::host_serve::OP_SERVE_REPLY {
                    request_handles(caller.data(), Handles::End);
                }
                *caller.data().fs_buf.lock().expect("fs buf") = buf;
                return Ok(ret);
            }
            if crate::host_process::is_op(op) {
                let live = caller.data().live_out.clone();
                let flush = move || {
                    if let Some(w) = &live {
                        use std::io::Write as _;
                        let _ = w.lock().expect("live stdout").flush();
                    }
                };
                let procs = caller.data().procs.clone();
                let (ret, buf) = crate::host_process::dispatch(op, &a, &b, &flush, &procs);
                *caller.data().fs_buf.lock().expect("fs buf") = buf;
                return Ok(ret);
            }
            if crate::host_process::is_bytes_op(op) {
                let live = caller.data().live_out.clone();
                let flush = move || {
                    if let Some(w) = &live {
                        use std::io::Write as _;
                        let _ = w.lock().expect("live stdout").flush();
                    }
                };
                let (ret, buf) = crate::host_process::dispatch_bytes(op, &b, &flush);
                *caller.data().fs_buf.lock().expect("fs buf") = buf;
                return Ok(ret);
            }
            if (crate::net_host::OP_FIRST..=crate::net_host::OP_LAST).contains(&op)
                || (crate::net_host::UDP_FIRST..=crate::net_host::UDP_LAST).contains(&op)
            {
                let net = caller.data().net.clone();
                let (ret, buf) = crate::net_host::dispatch(&net, op, &a, &b);
                *caller.data().fs_buf.lock().expect("fs buf") = buf;
                return Ok(ret);
            }
            if (crate::kv_host::OP_FIRST..=crate::kv_host::OP_LAST).contains(&op) {
                let kv = caller.data().kv.clone();
                let (ret, buf) = crate::kv_host::dispatch(&kv, op, &a, &b);
                *caller.data().fs_buf.lock().expect("fs buf") = buf;
                return Ok(ret);
            }
            let (ret, buf) = if op == 53 {
                crate::http_call_host::open(&caller.data().calls.clone(), &a, &b)
            } else {
                crate::host_fs_scope::refuse(op, &a, &b)
                    .unwrap_or_else(|| crate::host_fs_scope::refused_by_call(op, &a, &b, fs_dispatch(op, &a, &b)))
            };
            *caller.data().fs_buf.lock().expect("fs buf") = buf;
            Ok(ret)
        },
    )?;
    linker.func_wrap(
        "almide",
        "host_read",
        |mut caller: wasmtime::Caller<'_, Host>, dst: i32| -> wasmtime::Result<()> {
            let mem = guest_memory(&mut caller)?;
            let buf = caller.data().fs_buf.lock().expect("fs buf").clone();
            mem.write(&mut caller, dst as u32 as usize, &buf)?;
            Ok(())
        },
    )?;
    Ok(linker)
}

fn monotonic_origin() -> std::time::Instant {
    static ORIGIN: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    *ORIGIN.get_or_init(std::time::Instant::now)
}

fn abort_site_op(caller: &wasmtime::Caller<'_, Host>, op: i32, a_len: i32) -> i64 {
    if op == 118 {
        return caller.data().abort_site;
    }
    let par = if caller.data().abort_site >= 0 { None } else { caller.data().par.clone() };
    let child = match par {
        Some(par) => {
            par.release_pool();
            let (engine, module, budget, args, allowed_ops) = par.compiled();
            std::thread::scope(|s| {
                spawn_guest_thread(s, || {
                    let launch =
                        Launch {
                        stdin: StdinSource::Buf(Vec::new()),
                        budget,
                        args,
                        watchdog: None,
                        live: false,
                        abort_site: almide_base::names::test_run_selection::child_site(caller.data().abort_site, i64::from(a_len)),
                        allowed_ops: allowed_ops.clone(),
                    };
                    run_compiled(engine, module, launch)
                })
                .join()
                .unwrap_or_else(|p| std::panic::resume_unwind(p))
            })
        }
        None => Err(anyhow::anyhow!("an abort site cannot start from a fan element or from another abort site")),
    };
    let answer = match child {
        Ok(r) => vec![r.exit.to_string(), r.stdout, r.stderr],
        Err(e) => vec!["-1".to_string(), String::new(), format!("the abort-site child did not start: {e:#}")],
    };
    let buf = frames(&answer);
    let len = buf.len();
    *caller.data().fs_buf.lock().expect("fs buf") = buf;
    (len as i64) & 0xFFFF_FFFF
}

fn serve_contained(caller: &mut wasmtime::Caller<'_, Host>, env: i32) -> wasmtime::Result<i64> {
    const NOT_SERVED: i64 = 1 << 32;
    let mem = guest_memory(caller)?;
    let Some(table) = caller.get_export("__almide_table").and_then(|e| e.into_table()) else {
        return Ok(NOT_SERVED);
    };
    let mut globals = Vec::new();
    for g in 0.. {
        let Some(gl) = caller.get_export(&format!("__almide_g{g}")).and_then(|e| e.into_global()) else {
            break;
        };
        if gl.ty(&*caller).mutability() == wasmtime::Mutability::Var {
            let v = gl.get(&mut *caller);
            globals.push((gl, v));
        }
    }
    let mut slot = [0u8; 4];
    mem.read(&*caller, (env as u32 as usize).saturating_add(almide_layout::PAYLOAD as usize), &mut slot)?;
    let Some(func) = table.get(&mut *caller, u64::from(u32::from_le_bytes(slot))).and_then(|r| r.as_func().flatten().copied()) else {
        return Ok(NOT_SERVED);
    };
    let snapshot = mem.data(&*caller).to_vec();
    let serve = caller.data().serve.clone();
    let mut results = vec![wasmtime::Val::I32(0); func.ty(&*caller).results().len()];
    loop {
        {
            let mut c = caller.data().contain.lock().expect("contain");
            c.active = true;
            c.exit_marked = false;
            c.oom = false;
        }
        let ran = func.call(&mut *caller, &[wasmtime::Val::I32(env)], &mut results);
        if ran.is_err() {
            show_open_arms(caller.data());
        }
        let (held, exit_marked, oom) = {
            let mut c = caller.data().contain.lock().expect("contain");
            c.active = false;
            (c.held.take(), c.exit_marked, c.oom)
        };
        let put_back = |host: &Host, held: Option<(Vec<u8>, bool)>| match held {
            Some((b, true)) => emit_err_line_now(host, &b),
            Some((b, false)) => emit_err_raw_now(host, &b),
            None => {}
        };
        let e = match ran {
            Ok(()) => {
                put_back(caller.data(), held);
                return Ok(step_result(&results));
            }
            Err(e) => e,
        };
        let exit = *caller.data().exit.lock().expect("exit");
        let ended = !exit_marked && !oom && (matches!(exit, Some(1)) || (exit.is_none() && is_unreachable_trap(&e)));
        let text = match &held {
            Some((h, line)) if ended => match h.strip_prefix(b"Error: ").filter(|_| *line) {
                Some(m) => Some(m.to_vec()),
                None => h.starts_with(b"PANIC: ").then(|| h.clone()),
            },
            _ => None,
        };
        let line = text.and_then(|t| crate::host_serve::abort_pending(&serve, &String::from_utf8_lossy(&t)));
        let Some(line) = line else {
            put_back(caller.data(), held);
            return Err(e);
        };
        *caller.data().exit.lock().expect("exit") = None;
        request_handles(caller.data(), Handles::Abort);
        emit_err_line_now(caller.data(), line.as_bytes());
        let data = mem.data_mut(&mut *caller);
        data[..snapshot.len()].copy_from_slice(&snapshot);
        data[snapshot.len()..].fill(0);
        for (g, v) in &globals {
            g.set(&mut *caller, *v)?;
        }
    }
}

fn step_result(results: &[wasmtime::Val]) -> i64 {
    match results.first() {
        Some(wasmtime::Val::I32(h)) => i64::from(*h as u32),
        _ => 0,
    }
}

fn is_unreachable_trap(e: &wasmtime::Error) -> bool {
    matches!(e.downcast_ref::<wasmtime::Trap>(), Some(wasmtime::Trap::UnreachableCodeReached))
}

fn trap_line(e: &wasmtime::Error) -> String {
    match e.downcast_ref::<wasmtime::Trap>() {
        Some(wasmtime::Trap::StackOverflow) => "Error: stack overflow\n".to_string(),
        Some(t) => format!("Error: {t}\n"),
        None => format!("Error: wasm trap: {}\n", e.root_cause()),
    }
}

#[cfg(test)]
mod tests {
    use super::run_wasm;
    use wasm_encoder::{
        CodeSection, ExportKind, ExportSection, Function, FunctionSection, Instruction,
        MemArg, MemorySection, MemoryType, Module, TypeSection,
    };

    fn module(body: &[Instruction<'_>]) -> Vec<u8> {
        let mut types = TypeSection::new();
        types.ty().function([], []);
        let mut funcs = FunctionSection::new();
        funcs.function(0);
        let mut mems = MemorySection::new();
        mems.memory(MemoryType {
            minimum: 1,
            maximum: None,
            memory64: false,
            shared: false,
            page_size_log2: None,
        });
        let mut exports = ExportSection::new();
        exports.export("memory", ExportKind::Memory, 0);
        exports.export("main", ExportKind::Func, 0);
        let mut code = CodeSection::new();
        let mut f = Function::new([]);
        for op in body {
            f.instruction(op);
        }
        f.instruction(&Instruction::End);
        code.function(&f);
        let mut m = Module::new();
        m.section(&types).section(&funcs).section(&mems).section(&exports).section(&code);
        m.finish()
    }

    #[test]
    fn a_trap_names_itself_on_stderr_and_exits_1() {
        let r = run_wasm(&module(&[Instruction::Unreachable])).expect("engine runs the module");
        assert_eq!(r.exit, 1);
        assert_eq!(r.stdout, "");
        assert_eq!(r.stderr, "Error: wasm trap: wasm `unreachable` instruction executed\n");
    }

    #[test]
    fn an_out_of_bounds_access_names_the_memory_trap() {
        let oob = [
            Instruction::I32Const(-1),
            Instruction::I32Load(MemArg { offset: 0, align: 2, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None }),
            Instruction::Drop,
        ];
        let r = run_wasm(&module(&oob)).expect("engine runs the module");
        assert_eq!(r.exit, 1);
        assert_eq!(r.stderr, "Error: wasm trap: out of bounds memory access\n");
    }

    #[test]
    fn stack_exhaustion_is_the_defined_abort() {
        let r = run_wasm(&module(&[Instruction::Call(0)])).expect("engine runs the module");
        assert_eq!(r.exit, 1);
        assert_eq!(r.stdout, "");
        assert_eq!(r.stderr, "Error: stack overflow\n");
    }

    #[test]
    fn a_runaway_program_is_interrupted_by_the_watchdog() {
        let watchdog = Some(std::time::Duration::from_millis(200));
        let shapes: [(&str, &[Instruction<'_>]); 2] = [
            ("loop", &[Instruction::Loop(wasm_encoder::BlockType::Empty), Instruction::Br(0), Instruction::End]),
            ("return_call", &[Instruction::ReturnCall(0)]),
        ];
        for (name, body) in shapes {
            let started = std::time::Instant::now();
            let r = super::run_wasm_src(&module(body), super::StdinSource::Buf(Vec::new()), None, &[], watchdog, false)
                .expect("engine runs the module");
            assert_eq!(r.exit, 1, "{name}: a runaway must abort");
            assert_eq!(r.stderr, "Error: wasm trap: interrupt\n", "{name}");
            assert!(started.elapsed() < std::time::Duration::from_secs(20), "{name}: stopped late");
        }
    }

    #[test]
    fn a_clean_return_stays_silent() {
        let r = run_wasm(&module(&[Instruction::Nop])).expect("engine runs the module");
        assert_eq!(r.exit, 0);
        assert_eq!(r.stderr, "");
    }

    fn calling(name: &str, data: &[u8], export_memory: bool, body: &[Instruction<'_>]) -> Vec<u8> {
        use wasm_encoder::{ConstExpr, DataSection, EntityType, ImportSection, ValType};
        let mut types = TypeSection::new();
        types.ty().function([], []);
        if name == "fs_call" {
            types.ty().function([ValType::I32; 5], [ValType::I64]);
        } else {
            types.ty().function([ValType::I32; 2], []);
        }
        let mut imports = ImportSection::new();
        imports.import("almide", name, EntityType::Function(1));
        let mut funcs = FunctionSection::new();
        funcs.function(0);
        let mut mems = MemorySection::new();
        mems.memory(MemoryType { minimum: 1, maximum: None, memory64: false, shared: false, page_size_log2: None });
        let mut exports = ExportSection::new();
        if export_memory {
            exports.export("memory", ExportKind::Memory, 0);
        }
        exports.export("main", ExportKind::Func, 1);
        let mut code = CodeSection::new();
        let mut f = Function::new([]);
        for op in body {
            f.instruction(op);
        }
        f.instruction(&Instruction::End);
        code.function(&f);
        let mut datas = DataSection::new();
        datas.active(0, &ConstExpr::i32_const(16), data.iter().copied());
        let mut m = Module::new();
        m.section(&types).section(&imports).section(&funcs).section(&mems).section(&exports).section(&code).section(&datas);
        m.finish()
    }

    fn call0(args: &[i32], drop_result: bool) -> Vec<Instruction<'static>> {
        let mut body: Vec<Instruction<'static>> = args.iter().map(|&a| Instruction::I32Const(a)).collect();
        body.push(Instruction::Call(0));
        if drop_result {
            body.push(Instruction::Drop);
        }
        body
    }

    #[test]
    fn a_byte_write_reaches_stdout_byte_for_byte() {
        let bytes = [0xFF, 0x00, 0x80, 0x89, b'P', b'N', b'G', 0xFF, 0xFE, b'\n'];
        let body = call0(&[30, 0, 0, 16, bytes.len() as i32], true);
        let r = run_wasm(&calling("fs_call", &bytes, true, &body)).expect("engine runs the module");
        assert_eq!(r.exit, 0, "stderr: {}", r.stderr);
        assert_eq!(r.stdout_bytes, bytes);
        let body = call0(&[73, 0, 0, 16, bytes.len() as i32], true);
        let r = run_wasm(&calling("fs_call", &bytes, true, &body)).expect("engine runs the module");
        assert_eq!(r.stderr_bytes, bytes);
    }

    #[test]
    fn a_forged_span_traps_instead_of_panicking_the_host() {
        let oob = "Error: wasm trap: out of bounds memory access\n";
        let page = 65536;
        let cases: [(&str, Vec<Instruction<'static>>); 6] = [
            ("println", call0(&[page - 2, 100], false)),
            ("println", call0(&[0, -1], false)),
            ("eprintln", call0(&[-16, 4], false)),
            ("fs_call", call0(&[30, -1, 8, 0, 0], true)),
            ("fs_call", call0(&[30, 0, 0, 16, -1], true)),
            ("fs_call", call0(&[1, 0, i32::MAX, 0, 0], true)),
        ];
        for (name, body) in cases {
            let r = run_wasm(&calling(name, b"x", true, &body)).expect("engine runs the module");
            assert_eq!((r.exit, r.stderr.as_str()), (1, oob), "{name} {body:?}");
        }
    }

    fn computed_op_30(len: i32) -> Vec<Instruction<'static>> {
        vec![
            Instruction::I32Const(29),
            Instruction::I32Const(1),
            Instruction::I32Add,
            Instruction::I32Const(0),
            Instruction::I32Const(0),
            Instruction::I32Const(16),
            Instruction::I32Const(len),
            Instruction::Call(0),
            Instruction::Drop,
        ]
    }

    #[test]
    fn an_op_outside_the_modules_set_traps() {
        let mut body = call0(&[73, 0, 0, 16, 1], true);
        body.extend(computed_op_30(1));
        let r = run_wasm(&calling("fs_call", b"x", true, &body)).expect("engine runs the module");
        assert_eq!(r.exit, 1, "stdout: {:?} stderr: {:?}", r.stdout, r.stderr);
        assert_eq!(r.stdout, "", "the refused op wrote");
        assert!(r.stderr.starts_with('x'), "the allowed op 73 ran first: {:?}", r.stderr);
        assert!(r.stderr.contains("almide.fs_call: op 30 is not one this module was built with"), "{:?}", r.stderr);
    }

    #[test]
    fn a_module_whose_op_is_not_a_constant_fails_closed() {
        let r = run_wasm(&calling("fs_call", b"x", true, &computed_op_30(1))).expect("engine runs the module");
        assert_eq!(r.exit, 1, "stdout: {:?} stderr: {:?}", r.stdout, r.stderr);
        assert_eq!(r.stdout, "", "a computed op was served");
        assert!(r.stderr.contains("almide.fs_call: op 30 is not one this module was built with"), "{:?}", r.stderr);
    }

    #[test]
    fn a_host_op_without_an_exported_memory_is_an_error_not_a_panic() {
        let r = run_wasm(&calling("println", b"x", false, &call0(&[16, 1], false))).expect("engine runs the module");
        assert_eq!(r.exit, 1);
        assert_eq!(r.stderr, "Error: wasm trap: the module exports no memory\n");
    }
}
