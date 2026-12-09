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
// bytes. Each run still starts from nothing: its store, its instance and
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
//   asked like any other use.
// - a name lookup: refused, or the addresses the guest is told. The policy
//   finds them itself, so a name is never looked up behind its back.
// - an outgoing wasi:http request: refused; failed as a name that does not
//   resolve or with a message; asked again with the body read whole; sent to
//   addresses the policy gives, with the headers it gives, never to the name
//   in the URL (the name is used for TLS only); or answered by the policy
//   itself. A request sent is reported back once its response has arrived,
//   with the whole body when the policy asked to keep it.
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
        Forward { addresses: Vec<IpAddr>, headers: Vec<(String, String)>, keep: bool },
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
        fn socket(&self, used: &str, address: IpAddr, port: u16) -> bool;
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
        Allowed(bool),
        Addresses(Option<Vec<IpAddr>>),
        Reply(Reply),
        Noted,
    }

    /// What the run sends back to the calling thread.
    enum Message {
        Ask(Call, tokio::sync::oneshot::Sender<Answer>),
        Done(Reached),
    }

    /// The guest's side of the channel to the policy.
    #[derive(Clone)]
    struct Asker(mpsc::Sender<Message>);

    impl Asker {
        /// Puts the question to the calling thread; the answer arrives on
        /// the receiver. A run whose calling thread has gone gets no answer.
        fn ask(&self, call: Call) -> tokio::sync::oneshot::Receiver<Answer> {
            let (tx, rx) = tokio::sync::oneshot::channel();
            let _ = self.0.send(Message::Ask(call, tx));
            rx
        }

        /// The same, waited for from code that cannot await (a WASI 0.2
        /// lookup is a synchronous call).
        fn ask_blocking(&self, call: Call) -> Option<Answer> {
            let rx = self.ask(call);
            tokio::task::block_in_place(|| rx.blocking_recv().ok())
        }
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

    /// The guest's whole view of the host, built from the settings and
    /// nothing else.
    fn wasi_builder(settings: &Settings, capture: Option<&Capture>, net: Option<(&Asker, bool, bool)>) -> Result<WasiCtxBuilder, String> {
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
        if let Some((asker, sockets, lookups)) = net {
            if sockets {
                let asker = asker.clone();
                wasi.allow_tcp(true).allow_udp(true);
                wasi.socket_addr_check(move |addr, used| {
                    let answer = asker.ask(Call::Socket(use_name(used), addr));
                    Box::pin(async move { matches!(answer.await, Ok(Answer::Allowed(true))) })
                });
            }
            wasi.allow_ip_name_lookup(lookups);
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

    // ── Name lookup, answered by the policy ──────────────────────────────

    /// wasmtime's own sockets, with the policy beside them.
    struct Guarded;

    impl HasData for Guarded {
        type Data<'a> = View<'a>;
    }

    struct View<'a> {
        asker: Option<Asker>,
        answers: &'a mut HashMap<u32, VecDeque<IpAddr>>,
        sockets: WasiSocketsCtxView<'a>,
    }

    fn view(ctx: &mut ComponentCtx) -> View<'_> {
        let asker = ctx.outgoing.asker.clone();
        let ComponentCtx { wasi, table, answers, .. } = ctx;
        View { asker, answers, sockets: WasiSocketsCtxView { ctx: wasi.sockets(), table } }
    }

    /// Puts the policy's lookup in place of the `ip-name-lookup` wasmtime
    /// linked.
    fn guard_lookups(linker: &mut ComponentLinker<ComponentCtx>, p3: bool) -> wasmtime::Result<()> {
        linker.allow_shadowing(true);
        if p3 {
            wasmtime_wasi::p3::bindings::sockets::ip_name_lookup::add_to_linker::<ComponentCtx, Guarded>(linker, view)?;
        } else {
            wasmtime_wasi::p2::bindings::sockets::ip_name_lookup::add_to_linker::<ComponentCtx, Guarded>(linker, view)?;
        }
        linker.allow_shadowing(false);
        Ok(())
    }

    fn ask_lookup(asker: Option<&Asker>, name: &str, blocking: bool) -> Option<Vec<IpAddr>> {
        let asker = asker?;
        let call = Call::Lookup(name.to_string());
        let answer = if blocking { asker.ask_blocking(call) } else { None };
        match answer {
            Some(Answer::Addresses(addresses)) => addresses,
            _ => None,
        }
    }

    mod p2_lookup {
        use wasmtime_wasi::p2::bindings::sockets::ip_name_lookup::{self, HostResolveAddressStream, ResolveAddressStream};
        use wasmtime_wasi::p2::bindings::sockets::network::{self, ErrorCode, IpAddress, Network};
        use wasmtime_wasi::p2::{DynPollable, SocketError};

        use super::{ask_lookup, IpAddr, Resource, View};

        impl ip_name_lookup::Host for View<'_> {
            fn resolve_addresses(&mut self, network: Resource<Network>, name: String) -> Result<Resource<ResolveAddressStream>, SocketError> {
                let Some(addresses) = ask_lookup(self.asker.as_ref(), &name, true) else {
                    return Err(ErrorCode::AccessDenied.into());
                };
                // wasmtime answers an address written out itself, at once;
                // the stream it makes is the guest's handle, and the
                // addresses it hands out are the policy's.
                let stream = ip_name_lookup::Host::resolve_addresses(&mut self.sockets, network, "0.0.0.0".to_string())?;
                self.answers.insert(stream.rep(), addresses.into_iter().collect());
                Ok(stream)
            }
        }

        impl HostResolveAddressStream for View<'_> {
            fn resolve_next_address(&mut self, stream: Resource<ResolveAddressStream>) -> Result<Option<IpAddress>, SocketError> {
                Ok(self.answers.get_mut(&stream.rep()).and_then(|left| left.pop_front()).map(|address| match address {
                    IpAddr::V4(v4) => {
                        let [a, b, c, d] = v4.octets();
                        IpAddress::Ipv4((a, b, c, d))
                    }
                    IpAddr::V6(v6) => {
                        let [a, b, c, d, e, f, g, h] = v6.segments();
                        IpAddress::Ipv6((a, b, c, d, e, f, g, h))
                    }
                }))
            }

            fn subscribe(&mut self, stream: Resource<ResolveAddressStream>) -> wasmtime::Result<Resource<DynPollable>> {
                HostResolveAddressStream::subscribe(&mut self.sockets, stream)
            }

            async fn drop(&mut self, stream: Resource<ResolveAddressStream>) -> wasmtime::Result<()> {
                self.answers.remove(&stream.rep());
                HostResolveAddressStream::drop(&mut self.sockets, stream).await
            }
        }

        // The interface is linked together with the `network` it names its
        // errors and its capability by; those are wasmtime's own.
        impl network::Host for View<'_> {
            fn convert_error_code(&mut self, error: SocketError) -> wasmtime::Result<ErrorCode> {
                network::Host::convert_error_code(&mut self.sockets, error)
            }

            fn network_error_code(&mut self, error: Resource<wasmtime::Error>) -> wasmtime::Result<Option<ErrorCode>> {
                network::Host::network_error_code(&mut self.sockets, error)
            }
        }

        impl network::HostNetwork for View<'_> {
            fn drop(&mut self, network: Resource<Network>) -> wasmtime::Result<()> {
                network::HostNetwork::drop(&mut self.sockets, network)
            }
        }
    }

    mod p3_lookup {
        use wasmtime_wasi::p3::bindings::sockets::ip_name_lookup::{ErrorCode, Host, HostWithStore};
        use wasmtime_wasi::p3::bindings::sockets::types::IpAddress;

        use super::{Accessor, Answer, Call, ComponentCtx, Guarded, View};

        impl HostWithStore<ComponentCtx> for Guarded {
            async fn resolve_addresses(store: &Accessor<ComponentCtx, Self>, name: String) -> wasmtime::Result<Result<Vec<IpAddress>, ErrorCode>> {
                let asker = store.with(|mut access| access.get().asker.clone());
                let Some(asker) = asker else { return Ok(Err(ErrorCode::AccessDenied)) };
                match asker.ask(Call::Lookup(name)).await {
                    Ok(Answer::Addresses(Some(addresses))) => Ok(Ok(addresses.into_iter().map(IpAddress::from).collect())),
                    _ => Ok(Err(ErrorCode::AccessDenied)),
                }
            }
        }

        impl Host for View<'_> {}
    }

    // ── Outgoing wasi:http, decided by the policy ────────────────────────

    /// The guest's outgoing `wasi:http` requests. With no policy, every one
    /// is refused.
    struct Outgoing {
        asker: Option<Asker>,
    }

    type Sending = Result<(http::Response<WasiBody>, Box<dyn Future<Output = Result<(), HttpError>> + Send>), HttpError>;

    fn whole(bytes: Bytes) -> WasiBody {
        http_body_util::Full::new(bytes).map_err(|never| match never {}).boxed_unsync()
    }

    fn header_pairs(headers: &http::HeaderMap) -> Vec<(String, String)> {
        headers.iter().filter_map(|(name, value)| Some((name.as_str().to_string(), value.to_str().ok()?.to_string()))).collect()
    }

    fn header_map(pairs: &[(String, String)]) -> Result<http::HeaderMap, HttpError> {
        let mut map = http::HeaderMap::new();
        for (name, value) in pairs {
            let name = http::HeaderName::from_bytes(name.as_bytes()).map_err(|_| HttpError::InternalError(Some(format!("'{name}' is not a header name"))))?;
            let value = http::HeaderValue::from_str(value).map_err(|_| HttpError::InternalError(Some(format!("a value of {name} is not a header value"))))?;
            map.append(name, value);
        }
        Ok(map)
    }

    fn head_of(request: &http::Request<WasiBody>) -> Head {
        let secure = request.uri().scheme_str() == Some("https");
        Head {
            method: request.method().as_str().to_string(),
            scheme: if secure { "https" } else { "http" }.to_string(),
            host: request.uri().host().unwrap_or("").trim_start_matches('[').trim_end_matches(']').to_string(),
            port: request.uri().port_u16().unwrap_or(if secure { 443 } else { 80 }),
            path: request.uri().path().to_string(),
            query: request.uri().query().unwrap_or("").to_string(),
            headers: header_pairs(request.headers()),
        }
    }

    async fn ask_request(asker: &Asker, head: &Arc<Head>, seen: &Arc<Seen>) -> Reply {
        match asker.ask(Call::Request(head.clone(), seen.clone())).await {
            Ok(Answer::Reply(reply)) => reply,
            _ => Reply::Refuse,
        }
    }

    async fn report(asker: &Asker, head: &Arc<Head>, seen: &Arc<Seen>, sent: Sent) {
        let _ = asker.ask(Call::Sent(head.clone(), seen.clone(), sent)).await;
    }

    /// One request through the policy, to its end.
    async fn decide(asker: Asker, request: http::Request<WasiBody>, options: Option<RequestOptions>) -> Sending {
        let head = Arc::new(head_of(&request));
        let (mut parts, body) = request.into_parts();
        let mut body = Some(body);
        let mut seen = Arc::new(Seen::NotRead);
        let mut read: Option<Bytes> = None;
        loop {
            match ask_request(&asker, &head, &seen).await {
                Reply::Refuse => return Err(HttpError::HttpRequestDenied),
                Reply::NameNotFound => return Err(HttpError::DnsError { rcode: None, info_code: None }),
                Reply::Fail(message) => return Err(HttpError::InternalError(Some(message))),
                Reply::ReadBody(limit) => {
                    if !matches!(*seen, Seen::NotRead) {
                        return Err(HttpError::HttpRequestDenied);
                    }
                    let Some(stream) = body.take() else { return Err(HttpError::HttpRequestDenied) };
                    seen = Arc::new(match http_body_util::Limited::new(stream, limit).collect().await {
                        Ok(collected) => {
                            let bytes = collected.to_bytes();
                            read = Some(bytes.clone());
                            Seen::Read(bytes.to_vec())
                        }
                        Err(_) => Seen::TooLarge,
                    });
                }
                Reply::Answer { status, headers, body } => {
                    let mut response = http::Response::new(whole(Bytes::from(body)));
                    *response.status_mut() = http::StatusCode::from_u16(status).unwrap_or(http::StatusCode::OK);
                    *response.headers_mut() = header_map(&headers)?;
                    return Ok((response, Box::new(async { Ok(()) })));
                }
                Reply::Forward { addresses, headers, keep } => {
                    let body = match (read.take(), body.take()) {
                        (Some(bytes), _) => whole(bytes),
                        (None, Some(stream)) => stream,
                        (None, None) => return Err(HttpError::HttpRequestDenied),
                    };
                    parts.headers = header_map(&headers)?;
                    let request = http::Request::from_parts(parts, body);
                    return forward(&asker, &head, &seen, request, options, &addresses, keep).await;
                }
            }
        }
    }

    /// Sends a request the policy let go, to the addresses it gave, and
    /// reports what became of it.
    async fn forward(asker: &Asker, head: &Arc<Head>, seen: &Arc<Seen>, request: http::Request<WasiBody>, options: Option<RequestOptions>, addresses: &[IpAddr], keep: bool) -> Sending {
        let (response, io, address) = match send(request, options, addresses, head.port).await {
            Ok(sent) => sent,
            Err(error) => {
                report(asker, head, seen, Sent::NotSent(error.to_string())).await;
                return Err(error);
            }
        };
        let status = response.status().as_u16();
        let headers = header_pairs(response.headers());
        if !keep {
            report(asker, head, seen, Sent::Received { address, status, headers, body: None }).await;
            return Ok((response.map(BodyExt::boxed_unsync), io));
        }
        // The body is read whole before the guest sees any of it, so the
        // connection is driven here: left alone, the body arrives only as
        // far as the first read happened to bring it.
        let (parts, incoming) = response.into_parts();
        let mut io = Box::into_pin(io);
        let mut io_ended = false;
        let collected = incoming.collect();
        tokio::pin!(collected);
        let read = loop {
            tokio::select! {
                read = &mut collected => break read,
                _ = &mut io, if !io_ended => io_ended = true,
            }
        };
        match read {
            Err(error) => {
                report(asker, head, seen, Sent::NotSent(error.to_string())).await;
                Err(error)
            }
            Ok(collected) => {
                let bytes = collected.to_bytes();
                report(asker, head, seen, Sent::Received { address, status, headers, body: Some(bytes.to_vec()) }).await;
                Ok((http::Response::from_parts(parts, whole(bytes)), Box::new(async { Ok(()) })))
            }
        }
    }

    impl WasiHttpHooks for Outgoing {
        fn send_request(
            &mut self,
            request: http::Request<WasiBody>,
            options: Option<RequestOptions>,
            _fut: Box<dyn Future<Output = Result<(), HttpError>> + Send>,
        ) -> Box<dyn Future<Output = Sending> + Send> {
            match self.asker.clone() {
                Some(asker) => Box::new(decide(asker, request, options)),
                None => Box::new(async { Err(HttpError::HttpRequestDenied) }),
            }
        }
    }

    fn literal(host: &str) -> Option<IpAddr> {
        host.trim_start_matches('[').trim_end_matches(']').parse().ok()
    }

    /// Sends `request` over a connection to one of `addresses`, tried in
    /// order, and never to the name in its URL, which is used only for TLS:
    /// the server name asked for and the certificate checked. Returns the
    /// response, the future that drives the connection, and the address it
    /// was made to. Adapted from wasmtime-wasi-http's `default_send_request`
    /// (Apache-2.0 WITH LLVM-exception), which connects by name; the
    /// timeouts mean the same.
    async fn send(
        mut request: http::Request<WasiBody>,
        options: Option<RequestOptions>,
        addresses: &[IpAddr],
        port: u16,
    ) -> Result<(http::Response<ResponseBody>, Box<dyn Future<Output = Result<(), HttpError>> + Send>, IpAddr), HttpError> {
        use tokio::net::TcpStream;
        let connect_timeout = options.and_then(|o| o.connect_timeout).unwrap_or(Duration::from_secs(600));
        let first_byte_timeout = options.and_then(|o| o.first_byte_timeout).unwrap_or(Duration::from_secs(600));
        let between_bytes_timeout = options.and_then(|o| o.between_bytes_timeout).unwrap_or(Duration::from_secs(600)).max(Duration::new(0, 1));
        let use_tls = request.uri().scheme() == Some(&http::uri::Scheme::HTTPS);
        let host = request.uri().host().unwrap_or("").to_owned();

        let mut connected = None;
        let mut last = HttpError::DestinationNotFound;
        for ip in addresses {
            let addr = SocketAddr::new(*ip, port);
            match tokio::time::timeout(connect_timeout, TcpStream::connect(addr)).await {
                Ok(Ok(stream)) => {
                    connected = Some((stream, *ip));
                    break;
                }
                Ok(Err(error)) => last = HttpError::Connect(error),
                Err(_) => last = HttpError::ConnectionTimeout,
            }
        }
        let Some((stream, address)) = connected else { return Err(last) };

        let stream: Box<dyn Transport> = if use_tls {
            let name = match literal(&host) {
                Some(ip) => rustls::pki_types::ServerName::from(ip),
                None => rustls::pki_types::ServerName::try_from(host.clone()).map_err(|_| HttpError::HttpRequestUriInvalid)?,
            };
            // The tree's one TLS offer (http_kx_core.rs, below): the
            // hybrid post-quantum group first, the same as the `http` client.
            let config = super::tls_offer::https_client_config(rustls::RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.into() })
                .map_err(|error| HttpError::Tls(std::io::Error::other(error)))?;
            let connector = tokio_rustls::TlsConnector::from(Arc::new(config));
            Box::new(connector.connect(name, stream).await.map_err(HttpError::Tls)?)
        } else {
            Box::new(stream)
        };
        let (mut sender, conn) = tokio::time::timeout(connect_timeout, hyper::client::conn::http1::Builder::new().handshake(wasmtime_wasi_http::io::TokioIo::new(stream)))
            .await
            .map_err(|_| HttpError::ConnectionTimeout)??;

        // The request line carries the path only; the scheme and the
        // authority are for a proxy.
        *request.uri_mut() = http::Uri::builder()
            .path_and_query(request.uri().path_and_query().map(|p| p.as_str()).unwrap_or("/"))
            .build()
            .map_err(|_| HttpError::HttpRequestUriInvalid)?;

        let send = async move {
            let response = tokio::time::timeout(first_byte_timeout, sender.send_request(request))
                .await
                .map_err(|_| HttpError::ConnectionReadTimeout)?
                .map_err(HttpError::from)?;
            let mut timeout = tokio::time::interval(between_bytes_timeout);
            timeout.reset();
            Ok::<_, HttpError>(response.map(|incoming| ResponseBody { incoming, timeout }))
        };
        let mut send = std::pin::pin!(send);
        let mut conn = Some(conn);
        // Waits for the response while driving the connection's I/O.
        let response = std::future::poll_fn(|cx| match send.as_mut().poll(cx) {
            Poll::Ready(result) => Poll::Ready(result),
            Poll::Pending => {
                let Some(fut) = conn.as_mut() else { return Poll::Pending };
                let done = ready!(Pin::new(fut).poll(cx));
                conn = None;
                match done {
                    Ok(()) => send.as_mut().poll(cx),
                    Err(error) => Poll::Ready(Err(HttpError::from(error))),
                }
            }
        })
        .await?;
        let io = async move {
            let Some(conn) = conn.take() else { return Ok(()) };
            conn.await.map_err(|error| if error.is_timeout() { HttpError::HttpResponseTimeout } else { error.into() })
        };
        Ok((response, Box::new(io), address))
    }

    trait Transport: tokio::io::AsyncRead + tokio::io::AsyncWrite + Send + Sync + Unpin + 'static {}
    impl<T> Transport for T where T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Send + Sync + Unpin + 'static {}

    /// A response body that fails when nothing arrives for the time between
    /// bytes the request allows.
    struct ResponseBody {
        incoming: hyper::body::Incoming,
        timeout: tokio::time::Interval,
    }

    impl Body for ResponseBody {
        type Data = Bytes;
        type Error = HttpError;

        fn poll_frame(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Result<Frame<Bytes>, HttpError>>> {
            match Pin::new(&mut self.incoming).poll_frame(cx) {
                Poll::Ready(None) => Poll::Ready(None),
                Poll::Ready(Some(Err(error))) => Poll::Ready(Some(Err(if error.is_timeout() { HttpError::HttpResponseTimeout } else { HttpError::from(error) }))),
                Poll::Ready(Some(Ok(frame))) => {
                    self.timeout.reset();
                    Poll::Ready(Some(Ok(frame)))
                }
                Poll::Pending => {
                    ready!(self.timeout.poll_tick(cx));
                    Poll::Ready(Some(Err(HttpError::ConnectionReadTimeout)))
                }
            }
        }

        fn is_end_stream(&self) -> bool {
            self.incoming.is_end_stream()
        }

        fn size_hint(&self) -> SizeHint {
            self.incoming.size_hint()
        }
    }

    // ── The run ──────────────────────────────────────────────────────────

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
        guard_lookups(&mut linker, p3).map_err(setup)?;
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

    /// Answers one question with the policy, on this thread.
    fn answer(policy: &dyn Policy, call: Call) -> Answer {
        match call {
            Call::Socket(used, addr) => Answer::Allowed(policy.socket(used, addr.ip(), addr.port())),
            Call::Lookup(name) => Answer::Addresses(policy.lookup(&name)),
            Call::Request(head, seen) => Answer::Reply(policy.request(&head, &seen)),
            Call::Sent(head, seen, sent) => {
                policy.sent(&head, &seen, &sent);
                Answer::Noted
            }
        }
    }

    /// A run started and not yet ended: its questions for the policy, then
    /// its end, come out of [`StartedRun::next`].
    pub struct StartedRun {
        rx: mpsc::Receiver<Message>,
        capture: Option<Capture>,
        // Held until the run ends: dropping it stops the run.
        _task: wasmtime_wasi::runtime::AbortOnDropJoinHandle<()>,
    }

    /// What a run says next: a question for the policy, answered with the
    /// sender (on the thread that started the run), or how it ended.
    pub enum Step {
        Ask(Call, tokio::sync::oneshot::Sender<Answer>),
        Done(Result<Outcome, String>),
    }

    impl StartedRun {
        /// Waits for the run's next question or its end.
        pub fn next(&self) -> Step {
            match self.rx.recv() {
                Ok(Message::Ask(call, reply)) => Step::Ask(call, reply),
                Ok(Message::Done(reached)) => Step::Done(reached.map(|result| {
                    let (stdout, stderr) = match &self.capture {
                        Some(capture) => (capture.out.contents().to_vec(), capture.err.contents().to_vec()),
                        None => (Vec::new(), Vec::new()),
                    };
                    Outcome { ended: ended(result), stdout, stderr }
                })),
                Err(_) => Step::Done(Err("wasmhost.run: the run stopped without an outcome".to_string())),
            }
        }
    }

    /// Starts `bytes` under `settings`. `net` is the policy's two switches
    /// (sockets, lookups) when the run has a policy, whose questions then
    /// come out of [`StartedRun::next`]; without one the guest has no network.
    /// `Err` is a run that could not start: bytes that are not a guest, a
    /// directory that cannot be opened, a guest that is not a WASI command.
    pub fn start(bytes: &[u8], settings: Settings, net: Option<(bool, bool)>) -> Result<StartedRun, String> {
        let ceilings = Ceilings { fuel: settings.fuel > 0, epoch: settings.timeout_ms > 0 };
        let engine = shared_engine(ceilings)?;
        let capture = (settings.capture > 0).then(|| Capture { out: MemoryOutputPipe::new(settings.capture), err: MemoryOutputPipe::new(settings.capture) });
        let (tx, rx) = mpsc::channel::<Message>();
        let asker = net.map(|_| Asker(tx.clone()));
        let switches = match (&asker, net) {
            (Some(asker), Some((sockets, lookups))) => Some((asker, sockets, lookups)),
            _ => None,
        };
        let mut wasi = wasi_builder(&settings, capture.as_ref(), switches)?;
        let limits = store_limits(&settings);
        let settings = Arc::new(settings);
        let deadline = Deadline::arm(settings.timeout_ms);
        let task = if is_component(bytes) {
            static COMPONENTS: Cache<Component> = LazyLock::new(Default::default);
            let component = compiled(&COMPONENTS, ceilings, bytes, || Component::from_binary(&engine, bytes).map_err(|error| format!("wasmhost.run: not a runnable component: {error}")))?;
            let ctx = ComponentCtx {
                wasi: wasi.build(),
                table: ResourceTable::new(),
                limits,
                http: WasiHttpCtx::new(),
                outgoing: Outgoing { asker },
                answers: HashMap::new(),
            };
            wasmtime_wasi::runtime::spawn(async move {
                let _ = tx.send(Message::Done(run_component(engine, component, ctx, settings, deadline).await));
            })
        } else {
            static MODULES: Cache<Module> = LazyLock::new(Default::default);
            let module = compiled(&MODULES, ceilings, bytes, || Module::from_binary(&engine, bytes).map_err(|error| format!("wasmhost.run: not a runnable module: {error}")))?;
            let wasi = wasi.build_p1();
            drop(asker);
            wasmtime_wasi::runtime::spawn(async move {
                let _ = tx.send(Message::Done(run_module(engine, module, wasi, limits, settings, deadline).await));
            })
        };
        Ok(StartedRun { rx, capture, _task: task })
    }

    /// Runs `bytes` to its end under `settings`, its network decided by
    /// `policy` (none: no network), each question answered on this thread.
    pub fn run(bytes: &[u8], settings: Settings, policy: Option<&dyn Policy>) -> Result<Outcome, String> {
        let running = start(bytes, settings, policy.map(|policy| (policy.sockets(), policy.lookups())))?;
        loop {
            match running.next() {
                Step::Ask(call, reply) => {
                    let answered = match policy {
                        Some(policy) => answer(policy, call),
                        None => Answer::Allowed(false),
                    };
                    let _ = reply.send(answered);
                }
                Step::Done(outcome) => return outcome,
            }
        }
    }

    /// Addresses as a policy writes them, `[` `]` around an IPv6 one
    /// allowed; text that is no address is left out.
    pub fn addresses_of(items: &[String]) -> Vec<IpAddr> {
        items.iter().filter_map(|address| address.trim_start_matches('[').trim_end_matches(']').parse().ok()).collect()
    }

    /// A reply as a policy function gives it: kind (0 refuse, 1 name not
    /// found, 2 fail, 3 read the body, 4 forward, 5 answer), a number (the
    /// body limit, or the answer's status), a message, the addresses, the
    /// headers, keep, and the answer's body.
    #[allow(clippy::too_many_arguments)]
    pub fn reply_of(kind: i64, number: i64, message: String, addresses: &[String], headers: Vec<(String, String)>, keep: bool, body: Vec<u8>) -> Reply {
        match kind {
            1 => Reply::NameNotFound,
            2 => Reply::Fail(message),
            3 => Reply::ReadBody(usize::try_from(number.max(0)).unwrap_or(usize::MAX)),
            4 => Reply::Forward { addresses: addresses_of(addresses), headers, keep },
            5 => Reply::Answer { status: u16::try_from(number).unwrap_or(500), headers, body },
            _ => Reply::Refuse,
        }
    }
}

// The HTTPS offer and crypto provider the `http` client uses, so a guest's
// outgoing TLS is the same handshake (rustls's ring provider, the table's
// groups, X25519MLKEM768 first). Inlined at embed time like every runtime
// `include!`.
#[cfg(not(target_arch = "wasm32"))]
mod tls_offer {
include!("http_kx_core.rs");
}
