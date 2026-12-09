// wasmhost_core — the engine that runs a WebAssembly guest for `wasmhost`
// (ADR-0043), shared by native and the embedded wasm host so a run ends the
// same way on both: the same exit codes, trap texts, fuel, deadlines, memory
// limits, preopens and captured streams.
//
// `include!`d verbatim by runtime/rs/src/wasmhost.rs (the native runtime,
// spliced flat into the generated crate) and by
// crates/almide-wasm-run/src/host_wasmhost.rs (the embedded host behind
// `almide run --target wasm`, which serves `wasmhost.run` to a program
// compiled to wasm). almide-rt-core's own library does not compile it: it
// carries no wasmtime, and each includer brings the crates below.
//
// A run is described whole by its operands: the guest's bytes, its
// arguments and environment, its standard streams, the directories it sees
// and its limits. Anything the operands do not name stays closed: a guest
// starts with no environment, no stdin, no directory and no network.
//
// Engines live as long as the process, one per setting of the two ceilings
// that change what is compiled (fuel and the deadline: each costs time in
// every loop, so it is compiled in only for a run that asked for it). A
// guest is compiled once per engine and found again by the SHA-256 of its
// bytes. Each run still starts from nothing: its store, its instance and
// everything the guest is given are its own.
//
// The guest runs on the runtime's threads (wasmtime-wasi's tokio runtime);
// the calling thread waits for its end on a channel.
//
// NOTE: no top-level `use` — the native runtime splices this flat into the
// generated crate.

mod almide_wasmhost {
    use std::collections::HashMap;
    use std::future::Future;
    use std::sync::{mpsc, Arc, LazyLock, Mutex};
    use std::time::{Duration, Instant};

    use sha2::{Digest, Sha256};
    use wasmtime::component::{Component, Linker as ComponentLinker, ResourceTable};
    use wasmtime::{Config, Engine, Error, Linker, Module, Store, StoreLimits, StoreLimitsBuilder, Trap, UpdateDeadline};
    use wasmtime_wasi::p1::WasiP1Ctx;
    use wasmtime_wasi::p2::pipe::{MemoryInputPipe, MemoryOutputPipe};
    use wasmtime_wasi::{FsPerms, I32Exit, WasiCtx, WasiCtxBuilder, WasiCtxView, WasiView};
    use wasmtime_wasi_http::{WasiHttpCtx, WasiHttpCtxView, WasiHttpHooks, WasiHttpView};

    /// How the guest's stdin is given.
    pub enum Input {
        Closed,
        Inherited,
        Given(Vec<u8>),
    }

    /// One directory of this machine the guest sees.
    pub struct Dir {
        pub host: String,
        pub guest: String,
        pub readonly: bool,
    }

    /// Everything one run is given. `capture` 0 hands the guest this
    /// process's stdout and stderr; above 0 each is kept in memory, up to
    /// that many bytes, and returned.
    pub struct Settings {
        pub args: Vec<String>,
        pub env: Vec<(String, String)>,
        pub stdin: Input,
        pub capture: usize,
        pub dirs: Vec<Dir>,
        pub memory_bytes: usize,
        pub fuel: u64,
        pub timeout_ms: u64,
    }

    impl Settings {
        /// The settings from a run's operands as `wasmhost.run` passes them
        /// on every target: stdin given wins over stdin inherited, and a
        /// negative capture or limit is no ceiling.
        #[allow(clippy::too_many_arguments)]
        pub fn from_operands(
            args: Vec<String>,
            env: Vec<(String, String)>,
            inherit_stdin: bool,
            given_stdin: bool,
            stdin: Vec<u8>,
            capture: i64,
            dirs: Vec<Dir>,
            memory_bytes: i64,
            fuel: i64,
            timeout_ms: i64,
        ) -> Settings {
            let stdin = if given_stdin {
                Input::Given(stdin)
            } else if inherit_stdin {
                Input::Inherited
            } else {
                Input::Closed
            };
            Settings {
                args,
                env,
                stdin,
                capture: usize::try_from(capture.max(0)).unwrap_or(usize::MAX),
                dirs,
                memory_bytes: usize::try_from(memory_bytes.max(0)).unwrap_or(usize::MAX),
                fuel: fuel.max(0).unsigned_abs(),
                timeout_ms: timeout_ms.max(0).unsigned_abs(),
            }
        }
    }

    /// Each directory a guest is to see judged by `admit` (the path, and
    /// whether the guest may write there), before the guest is compiled: a
    /// read-only directory needs the read scope, a read-write one the write
    /// scope too. The first refusal ends the run before it starts.
    pub fn judge_dirs(dirs: &[Dir], admit: &dyn Fn(&str, bool) -> Result<(), String>) -> Result<(), String> {
        for dir in dirs {
            admit(&dir.host, !dir.readonly)?;
        }
        Ok(())
    }

    /// How a run that started ended.
    pub enum Ended {
        Exited(i64),
        PastDeadline,
        OutOfFuel,
        Trapped(String),
    }

    impl Ended {
        /// The end as `wasmhost.run` reads it on every target: (kind, exit
        /// code, trap text), kind 0 an exit, 1 the deadline, 2 the fuel, 3 a
        /// trap.
        pub fn parts(self) -> (i64, i64, String) {
            match self {
                Ended::Exited(code) => (0, code, String::new()),
                Ended::PastDeadline => (1, 0, String::new()),
                Ended::OutOfFuel => (2, 0, String::new()),
                Ended::Trapped(text) => (3, 0, text),
            }
        }
    }

    pub struct Outcome {
        pub ended: Ended,
        pub stdout: Vec<u8>,
        pub stderr: Vec<u8>,
    }

    /// The ceilings that change what is compiled: fuel, and the deadline.
    #[derive(Clone, Copy, PartialEq, Eq, Hash)]
    struct Ceilings {
        fuel: bool,
        epoch: bool,
    }

    /// The component model's async ABI is always on: a core module or a
    /// WASI 0.2 component ignores it, and a WASI 0.3 component cannot load
    /// without it.
    fn engine_config(ceilings: Ceilings) -> Config {
        let mut config = Config::new();
        config.consume_fuel(ceilings.fuel);
        config.epoch_interruption(ceilings.epoch);
        config.wasm_component_model(true);
        config.wasm_component_model_async(true);
        config.wasm_component_model_more_async_builtins(true);
        config.concurrency_support(true);
        config
    }

    /// How often the epoch of an engine whose runs have deadlines advances:
    /// a computing guest is stopped at most this much after its deadline.
    const TICK: Duration = Duration::from_millis(10);

    fn shared_engine(ceilings: Ceilings) -> Result<Engine, String> {
        static ENGINES: LazyLock<Mutex<HashMap<Ceilings, Engine>>> = LazyLock::new(Default::default);
        let mut engines = ENGINES.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(engine) = engines.get(&ceilings) {
            return Ok(engine.clone());
        }
        let engine = Engine::new(&engine_config(ceilings)).map_err(|error| format!("wasmhost.run: engine setup failed: {error}"))?;
        if ceilings.epoch {
            tick(&engine);
        }
        engines.insert(ceilings, engine.clone());
        Ok(engine)
    }

    /// One thread that advances the engine's epoch every `TICK` for as long
    /// as the engine lives.
    fn tick(engine: &Engine) {
        let ticking = engine.weak();
        std::thread::spawn(move || loop {
            std::thread::sleep(TICK);
            match ticking.upgrade() {
                Some(engine) => engine.increment_epoch(),
                None => return,
            }
        });
    }

    /// A few kinds of guest at most are run by one process; the cache is
    /// emptied before it holds more than this many.
    const KEPT: usize = 32;

    type Cache<C> = LazyLock<Mutex<HashMap<(Ceilings, [u8; 32]), C>>>;

    fn compiled<C: Clone>(cache: &Cache<C>, ceilings: Ceilings, bytes: &[u8], compile: impl FnOnce() -> Result<C, String>) -> Result<C, String> {
        let key = (ceilings, Sha256::digest(bytes).into());
        if let Some(code) = cache.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).get(&key) {
            return Ok(code.clone());
        }
        // Compiled outside the lock: two runs that start together may both
        // compile, and the second keeps its own.
        let code = compile()?;
        let mut cache = cache.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if cache.len() >= KEPT {
            cache.clear();
        }
        cache.insert(key, code.clone());
        Ok(code)
    }

    /// Whether `bytes` is a component rather than a core module: the layer
    /// field of the preamble (bytes 6 and 7) is 1 for a component.
    fn is_component(bytes: &[u8]) -> bool {
        bytes.len() >= 8 && bytes[0..4] == *b"\0asm" && bytes[6] == 1 && bytes[7] == 0
    }

    /// The deadline, kept two ways. A computing guest is stopped at its next
    /// loop or call once the epoch has passed the due time (`prepare`); a
    /// waiting guest runs no code for a trap to reach, so `hold` ends the
    /// wait itself by dropping the run.
    #[derive(Clone, Copy)]
    struct Deadline {
        due: Option<Instant>,
    }

    impl Deadline {
        fn arm(timeout_ms: u64) -> Deadline {
            Deadline { due: (timeout_ms > 0).then(|| Instant::now() + Duration::from_millis(timeout_ms)) }
        }

        async fn hold<T>(self, run: impl Future<Output = Result<T, Error>>) -> Result<T, Error> {
            let Some(due) = self.due else { return run.await };
            match tokio::time::timeout_at(due.into(), run).await {
                Ok(ended) => ended,
                Err(_) => Err(Error::new(Trap::Interrupt)),
            }
        }
    }

    fn prepare<T: 'static>(store: &mut Store<T>, settings: &Settings, deadline: Deadline) {
        if settings.fuel > 0 {
            let _ = store.set_fuel(settings.fuel);
        }
        if let Some(due) = deadline.due {
            store.set_epoch_deadline(1);
            store.epoch_deadline_callback(move |_| Ok(if Instant::now() >= due { UpdateDeadline::Interrupt } else { UpdateDeadline::Continue(1) }));
        }
    }

    fn store_limits(settings: &Settings) -> StoreLimits {
        let builder = StoreLimitsBuilder::new();
        if settings.memory_bytes > 0 { builder.memory_size(settings.memory_bytes).build() } else { builder.build() }
    }

    /// What the guest writes, when it is kept.
    struct Capture {
        out: MemoryOutputPipe,
        err: MemoryOutputPipe,
    }

    /// The guest's whole view of the host, built from the settings and
    /// nothing else.
    fn wasi_builder(settings: &Settings, capture: Option<&Capture>) -> Result<WasiCtxBuilder, String> {
        let mut wasi = WasiCtxBuilder::new();
        wasi.args(&settings.args);
        for (name, value) in &settings.env {
            wasi.env(name, value);
        }
        match &settings.stdin {
            Input::Closed => {}
            Input::Inherited => {
                wasi.inherit_stdin();
            }
            Input::Given(bytes) => {
                wasi.stdin(MemoryInputPipe::new(bytes.clone()));
            }
        }
        match capture {
            Some(capture) => {
                wasi.stdout(capture.out.clone());
                wasi.stderr(capture.err.clone());
            }
            None => {
                wasi.inherit_stdout().inherit_stderr();
            }
        }
        for dir in &settings.dirs {
            let perms = if dir.readonly { FsPerms::ReadOnly } else { FsPerms::ReadWrite };
            wasi.preopened_dir(&dir.host, &dir.guest, perms).map_err(|error| format!("wasmhost.run: cannot open the directory {}: {error}", dir.host))?;
        }
        Ok(wasi)
    }

    struct ModuleCtx {
        wasi: WasiP1Ctx,
        limits: StoreLimits,
    }

    struct ComponentCtx {
        wasi: WasiCtx,
        table: ResourceTable,
        limits: StoreLimits,
        http: WasiHttpCtx,
        outgoing: Outgoing,
    }

    impl WasiView for ComponentCtx {
        fn ctx(&mut self) -> WasiCtxView<'_> {
            WasiCtxView { ctx: &mut self.wasi, table: &mut self.table }
        }
    }

    impl WasiHttpView for ComponentCtx {
        fn http(&mut self) -> WasiHttpCtxView<'_> {
            WasiHttpCtxView { ctx: &mut self.http, table: &mut self.table, hooks: &mut self.outgoing }
        }
    }

    /// The guest's outgoing `wasi:http` requests. With no policy given,
    /// every one is refused.
    struct Outgoing;

    type Sent = Result<(http::Response<wasmtime_wasi_http::WasiBody>, Box<dyn Future<Output = Result<(), wasmtime_wasi_http::Error>> + Send>), wasmtime_wasi_http::Error>;

    impl WasiHttpHooks for Outgoing {
        fn send_request(
            &mut self,
            _request: http::Request<wasmtime_wasi_http::WasiBody>,
            _options: Option<wasmtime_wasi_http::RequestOptions>,
            _fut: Box<dyn Future<Output = Result<(), wasmtime_wasi_http::Error>> + Send>,
        ) -> Box<dyn Future<Output = Sent> + Send> {
            Box::new(async { Err(wasmtime_wasi_http::Error::HttpRequestDenied) })
        }
    }

    /// How a run that reached its entry point ended, or why it did not.
    type Reached = Result<Result<(), Error>, String>;

    /// A core module: WASI preview 1, entered at `_start`.
    async fn run_module(engine: Engine, module: Module, wasi: WasiP1Ctx, limits: StoreLimits, settings: Arc<Settings>, deadline: Deadline) -> Reached {
        let mut store = Store::new(&engine, ModuleCtx { wasi, limits });
        store.limiter(|ctx| &mut ctx.limits);
        prepare(&mut store, &settings, deadline);
        let mut linker: Linker<ModuleCtx> = Linker::new(&engine);
        wasmtime_wasi::p1::add_to_linker_async(&mut linker, |ctx| &mut ctx.wasi).map_err(|error| format!("wasmhost.run: linker setup failed: {error}"))?;
        let instance = linker.instantiate_async(&mut store, &module).await.map_err(|error| format!("wasmhost.run: cannot instantiate: {error:#}"))?;
        let start = instance
            .get_typed_func::<(), ()>(&mut store, "_start")
            .map_err(|_| "wasmhost.run: the module exports no `_start`; a guest is a WASI command".to_string())?;
        Ok(deadline.hold(start.call_async(&mut store, ())).await)
    }

    /// Whether a component imports the WASI 0.3 interfaces (else 0.2).
    fn imports_p3(engine: &Engine, component: &Component) -> bool {
        component.component_type().imports(engine).any(|(name, _)| name.starts_with("wasi:") && name.contains("@0.3"))
    }

    fn component_linker(engine: &Engine, p3: bool) -> Result<ComponentLinker<ComponentCtx>, String> {
        let setup = |error: Error| format!("wasmhost.run: linker setup failed: {error}");
        let mut linker: ComponentLinker<ComponentCtx> = ComponentLinker::new(engine);
        if p3 {
            wasmtime_wasi::p3::add_to_linker(&mut linker).map_err(setup)?;
            wasmtime_wasi_http::p3::add_to_linker(&mut linker).map_err(setup)?;
        } else {
            wasmtime_wasi::p2::add_to_linker_async(&mut linker).map_err(setup)?;
            wasmtime_wasi_http::p2::add_only_http_to_linker_async(&mut linker).map_err(setup)?;
        }
        Ok(linker)
    }

    /// A component: `wasi:cli/run`, through the WASI 0.3 interfaces when it
    /// imports them and the 0.2 ones otherwise. `run` returning its own
    /// error is the component's exit 1, not a trap.
    async fn run_component(engine: Engine, component: Component, ctx: ComponentCtx, settings: Arc<Settings>, deadline: Deadline) -> Reached {
        let p3 = imports_p3(&engine, &component);
        let mut store = Store::new(&engine, ctx);
        store.limiter(|ctx| &mut ctx.limits);
        prepare(&mut store, &settings, deadline);
        let linker = component_linker(&engine, p3)?;
        let not_a_command = |error: Error| format!("wasmhost.run: cannot instantiate: {error:#}");
        let ran: Result<Result<(), ()>, Error> = if p3 {
            use wasmtime_wasi::p3::bindings::Command;
            let command = Command::instantiate_async(&mut store, &component, &linker).await.map_err(not_a_command)?;
            let run = async {
                match store.run_concurrent(async |accessor| command.wasi_cli_run().call_run(accessor).await).await {
                    Ok(inner) => inner,
                    Err(error) => Err(error),
                }
            };
            deadline.hold(run).await
        } else {
            use wasmtime_wasi::p2::bindings::Command;
            let command = Command::instantiate_async(&mut store, &component, &linker).await.map_err(not_a_command)?;
            deadline.hold(command.wasi_cli_run().call_run(&mut store)).await
        };
        Ok(match ran {
            Ok(Ok(())) => Ok(()),
            Ok(Err(())) => Err(Error::new(I32Exit(1))),
            Err(error) => Err(error),
        })
    }

    fn ended(result: Result<(), Error>) -> Ended {
        let Err(error) = result else { return Ended::Exited(0) };
        // proc_exit arrives as an error but is an ordinary exit.
        if let Some(exit) = error.downcast_ref::<I32Exit>() {
            return Ended::Exited(i64::from(exit.0));
        }
        match error.downcast_ref::<Trap>() {
            Some(Trap::Interrupt) => Ended::PastDeadline,
            Some(Trap::OutOfFuel) => Ended::OutOfFuel,
            _ => Ended::Trapped(format!("{error:#}")),
        }
    }

    /// What the run's task sends back to the calling thread.
    enum Message {
        Done(Reached),
    }

    /// Runs `bytes` to its end under `settings`. `Err` is a run that could
    /// not start: bytes that are not a guest, a directory that cannot be
    /// opened, a guest that is not a WASI command.
    pub fn run(bytes: &[u8], settings: Settings) -> Result<Outcome, String> {
        let ceilings = Ceilings { fuel: settings.fuel > 0, epoch: settings.timeout_ms > 0 };
        let engine = shared_engine(ceilings)?;
        let capture = (settings.capture > 0).then(|| Capture { out: MemoryOutputPipe::new(settings.capture), err: MemoryOutputPipe::new(settings.capture) });
        let mut wasi = wasi_builder(&settings, capture.as_ref())?;
        let limits = store_limits(&settings);
        let settings = Arc::new(settings);
        let (tx, rx) = mpsc::channel::<Message>();
        let deadline = Deadline::arm(settings.timeout_ms);
        // Held until the run ends: dropping it would stop the run.
        let _task = if is_component(bytes) {
            static COMPONENTS: Cache<Component> = LazyLock::new(Default::default);
            let component = compiled(&COMPONENTS, ceilings, bytes, || Component::from_binary(&engine, bytes).map_err(|error| format!("wasmhost.run: not a runnable component: {error}")))?;
            let ctx = ComponentCtx { wasi: wasi.build(), table: ResourceTable::new(), limits, http: WasiHttpCtx::new(), outgoing: Outgoing };
            wasmtime_wasi::runtime::spawn(async move {
                let _ = tx.send(Message::Done(run_component(engine, component, ctx, settings, deadline).await));
            })
        } else {
            static MODULES: Cache<Module> = LazyLock::new(Default::default);
            let module = compiled(&MODULES, ceilings, bytes, || Module::from_binary(&engine, bytes).map_err(|error| format!("wasmhost.run: not a runnable module: {error}")))?;
            let wasi = wasi.build_p1();
            wasmtime_wasi::runtime::spawn(async move {
                let _ = tx.send(Message::Done(run_module(engine, module, wasi, limits, settings, deadline).await));
            })
        };
        let reached = loop {
            match rx.recv() {
                Ok(Message::Done(reached)) => break reached,
                Err(_) => break Err("wasmhost.run: the run stopped without an outcome".to_string()),
            }
        };
        let ended = ended(reached?);
        let (stdout, stderr) = match capture {
            Some(capture) => (capture.out.contents().to_vec(), capture.err.contents().to_vec()),
            None => (Vec::new(), Vec::new()),
        };
        Ok(Outcome { ended, stdout, stderr })
    }
}
