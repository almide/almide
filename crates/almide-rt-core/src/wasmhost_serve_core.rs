// wasmhost_core's served components (#5138, a prototype of ADR-0043's
// proposal): a component that exports a `wasi:http` handler, published on an
// address. `include!`d inside wasmhost_core.rs's `almide_wasmhost` module, so
// it shares that module's imports and types; inlined at embed time like every
// runtime `include!`.
//
// hyper reads the requests and wasmtime-wasi-http's `ProxyHandler` gives them
// to the guest, so no request, response or body becomes a value of the
// program. A 0.2 handler has an instance of its own for each request, from the
// pool of wasmhost_prepared_core.rs when it fits; a 0.3 handler is async, and
// one instance takes requests side by side.
//
// What a guest asks of the policy goes on one queue, and whichever of the
// program's threads is free answers it ([`Service::next`]): a slow answer
// holds up the request it is for and no other.

    use wasmtime_wasi_http::handler::{HandlerState, Instance, InstantiationError, ProxyHandler, ProxyPre, ShouldAccept, WorkerExpiration, WorkerState, WorkerStatus};

    /// How long past its deadline a request's instance may live before it is
    /// dropped from outside its own event loop.
    const GRACE: Duration = Duration::from_millis(250);

    /// How long the requests in flight may take once the service is stopping,
    /// when they have no deadline of their own (`http.serve`'s).
    const DRAIN: Duration = Duration::from_secs(30);

    /// How long a client has to send a request's head (`http.serve`'s); a kept
    /// connection on which none arrives is closed after as long.
    const HEAD: Duration = Duration::from_secs(10);

    /// How often the stop signals are looked at (`http.serve`'s watcher's).
    const LOOK: Duration = Duration::from_millis(25);

    /// The requests in flight at once when the program gives no number: as
    /// many as the pool has places for instances.
    const IN_FLIGHT: usize = 1000;

    /// The stop signals, which each host receives in its own way: how many
    /// have arrived since the service started, and the stop that does not
    /// wait, which flushes this program's stdout and exits 1, or returns to be
    /// called again while a print holds the buffer.
    #[derive(Clone, Copy)]
    pub struct Signals {
        pub arrived: fn() -> usize,
        pub force: fn(),
    }

    /// Where a component is served, and how.
    pub struct Address {
        pub host: String,
        pub port: i64,
        pub keep_alive: bool,
        /// At most this many requests in flight; 0 for [`IN_FLIGHT`].
        pub max_in_flight: i64,
    }

    /// A component bound to its address, not yet served.
    pub struct Site {
        listener: std::net::TcpListener,
        bound: SocketAddr,
        keep_alive: bool,
        places: usize,
        serving: Serving,
        asks: mpsc::Receiver<Message>,
        told: mpsc::Sender<Message>,
    }

    impl Site {
        pub fn port(&self) -> u16 {
            self.bound.port()
        }
    }

    /// Compiles and links `bytes` and binds the address: `host` is an IP
    /// address, and port 0 is one the system picks.
    pub fn listen(bytes: &[u8], mut settings: Settings, at: &Address) -> Result<Site, String> {
        let Address { host, port, keep_alive, max_in_flight } = at;
        let ip: IpAddr = host.parse().map_err(|_| format!("wasmhost.listen: the host is not an IP address: {host}"))?;
        let port = u16::try_from(*port).map_err(|_| format!("wasmhost.listen: {port} is not a port"))?;
        let places = match usize::try_from(*max_in_flight) {
            Ok(0) => IN_FLIGHT,
            Ok(places) => places.min(tokio::sync::Semaphore::MAX_PERMITS),
            Err(_) => return Err(format!("wasmhost.listen: {max_in_flight} requests in flight is not a limit")),
        };
        if !is_component(bytes) {
            return Err("wasmhost.listen: a core module has no wasi:http handler to serve".to_string());
        }
        kept_apart(&settings)?;
        settings.stdin = Input::Closed;
        // In the pool when the guest fits it, as a prepared one is.
        let code = |pooled: bool| {
            let ceilings = Ceilings::of(&settings, pooled);
            let engine = shared_engine(ceilings)?;
            Ok::<_, String>((compiled(ceilings, &engine, bytes, settings.keep.as_ref())?, engine))
        };
        let (code, engine) = code(true).or_else(|_| code(false))?;
        let Code::Component(component) = code else { return Err("wasmhost.listen: not a component".to_string()) };
        let pre = handler_of(&engine, &component)?;
        let cannot = |error: std::io::Error| format!("wasmhost.listen: cannot listen on {}: {error}", SocketAddr::new(ip, port));
        let listener = std::net::TcpListener::bind(SocketAddr::new(ip, port)).map_err(cannot)?;
        listener.set_nonblocking(true).map_err(cannot)?;
        let bound = listener.local_addr().map_err(cannot)?;
        let (told, asks) = mpsc::channel();
        let (stopping, _) = tokio::sync::watch::channel(false);
        let (wanted, _) = tokio::sync::watch::channel(0);
        let instances = Arc::new(tokio::sync::Semaphore::new(places));
        let serving = Serving { engine, pre, settings, net: (false, false), asker: Asker::Waiting(told.clone()), stopping, instances, wanted };
        Ok(Site { listener, bound, keep_alive: *keep_alive, places, serving, asks, told })
    }

    /// The component linked to WASI 0.2 and 0.3, and the handler it exports:
    /// `wasi:http/handler` (0.3) or `wasi:http/incoming-handler` (0.2).
    fn handler_of(engine: &Engine, component: &Component) -> Result<ProxyPre<ComponentCtx>, String> {
        let setup = |error: Error| format!("wasmhost.listen: linker setup failed: {error}");
        let mut linker: ComponentLinker<ComponentCtx> = ComponentLinker::new(engine);
        wasmtime_wasi::p2::add_to_linker_async(&mut linker).map_err(setup)?;
        wasmtime_wasi::p3::add_to_linker(&mut linker).map_err(setup)?;
        wasmtime_wasi_http::p2::add_only_http_to_linker_async(&mut linker).map_err(setup)?;
        wasmtime_wasi_http::p3::add_to_linker(&mut linker).map_err(setup)?;
        for p3 in [false, true] {
            guard_lookups(&mut linker, p3).map_err(setup)?;
            guard_binds(&mut linker, p3).map_err(setup)?;
        }
        let exports: Vec<String> = component.component_type().exports(engine).map(|(name, _)| name.to_string()).collect();
        let exported = |prefix: &str| exports.iter().any(|name| name.starts_with(prefix));
        let p3 = exported("wasi:http/handler@0.3");
        if !p3 && !exported("wasi:http/incoming-handler@0.2") {
            return Err("wasmhost.listen: the component exports no wasi:http handler".to_string());
        }
        let cannot = |error: Error| format!("wasmhost.listen: cannot instantiate: {error:#}");
        let linked = linker.instantiate_pre(component).map_err(cannot)?;
        if p3 {
            wasmtime_wasi_http::p3::bindings::ServicePre::new(linked).map(ProxyPre::P3).map_err(cannot)
        } else {
            wasmtime_wasi_http::p2::bindings::ProxyPre::new(linked).map(ProxyPre::P2).map_err(cannot)
        }
    }

    /// What every instance of the service is made from.
    struct Serving {
        engine: Engine,
        pre: ProxyPre<ComponentCtx>,
        settings: Settings,
        net: (bool, bool),
        asker: Asker,
        /// Becomes true when the service has answered its last request.
        stopping: tokio::sync::watch::Sender<bool>,
        /// The instances there may be, as many as requests in flight: one that
        /// still computes for a request that was given up counts until it is gone.
        instances: Arc<tokio::sync::Semaphore>,
        /// How many requests wait for an instance to be gone: an idle one goes.
        wanted: tokio::sync::watch::Sender<usize>,
    }

    /// Why a request got no instance: those there may be were all in use for
    /// as long as a request may take.
    #[derive(Debug)]
    struct NoneFree;

    impl std::fmt::Display for NoneFree {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("every instance the service may have is in use")
        }
    }

    impl std::error::Error for NoneFree {}

    /// `work`, for at most `limit`.
    async fn within<T>(limit: Option<Duration>, work: impl Future<Output = T>) -> Option<T> {
        match limit {
            Some(limit) => tokio::time::timeout(limit, work).await.ok(),
            None => Some(work.await),
        }
    }

    impl Serving {
        fn deadline(&self) -> Option<Duration> {
            (self.settings.timeout_ms > 0).then(|| Duration::from_millis(self.settings.timeout_ms))
        }

        /// The right to make one more instance.
        async fn one_more(&self) -> wasmtime::Result<tokio::sync::OwnedSemaphorePermit> {
            if let Ok(free) = self.instances.clone().try_acquire_owned() {
                return Ok(free);
            }
            self.wanted.send_modify(|wanted| *wanted += 1);
            let free = within(self.deadline(), self.instances.clone().acquire_owned()).await.and_then(Result::ok);
            self.wanted.send_modify(|wanted| *wanted -= 1);
            free.ok_or_else(|| Error::new(NoneFree))
        }
    }

    impl HandlerState for Serving {
        type StoreData = ComponentCtx;
        type WorkerExpiration = Expiry;
        type WorkerState = OneInstance;

        async fn instantiate(&self) -> wasmtime::Result<Instance<ComponentCtx, Expiry, OneInstance>> {
            let one = self.one_more().await?;
            let given = given(&self.settings, Input::Closed, None, Some(self.net), Some(self.asker.clone())).map_err(Error::msg)?;
            let mut store = Store::new(&self.engine, component_ctx(given, &self.settings));
            store.limiter(|ctx| &mut ctx.room);
            if self.settings.fuel > 0 {
                store.set_fuel(self.settings.fuel)?;
            }
            let deadline = self.deadline();
            if deadline.is_some() {
                store.epoch_deadline_async_yield_and_update(1);
            }
            let (mut stopping, mut wanted) = (self.stopping.subscribe(), self.wanted.subscribe());
            let leave = async move {
                tokio::select! {
                    _ = stopping.wait_for(|stopping| *stopping) => {}
                    _ = wanted.wait_for(|wanted| *wanted > 0) => {}
                }
            };
            // Making an instance runs the guest's start functions; the epoch
            // has a computing one let go of the thread, so this ends it too.
            let Some(made) = within(deadline, self.pre.instantiate_async(&mut store)).await else {
                return Err(Error::msg("the instance was not made within the time a request may take"));
            };
            let proxy = made?;
            let shared = matches!(self.pre, ProxyPre::P3(_));
            let taken = Arc::new(Mutex::new(Taken { latest: Instant::now(), overdue: Vec::new() }));
            let expiration = Expiry { deadline, timer: None, leave: Box::pin(leave), taken: taken.clone() };
            Ok(Instance { store, proxy, view: |ctx| ctx.http(), expiration, state: OneInstance { shared, deadline, taken, _one: one } })
        }
    }

    /// A request's place among those in flight, held by its response's body and
    /// by the instance that computes it, whichever lasts longer.
    type Place = Arc<tokio::sync::OwnedSemaphorePermit>;

    /// What an instance has taken on: when its latest request came, and the
    /// places of those past their deadline, which it may still compute for and
    /// so keeps until it is dropped.
    struct Taken {
        latest: Instant,
        overdue: Vec<Place>,
    }

    struct OneInstance {
        shared: bool,
        deadline: Option<Duration>,
        taken: Arc<Mutex<Taken>>,
        _one: tokio::sync::OwnedSemaphorePermit,
    }

    impl WorkerState for OneInstance {
        type StoreData = ComponentCtx;
        type RequestData = Place;

        fn should_accept_request(&self, _concurrent: usize, total: usize) -> ShouldAccept {
            if self.shared || total == 0 { ShouldAccept::Yes } else { ShouldAccept::Never }
        }

        /// The returned future ending is the request's deadline passing. It is
        /// dropped when the guest is done with the request, and its place with it.
        fn on_request_start(&self, _: wasmtime::StoreContextMut<'_, ComponentCtx>, place: Place, _: wasmtime::component::TaskGroupId) -> Pin<Box<dyn Future<Output = ()> + 'static + Send + Sync>> {
            let (deadline, taken) = (self.deadline, self.taken.clone());
            taken.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).latest = Instant::now();
            Box::pin(async move {
                match deadline {
                    Some(limit) => tokio::time::sleep(limit).await,
                    None => std::future::pending().await,
                }
                taken.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).overdue.push(place);
            })
        }

        fn drop(&self, _: Store<ComponentCtx>, result: wasmtime::Result<()>) {
            if let Err(error) = result {
                eprintln!("wasmhost.serve: an instance ended: {error:#}");
            }
        }
    }

    /// Drops an instance once the time its latest request may take has passed,
    /// from outside its own event loop, whether it still answers or has work
    /// left after it: a guest whose client was told 500 does not compute on.
    /// Without a deadline it is kept until that work is done. An idle one is
    /// kept until the service stops or another instance needs its place.
    struct Expiry {
        deadline: Option<Duration>,
        leave: Pin<Box<dyn Future<Output = ()> + Send + Sync>>,
        taken: Arc<Mutex<Taken>>,
        timer: Option<Pin<Box<tokio::time::Sleep>>>,
    }

    impl WorkerExpiration for Expiry {
        fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>, status: WorkerStatus, start: Instant) -> Poll<()> {
            let this = self.get_mut();
            let since = match status {
                WorkerStatus::Idle => return this.leave.as_mut().poll(cx),
                WorkerStatus::Requests => start,
                WorkerStatus::PostReturn => this.taken.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).latest,
            };
            match this.deadline {
                Some(limit) => this.timer.insert(Box::pin(tokio::time::sleep_until((since + limit + GRACE).into()))).as_mut().poll(cx),
                None => Poll::Pending,
            }
        }
    }

    /// A site being served. Its questions are answered by as many of the
    /// program's threads as ask for the next one.
    pub struct Service {
        asks: Mutex<mpsc::Receiver<Message>>,
        told: mpsc::Sender<Message>,
        _task: wasmtime_wasi::runtime::AbortOnDropJoinHandle<()>,
    }

    impl Service {
        /// The next question, or `None` once the service has stopped. One
        /// thread waits on the queue at a time and the others for it.
        pub fn next(&self) -> Option<(Call, tokio::sync::oneshot::Sender<Answer>)> {
            match self.asks.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).recv() {
                Ok(Message::Ask(call, reply)) => Some((call, reply)),
                Ok(Message::Done(_)) | Err(_) => {
                    // For the next thread that waits.
                    let _ = self.told.send(stopped());
                    None
                }
            }
        }
    }

    /// The end of a service, on the queue its questions come by.
    fn stopped() -> Message {
        Message::Done(Err(NotRun::Because("wasmhost.serve: the service has stopped".to_string())))
    }

    /// What answers one connection's requests.
    #[derive(Clone)]
    struct Answerer {
        handler: ProxyHandler<Serving>,
        bound: SocketAddr,
        /// The places of the requests in flight: one more waits for one.
        places: Arc<tokio::sync::Semaphore>,
        /// How long it may wait, the time a request may take.
        patience: Option<Duration>,
    }

    /// Serves `site` until a stop signal: accepting ends, and the requests in
    /// flight are answered first. `net` is the policy's two switches, sockets
    /// and lookups.
    pub fn serve(site: Site, net: (bool, bool), signals: Signals) -> Service {
        let Site { listener, bound, keep_alive, places, mut serving, asks, told } = site;
        let (stopping, done) = (serving.stopping.clone(), told.clone());
        serving.net = net;
        let task = wasmtime_wasi::runtime::spawn(async move {
            let patience = serving.deadline();
            let answerer = Answerer { handler: ProxyHandler::new(serving), bound, places: Arc::new(tokio::sync::Semaphore::new(places)), patience };
            if let Err(error) = take_requests(listener, keep_alive, answerer, signals).await {
                eprintln!("wasmhost.serve: {error}");
            }
            let _ = stopping.send(true);
            let _ = done.send(stopped());
        });
        Service { asks: Mutex::new(asks), told, _task: task }
    }

    async fn take_requests(listener: std::net::TcpListener, keep_alive: bool, answerer: Answerer, signals: Signals) -> std::io::Result<()> {
        let listener = tokio::net::TcpListener::from_std(listener)?;
        let (stopping, stop) = tokio::sync::watch::channel(false);
        let mut connections = tokio::task::JoinSet::new();
        let mut http = hyper::server::conn::http1::Builder::new();
        http.keep_alive(keep_alive).timer(HeadTimer).header_read_timeout(HEAD);
        let mut stopped = std::pin::pin!(signalled(signals, 1));
        loop {
            tokio::select! {
                accepted = listener.accept() => {
                    let Ok((stream, _)) = accepted else {
                        // Out of descriptors and the like: do not spin.
                        tokio::time::sleep(Duration::from_millis(10)).await;
                        continue;
                    };
                    let _ = stream.set_nodelay(true);
                    let (answerer, http, mut stop) = (answerer.clone(), http.clone(), stop.clone());
                    connections.spawn(async move {
                        let service = hyper::service::service_fn(move |request| respond(answerer.clone(), request));
                        let io = wasmtime_wasi_http::io::TokioIo::new(stream);
                        let mut connection = std::pin::pin!(http.serve_connection(io, service));
                        tokio::select! {
                            _ = &mut connection => return,
                            _ = stop.wait_for(|stopping| *stopping) => connection.as_mut().graceful_shutdown(),
                        }
                        let _ = connection.await;
                    });
                }
                _ = connections.join_next(), if !connections.is_empty() => {}
                _ = &mut stopped => break,
            }
        }
        drop(listener);
        let _ = stopping.send(true);
        // A second signal does not wait for them, nor does the service wait
        // longer than a request may take.
        let drain = answerer.patience.map_or(DRAIN, |limit| limit + GRACE);
        tokio::select! {
            _ = async { while connections.join_next().await.is_some() {} } => return Ok(()),
            _ = signalled(signals, 2) => {}
            _ = tokio::time::sleep(drain) => {}
        }
        loop {
            (signals.force)();
            tokio::time::sleep(LOOK).await;
        }
    }

    /// Waits until `n` stop signals have arrived.
    async fn signalled(signals: Signals, n: usize) {
        while (signals.arrived)() < n {
            tokio::time::sleep(LOOK).await;
        }
    }

    /// The sleeps hyper's deadline for a request's head is kept with.
    struct HeadTimer;

    struct HeadSleep(Pin<Box<tokio::time::Sleep>>);

    impl Future for HeadSleep {
        type Output = ();

        fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
            self.0.as_mut().poll(cx)
        }
    }

    impl hyper::rt::Sleep for HeadSleep {}

    impl hyper::rt::Timer for HeadTimer {
        fn sleep(&self, duration: Duration) -> Pin<Box<dyn hyper::rt::Sleep>> {
            Box::pin(HeadSleep(Box::pin(tokio::time::sleep(duration))))
        }

        fn sleep_until(&self, deadline: Instant) -> Pin<Box<dyn hyper::rt::Sleep>> {
            Box::pin(HeadSleep(Box::pin(tokio::time::sleep_until(deadline.into()))))
        }

        fn reset(&self, sleep: &mut Pin<Box<dyn hyper::rt::Sleep>>, deadline: Instant) {
            match sleep.as_mut().downcast_mut_pin::<HeadSleep>() {
                Some(mut sleep) => sleep.0.as_mut().reset(deadline.into()),
                None => *sleep = self.sleep_until(deadline),
            }
        }
    }

    /// A response's body, with the place its request has.
    struct Placed {
        body: WasiBody,
        _place: Place,
    }

    impl hyper::body::Body for Placed {
        type Data = Bytes;
        type Error = HttpError;

        fn poll_frame(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Result<hyper::body::Frame<Bytes>, HttpError>>> {
            Pin::new(&mut self.body).poll_frame(cx)
        }

        fn is_end_stream(&self) -> bool {
            self.body.is_end_stream()
        }

        fn size_hint(&self) -> hyper::body::SizeHint {
            self.body.size_hint()
        }
    }

    /// One request through the guest. A request line carries a path only and
    /// `wasi:http` wants a whole URL, so the scheme and the authority are
    /// filled in: from `Host`, or from the listening address without one.
    async fn respond(answerer: Answerer, request: hyper::Request<hyper::body::Incoming>) -> Result<hyper::Response<WasiBody>, std::convert::Infallible> {
        let Answerer { handler, bound, places, patience } = answerer;
        let place = match (places.clone().try_acquire_owned(), patience) {
            (Ok(place), _) => Some(place),
            (Err(_), Some(limit)) => tokio::time::timeout(limit, places.acquire_owned()).await.ok().and_then(Result::ok),
            (Err(_), None) => places.acquire_owned().await.ok(),
        };
        let Some(place) = place.map(Place::new) else { return Ok(empty(http::StatusCode::SERVICE_UNAVAILABLE)) };
        let (mut parts, body) = request.into_parts();
        if parts.uri.scheme().is_none() {
            let authority = parts.headers.get(http::header::HOST).and_then(|host| host.to_str().ok()).map(str::to_owned).unwrap_or_else(|| bound.to_string());
            let target = parts.uri.path_and_query().map_or("/", |target| target.as_str()).to_owned();
            if let Ok(uri) = http::Uri::builder().scheme("http").authority(authority).path_and_query(target).build() {
                parts.uri = uri;
            }
        }
        let body = body.map_err(HttpError::from).boxed_unsync();
        Ok(match handler.handle(place.clone(), http::Request::from_parts(parts, body)).await {
            // The place is given up with the last of the body, unless the
            // guest is still at it.
            Ok(response) => response.map(|body| Placed { body, _place: place }.boxed_unsync()),
            Err(error) if error.downcast_ref::<InstantiationError<Place>>().is_some_and(|failed| failed.error.is::<NoneFree>()) => empty(http::StatusCode::SERVICE_UNAVAILABLE),
            Err(error) => {
                eprintln!("wasmhost.serve: a request failed: {error:#}");
                empty(http::StatusCode::INTERNAL_SERVER_ERROR)
            }
        })
    }

    fn empty(status: http::StatusCode) -> hyper::Response<WasiBody> {
        let body = http_body_util::Empty::<Bytes>::new().map_err(|never| match never {}).boxed_unsync();
        let mut response = hyper::Response::new(body);
        *response.status_mut() = status;
        response
    }

    /// The sites listened on and not yet served, by the number the program
    /// holds one by.
    static SITES: LazyLock<Mutex<HashMap<i64, Site>>> = LazyLock::new(Default::default);

    /// Keeps `site` for the program, and the number it is found by.
    pub fn keep_site(site: Site) -> i64 {
        static NEXT: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(1);
        let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        SITES.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).insert(id, site);
        id
    }

    /// Serves the site kept under `id`; a site is served once.
    pub fn serve_kept(id: i64, net: (bool, bool), signals: Signals) -> Result<Service, String> {
        let site = SITES.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).remove(&id);
        site.map(|site| serve(site, net, signals)).ok_or_else(|| "wasmhost.serve: this site is served already".to_string())
    }
