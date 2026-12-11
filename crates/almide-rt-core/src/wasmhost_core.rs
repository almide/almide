// wasmhost_core — the engine that runs a WebAssembly guest for `wasmhost`
// (ADR-0043), shared by native and the embedded wasm host so a run ends the
// same way on both: the same exit codes, trap texts, fuel, deadlines, memory
// limits, preopens and captured streams.
//
// `include!`d verbatim by runtime/rs/src/wasmhost.rs (the native runtime,
// spliced flat into the generated crate, which brings the crates below), and
// compiled as almide-rt-core's `wasmhost_core` module under its `wasmhost`
// feature for crates/almide-wasm-run/src/host_wasmhost.rs (the embedded host
// behind `almide run --target wasm`, which serves `wasmhost.run` to a program
// compiled to wasm).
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
// bytes, across programs too when the run names a directory to keep compiled
// code in (wasmhost_code_core.rs). Each run still starts from nothing: its store, its instance and
// everything the guest is given are its own.
//
// The guest runs on the runtime's threads (wasmtime-wasi's tokio runtime);
// the calling thread waits for its end on a channel. A policy's hooks are
// asked on that same channel and answered on the calling thread, one at a
// time, while the guest's call waits: a hook never crosses a thread, and it
// may start a run of its own, since the calling thread is outside the
// runtime's scheduler when it answers.
//
// What a policy decides (#5136):
// - a socket use: the use and the address, allowed or not. Listening is
//   asked like any other use. A bind may be made at another address than the
//   guest asked for, and the guest is told its own (wasmhost_bind_core.rs).
// - a name lookup: refused, or the addresses the guest is told. The policy
//   finds them itself, so a name is never looked up behind its back.
// - an outgoing wasi:http request: refused; failed as a name that does not
//   resolve or with a message; asked again with the body read whole; sent to
//   addresses the policy gives, with the headers it gives, never to the name
//   in the URL (the name is used for TLS only); or answered by the policy
//   itself. A request sent is reported back once its response has arrived,
//   with the whole body when the policy asked to keep it. Values the policy
//   names are replaced in all the response carries before either the policy or
//   the guest sees it (wasmhost_replace_core.rs).
//
// NOTE: no top-level `use` — the native runtime splices this flat into the
// generated crate.

pub(crate) mod almide_wasmhost {
    use std::collections::{HashMap, VecDeque};
    use std::future::Future;
    use std::net::{IpAddr, SocketAddr};
    use std::pin::Pin;
    use std::sync::{mpsc, Arc, LazyLock, Mutex};
    use std::task::{ready, Context, Poll};
    use std::time::{Duration, Instant};

    use http_body_util::BodyExt;
    use hyper::body::{Body, Bytes, Frame, SizeHint};
    use sha2::{Digest, Sha256};
    use wasmtime::component::{Accessor, Component, HasData, Linker as ComponentLinker, Resource, ResourceTable};
    use wasmtime::{Config, Engine, Error, Linker, Module, Store, StoreLimits, StoreLimitsBuilder, Trap, UpdateDeadline};
    use wasmtime_wasi::p1::WasiP1Ctx;
    use wasmtime_wasi::p2::pipe::{MemoryInputPipe, MemoryOutputPipe};
    use wasmtime_wasi::sockets::{SocketAddrUse, WasiSockets, WasiSocketsCtxView, WasiSocketsView};
    use wasmtime_wasi::{FsPerms, I32Exit, WasiCtx, WasiCtxBuilder, WasiCtxView, WasiView};
    use wasmtime_wasi_http::{RequestOptions, WasiBody, WasiHttpCtx, WasiHttpCtxView, WasiHttpHooks, WasiHttpView};

    type HttpError = wasmtime_wasi_http::Error;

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
        /// Where the guest's compiled code is kept between programs.
        pub keep: Option<Keep>,
    }

    /// A run's operands as `wasmhost.run` passes them on every target.
    pub struct Operands {
        pub args: Vec<String>,
        pub env: Vec<(String, String)>,
        pub inherit_stdin: bool,
        pub given_stdin: bool,
        pub stdin: Vec<u8>,
        pub capture: i64,
        pub dirs: Vec<Dir>,
        pub memory_bytes: i64,
        pub fuel: i64,
        pub timeout_ms: i64,
        /// The directory compiled code is kept in (empty: none), and whether
        /// code is only loaded from it.
        pub compiled_dir: String,
        pub compiled_readonly: bool,
    }

    impl Settings {
        /// The settings from a run's operands: stdin given wins over stdin
        /// inherited, and a negative capture or limit is no ceiling.
        pub fn from_operands(operands: Operands) -> Settings {
            let Operands { args, env, inherit_stdin, given_stdin, stdin, capture, dirs, memory_bytes, fuel, timeout_ms, compiled_dir, compiled_readonly } = operands;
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
                keep: (!compiled_dir.is_empty()).then_some(Keep { dir: compiled_dir, readonly: compiled_readonly }),
            }
        }
    }

    /// How a run that started ended.
    pub enum Ended {
        Exited(i64),
        PastDeadline,
        OutOfFuel,
        Trapped(String),
        /// Not run: every instance a prepared guest may have was in use.
        PoolFull,
    }

    impl Ended {
        /// The end as `wasmhost.run` reads it on every target: (kind, exit
        /// code, trap text), kind 0 an exit, 1 the deadline, 2 the fuel, 3 a
        /// trap, 4 a prepared guest with no instance free.
        pub fn parts(self) -> (i64, i64, String) {
            match self {
                Ended::Exited(code) => (0, code, String::new()),
                Ended::PastDeadline => (1, 0, String::new()),
                Ended::OutOfFuel => (2, 0, String::new()),
                Ended::Trapped(text) => (3, 0, text),
                Ended::PoolFull => (4, 0, String::new()),
            }
        }
    }

    pub struct Outcome {
        pub ended: Ended,
        pub stdout: Vec<u8>,
        pub stderr: Vec<u8>,
    }

    /// An outgoing request as the policy sees it.
    pub struct Head {
        pub method: String,
        pub scheme: String,
        pub host: String,
        pub port: u16,
        pub path: String,
        pub query: String,
        pub headers: Vec<(String, String)>,
    }

    /// The request's body, as far as the policy has seen it.
    pub enum Seen {
        NotRead,
        Read(Vec<u8>),
        TooLarge,
    }

    /// What the policy decides about one outgoing request.
    pub enum Reply {
        Refuse,
        NameNotFound,
        Fail(String),
        ReadBody(usize),
        Forward { addresses: Vec<IpAddr>, headers: Vec<(String, String)>, keep: bool, replace: Replacements },
        Answer { status: u16, headers: Vec<(String, String)>, body: Vec<u8> },
    }

    /// What became of a request the policy sent on.
    pub enum Sent {
        Received { address: IpAddr, status: u16, headers: Vec<(String, String)>, body: Option<Vec<u8>> },
        NotSent(String),
    }

    /// A program's decisions about what a guest may reach. Every method is
    /// called on the thread that started the run.
    pub trait Policy {
        /// Whether the guest may have sockets at all; each use is asked.
        fn sockets(&self) -> bool;
        /// Whether the guest may look names up at all; each name is asked.
        fn lookups(&self) -> bool;
        /// Only a bind the guest itself asks for can be moved.
        fn socket(&self, used: &str, address: IpAddr, port: u16) -> SocketReply;
        /// `None` refuses the name; otherwise the addresses the guest is told.
        fn lookup(&self, name: &str) -> Option<Vec<IpAddr>>;
        fn request(&self, head: &Head, body: &Seen) -> Reply;
        fn sent(&self, head: &Head, body: &Seen, sent: &Sent);
    }

    /// One question for the policy, asked from the guest's side.
    pub enum Call {
        Socket(&'static str, SocketAddr),
        Lookup(String),
        Request(Arc<Head>, Arc<Seen>),
        Sent(Arc<Head>, Arc<Seen>, Sent),
    }

    /// The policy's answer.
    pub enum Answer {
        Socket(SocketReply),
        Addresses(Option<Vec<IpAddr>>),
        Reply(Reply),
        Noted,
    }

    /// What the run sends back to the calling thread.
    enum Message {
        Ask(Call, tokio::sync::oneshot::Sender<Answer>),
        Done(Reached),
    }

    /// The guest's side of the channel to the policy: to the thread that
    /// waits for a run on the runtime's threads, or, for a prepared guest, to
    /// the thread that runs it.
    #[derive(Clone)]
    enum Asker {
        Waiting(mpsc::Sender<Message>),
        Running(tokio::sync::mpsc::UnboundedSender<Message>),
    }

    impl Asker {
        /// Puts the question to the calling thread; the answer arrives on
        /// the receiver. A run whose calling thread has gone gets no answer.
        fn ask(&self, call: Call) -> tokio::sync::oneshot::Receiver<Answer> {
            let (tx, rx) = tokio::sync::oneshot::channel();
            let asked = Message::Ask(call, tx);
            let _ = match self {
                Asker::Waiting(to) => to.send(asked).is_ok(),
                Asker::Running(to) => to.send(asked).is_ok(),
            };
            rx
        }
    }

    /// What an engine is made for: the ceilings that change what is compiled
    /// (fuel, and the deadline), and whether its instances are a pool's
    /// (wasmhost_prepared_core.rs).
    #[derive(Clone, Copy, PartialEq, Eq, Hash)]
    struct Ceilings {
        fuel: bool,
        epoch: bool,
        pooled: bool,
    }

    impl Ceilings {
        fn of(settings: &Settings, pooled: bool) -> Ceilings {
            Ceilings { fuel: settings.fuel > 0, epoch: settings.timeout_ms > 0, pooled }
        }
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
        if ceilings.pooled {
            pool(&mut config);
        }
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

    include!("wasmhost_code_core.rs");
    include!("wasmhost_prepared_core.rs");
    include!("wasmhost_code_sys.rs");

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

    /// The name a socket use is given to the policy, as wasmtime spells it.
    fn use_name(used: SocketAddrUse) -> &'static str {
        match used {
            SocketAddrUse::TcpBind => "TcpBind",
            SocketAddrUse::TcpListen => "TcpListen",
            SocketAddrUse::TcpAccept => "TcpAccept",
            SocketAddrUse::TcpConnect => "TcpConnect",
            SocketAddrUse::UdpBind => "UdpBind",
            SocketAddrUse::UdpSend => "UdpSend",
            SocketAddrUse::UdpReceive => "UdpReceive",
        }
    }

    /// The guest's whole view of the host, built from the settings and its
    /// stdin and nothing else.
    fn wasi_builder(settings: &Settings, stdin: Input, capture: Option<&Capture>, binds: Option<&Arc<Binds>>, lookups: bool) -> Result<WasiCtxBuilder, String> {
        let mut wasi = WasiCtxBuilder::new();
        wasi.args(&settings.args);
        for (name, value) in &settings.env {
            wasi.env(name, value);
        }
        match stdin {
            Input::Closed => {}
            Input::Inherited => {
                wasi.inherit_stdin();
            }
            Input::Given(bytes) => {
                wasi.stdin(MemoryInputPipe::new(bytes));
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
        if let Some(binds) = binds {
            let binds = binds.clone();
            wasi.allow_tcp(true).allow_udp(true);
            wasi.socket_addr_check(move |addr, used| binds.check(use_name(used), addr));
        }
        wasi.allow_ip_name_lookup(lookups);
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
        /// The guest's binds, when the policy lets it have sockets.
        binds: Option<Arc<Binds>>,
        /// The addresses each open WASI 0.2 lookup has still to hand out.
        answers: HashMap<u32, VecDeque<IpAddr>>,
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

    include!("wasmhost_bind_core.rs");
    include!("wasmhost_replace_core.rs");
    include!("wasmhost_net_core.rs");
    include!("wasmhost_frame_core.rs");
    include!("wasmhost_serve_core.rs");

    // The HTTPS offer and crypto provider the `http` client uses, so a
    // guest's outgoing TLS is the same handshake (rustls's ring provider, the
    // table's groups, X25519MLKEM768 first). Inlined at embed time like every
    // runtime `include!`; nested here so the module carries it whole (the
    // native floor's runtime index reads a module's own names, not a sibling's).
    #[cfg(not(target_arch = "wasm32"))]
    mod tls_offer {
        include!("http_kx_core.rs");
    }

    // ── The run ──────────────────────────────────────────────────────────

    /// Why a guest's entry point was not reached.
    enum NotRun {
        /// Every instance of the pool is in use: nothing of the guest ran.
        PoolFull,
        Because(String),
    }

    /// How a run that reached its entry point ended, or why it did not.
    type Reached = Result<Result<(), Error>, NotRun>;

    /// A guest linked to everything it may import, ready to be instantiated.
    enum Linked {
        /// A core module: WASI preview 1, entered at `_start`.
        Module(wasmtime::InstancePre<ModuleCtx>),
        Component(Command),
    }

    /// A component's `wasi:cli/run`, through the WASI 0.3 interfaces when it
    /// imports them and the 0.2 ones otherwise.
    enum Command {
        P2(wasmtime_wasi::p2::bindings::CommandPre<ComponentCtx>),
        P3(wasmtime_wasi::p3::bindings::CommandPre<ComponentCtx>),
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
        guard_lookups(&mut linker, p3).map_err(setup)?;
        guard_binds(&mut linker, p3).map_err(setup)?;
        Ok(linker)
    }

    fn link_guest(engine: &Engine, code: &Code) -> Result<Linked, String> {
        let cannot = |error: Error| format!("wasmhost.run: cannot instantiate: {error:#}");
        match code {
            Code::Module(module) => {
                let mut linker: Linker<ModuleCtx> = Linker::new(engine);
                wasmtime_wasi::p1::add_to_linker_async(&mut linker, |ctx| &mut ctx.wasi).map_err(|error| format!("wasmhost.run: linker setup failed: {error}"))?;
                linker.instantiate_pre(module).map(Linked::Module).map_err(cannot)
            }
            Code::Component(component) => {
                let p3 = imports_p3(engine, component);
                let linked = component_linker(engine, p3)?.instantiate_pre(component).map_err(cannot)?;
                let command = if p3 {
                    wasmtime_wasi::p3::bindings::CommandPre::new(linked).map(Command::P3)
                } else {
                    wasmtime_wasi::p2::bindings::CommandPre::new(linked).map(Command::P2)
                };
                command.map(Linked::Component).map_err(cannot)
            }
        }
    }

    fn not_instantiated(error: Error) -> NotRun {
        if error.downcast_ref::<wasmtime::PoolConcurrencyLimitError>().is_some() {
            NotRun::PoolFull
        } else {
            NotRun::Because(format!("wasmhost.run: cannot instantiate: {error:#}"))
        }
    }

    /// What one run of a guest is given: its view of the host and, for a
    /// component, its network.
    struct Given {
        wasi: WasiCtxBuilder,
        asker: Option<Asker>,
        binds: Option<Arc<Binds>>,
    }

    /// One run of a linked guest, in a store and an instance of its own.
    async fn run_linked(engine: &Engine, linked: &Linked, given: Given, settings: &Settings, deadline: Deadline) -> Reached {
        match linked {
            Linked::Module(pre) => run_module(engine, pre, given, settings, deadline).await,
            Linked::Component(command) => run_component(engine, command, given, settings, deadline).await,
        }
    }

    async fn run_module(engine: &Engine, pre: &wasmtime::InstancePre<ModuleCtx>, mut given: Given, settings: &Settings, deadline: Deadline) -> Reached {
        let mut store = Store::new(engine, ModuleCtx { wasi: given.wasi.build_p1(), limits: store_limits(settings) });
        store.limiter(|ctx| &mut ctx.limits);
        prepare(&mut store, settings, deadline);
        let instance = pre.instantiate_async(&mut store).await.map_err(not_instantiated)?;
        let start = instance
            .get_typed_func::<(), ()>(&mut store, "_start")
            .map_err(|_| NotRun::Because("wasmhost.run: the module exports no `_start`; a guest is a WASI command".to_string()))?;
        Ok(deadline.hold(start.call_async(&mut store, ())).await)
    }

    fn component_ctx(mut given: Given, settings: &Settings) -> ComponentCtx {
        ComponentCtx {
            wasi: given.wasi.build(),
            table: ResourceTable::new(),
            limits: store_limits(settings),
            http: WasiHttpCtx::new(),
            outgoing: Outgoing { asker: given.asker },
            binds: given.binds,
            answers: HashMap::new(),
        }
    }

    async fn run_component(engine: &Engine, command: &Command, given: Given, settings: &Settings, deadline: Deadline) -> Reached {
        let mut store = Store::new(engine, component_ctx(given, settings));
        store.limiter(|ctx| &mut ctx.limits);
        prepare(&mut store, settings, deadline);
        let ran: Result<Result<(), ()>, Error> = match command {
            Command::P3(pre) => {
                let command = pre.instantiate_async(&mut store).await.map_err(not_instantiated)?;
                let run = async {
                    match store.run_concurrent(async |accessor| command.wasi_cli_run().call_run(accessor).await).await {
                        Ok(inner) => inner,
                        Err(error) => Err(error),
                    }
                };
                deadline.hold(run).await
            }
            Command::P2(pre) => {
                let command = pre.instantiate_async(&mut store).await.map_err(not_instantiated)?;
                deadline.hold(command.wasi_cli_run().call_run(&mut store)).await
            }
        };
        // `run` returning its own error is the component's exit 1, not a trap.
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

    /// Answers one question with the policy, on this thread.
    fn answer(policy: &dyn Policy, call: Call) -> Answer {
        match call {
            Call::Socket(used, addr) => Answer::Socket(policy.socket(used, addr.ip(), addr.port())),
            Call::Lookup(name) => Answer::Addresses(policy.lookup(&name)),
            Call::Request(head, seen) => Answer::Reply(policy.request(&head, &seen)),
            Call::Sent(head, seen, sent) => {
                policy.sent(&head, &seen, &sent);
                Answer::Noted
            }
        }
    }

    /// A run started and not yet ended: its questions for the policy, then
    /// its end, come out of [`StartedRun::next_step`].
    pub struct StartedRun {
        guest: Guest,
        capture: Option<Capture>,
    }

    /// Where a run's guest runs.
    enum Guest {
        /// On the runtime's threads, the calling thread waiting on a channel.
        Away {
            rx: mpsc::Receiver<Message>,
            // Held until the run ends: dropping it stops the run.
            _task: wasmtime_wasi::runtime::AbortOnDropJoinHandle<()>,
        },
        /// Nowhere between two steps, each taken when it is asked for; empty
        /// once a step was lost.
        Here(Option<InHand>),
        /// Nowhere: every instance was in use.
        NoPlace,
    }

    /// What a run says next: a question for the policy, answered with the
    /// sender (on the thread that started the run), or how it ended.
    pub enum Step {
        Ask(Call, tokio::sync::oneshot::Sender<Answer>),
        Done(Result<Outcome, String>),
    }

    impl StartedRun {
        /// Waits for the run's next question or its end.
        pub fn next_step(&mut self) -> Step {
            let said = match &mut self.guest {
                Guest::Away { rx, .. } => rx.recv().ok(),
                Guest::Here(held) => held.take().and_then(InHand::advance).map(|(in_hand, said)| {
                    *held = Some(in_hand);
                    said
                }),
                Guest::NoPlace => Some(Message::Done(Err(NotRun::PoolFull))),
            };
            match said {
                Some(Message::Ask(call, reply)) => Step::Ask(call, reply),
                Some(Message::Done(Ok(result))) => Step::Done(Ok(self.outcome(ended(result)))),
                Some(Message::Done(Err(NotRun::PoolFull))) => Step::Done(Ok(self.outcome(Ended::PoolFull))),
                Some(Message::Done(Err(NotRun::Because(why)))) => Step::Done(Err(why)),
                None => Step::Done(Err("wasmhost.run: the run stopped without an outcome".to_string())),
            }
        }

        fn outcome(&self, ended: Ended) -> Outcome {
            let (stdout, stderr) = match &self.capture {
                Some(capture) => (capture.out.contents().to_vec(), capture.err.contents().to_vec()),
                None => (Vec::new(), Vec::new()),
            };
            Outcome { ended, stdout, stderr }
        }

        /// The run to its end, each question answered with `policy` on this
        /// thread. Without a policy a run asks nothing.
        fn finish(mut self, policy: Option<&dyn Policy>) -> Result<Outcome, String> {
            loop {
                match self.next_step() {
                    Step::Ask(call, reply) => {
                        let answered = match policy {
                            Some(policy) => answer(policy, call),
                            None => Answer::Socket(SocketReply::Deny),
                        };
                        let _ = reply.send(answered);
                    }
                    Step::Done(outcome) => return outcome,
                }
            }
        }
    }

    fn capture_of(settings: &Settings) -> Option<Capture> {
        (settings.capture > 0).then(|| Capture { out: MemoryOutputPipe::new(settings.capture), err: MemoryOutputPipe::new(settings.capture) })
    }

    /// Starts `bytes` under `settings`. `net` is the policy's two switches
    /// (sockets, lookups) when the run has a policy, whose questions then
    /// come out of [`StartedRun::next_step`]; without one the guest has no network.
    /// `Err` is a run that could not start: bytes that are not a guest, a
    /// directory that cannot be opened, a guest that is not a WASI command.
    pub fn start(bytes: &[u8], mut settings: Settings, net: Option<(bool, bool)>) -> Result<StartedRun, String> {
        let ceilings = Ceilings::of(&settings, false);
        let engine = shared_engine(ceilings)?;
        let capture = capture_of(&settings);
        let stdin = std::mem::replace(&mut settings.stdin, Input::Closed);
        let (tx, rx) = mpsc::channel::<Message>();
        let given = given(&settings, stdin, capture.as_ref(), net, net.map(|_| Asker::Waiting(tx.clone())))?;
        let deadline = Deadline::arm(settings.timeout_ms);
        let code = compiled(ceilings, &engine, bytes, settings.keep.as_ref())?;
        let task = wasmtime_wasi::runtime::spawn(async move {
            let reached = match link_guest(&engine, &code) {
                Ok(linked) => run_linked(&engine, &linked, given, &settings, deadline).await,
                Err(why) => Err(NotRun::Because(why)),
            };
            let _ = tx.send(Message::Done(reached));
        });
        Ok(StartedRun { guest: Guest::Away { rx, _task: task }, capture })
    }

    /// A run's view of the host and its network, `net` the policy's switches.
    fn given(settings: &Settings, stdin: Input, capture: Option<&Capture>, net: Option<(bool, bool)>, asker: Option<Asker>) -> Result<Given, String> {
        let (sockets, lookups) = net.unwrap_or((false, false));
        let binds = asker.clone().filter(|_| sockets).map(|asker| Arc::new(Binds::new(asker)));
        let wasi = wasi_builder(settings, stdin, capture, binds.as_ref(), lookups)?;
        Ok(Given { wasi, asker, binds })
    }

    /// Runs `bytes` to its end under `settings`, its network decided by
    /// `policy` (none: no network), each question answered on this thread.
    pub fn run(bytes: &[u8], settings: Settings, policy: Option<&dyn Policy>) -> Result<Outcome, String> {
        start(bytes, settings, policy.map(|policy| (policy.sockets(), policy.lookups())))?.finish(policy)
    }

    /// Addresses as a policy writes them, `[` `]` around an IPv6 one
    /// allowed; text that is no address is left out.
    pub fn addresses_of(items: &[String]) -> Vec<IpAddr> {
        items.iter().filter_map(|address| address.trim_start_matches('[').trim_end_matches(']').parse().ok()).collect()
    }

    /// A reply as a policy function gives it: kind (0 refuse, 1 name not
    /// found, 2 fail, 3 read the body, 4 forward, 5 answer), a number (the
    /// body limit, or the answer's status), a message, the addresses, the
    /// headers, keep, the answer's body, and what a forward replaces in the
    /// response (cells: each value, then what replaces it).
    pub struct PolicyReply<'a> {
        pub kind: i64,
        pub number: i64,
        pub message: String,
        pub addresses: &'a [String],
        pub headers: Vec<(String, String)>,
        pub keep: bool,
        pub body: Vec<u8>,
        pub replace: &'a [u8],
    }

    /// The [`Reply`] a policy function's [`PolicyReply`] stands for.
    pub fn reply_of(reply: PolicyReply<'_>) -> Reply {
        let PolicyReply { kind, number, message, addresses, headers, keep, body, replace } = reply;
        match kind {
            1 => Reply::NameNotFound,
            2 => Reply::Fail(message),
            3 => Reply::ReadBody(usize::try_from(number.max(0)).unwrap_or(usize::MAX)),
            4 => match Replacements::from_cells(replace) {
                Some(replace) => Reply::Forward { addresses: addresses_of(addresses), headers, keep, replace },
                None => Reply::Refuse,
            },
            5 => Reply::Answer { status: u16::try_from(number).unwrap_or(500), headers, body },
            _ => Reply::Refuse,
        }
    }
}

