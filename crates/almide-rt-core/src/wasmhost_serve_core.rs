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

    use wasmtime_wasi_http::handler::{HandlerState, Instance, ProxyHandler, ProxyPre, ShouldAccept, WorkerExpiration, WorkerState, WorkerStatus};

    /// How long past its deadline a request's instance may live before it is
    /// dropped from outside its own event loop.
    const GRACE: Duration = Duration::from_millis(250);

    /// How long the requests in flight may take once the service is stopping,
    /// when they have no deadline of their own (`http.serve`'s).
    const DRAIN: Duration = Duration::from_secs(30);

    /// A component bound to its address, not yet served.
    pub struct Site {
        listener: std::net::TcpListener,
        bound: SocketAddr,
        keep_alive: bool,
        serving: Serving,
        asks: mpsc::Receiver<Message>,
        told: mpsc::Sender<Message>,
    }

    impl Site {
        pub fn port(&self) -> u16 {
            self.bound.port()
        }
    }

    /// Compiles and links `bytes` and binds `host`, an IP address, and `port`
    /// (0: one the system picks).
    pub fn listen(bytes: &[u8], mut settings: Settings, host: &str, port: i64, keep_alive: bool) -> Result<Site, String> {
        let ip: IpAddr = host.parse().map_err(|_| format!("wasmhost.listen: the host is not an IP address: {host}"))?;
        let port = u16::try_from(port).map_err(|_| format!("wasmhost.listen: {port} is not a port"))?;
        if !is_component(bytes) {
            return Err("wasmhost.listen: a core module has no wasi:http handler to serve".to_string());
        }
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
        Ok(Site { listener, bound, keep_alive, serving: Serving { engine, pre, settings, net: (false, false), asker: Asker::Waiting(told.clone()), stopping }, asks, told })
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
    }

    impl Serving {
        fn deadline(&self) -> Option<Duration> {
            (self.settings.timeout_ms > 0).then(|| Duration::from_millis(self.settings.timeout_ms))
        }
    }

    impl HandlerState for Serving {
        type StoreData = ComponentCtx;
        type WorkerExpiration = Expiry;
        type WorkerState = OneInstance;

        async fn instantiate(&self) -> wasmtime::Result<Instance<ComponentCtx, Expiry, OneInstance>> {
            let given = given(&self.settings, Input::Closed, None, Some(self.net), Some(self.asker.clone())).map_err(Error::msg)?;
            let mut store = Store::new(&self.engine, component_ctx(given, &self.settings));
            store.limiter(|ctx| &mut ctx.limits);
            if self.settings.fuel > 0 {
                store.set_fuel(self.settings.fuel)?;
            }
            let deadline = self.deadline();
            if deadline.is_some() {
                store.epoch_deadline_async_yield_and_update(1);
            }
            let mut stopping = self.stopping.subscribe();
            let stopped = async move {
                let _ = stopping.wait_for(|stopping| *stopping).await;
            };
            let proxy = self.pre.instantiate_async(&mut store).await?;
            let shared = matches!(self.pre, ProxyPre::P3(_));
            Ok(Instance { store, proxy, view: |ctx| ctx.http(), expiration: Expiry { deadline, timer: None, stopped: Box::pin(stopped) }, state: OneInstance { shared, deadline } })
        }
    }

    struct OneInstance {
        shared: bool,
        deadline: Option<Duration>,
    }

    impl WorkerState for OneInstance {
        type StoreData = ComponentCtx;
        type RequestData = ();

        fn should_accept_request(&self, _concurrent: usize, total: usize) -> ShouldAccept {
            if self.shared || total == 0 { ShouldAccept::Yes } else { ShouldAccept::Never }
        }

        /// The returned future ending is the request's deadline passing.
        fn on_request_start(&self, _: wasmtime::StoreContextMut<'_, ComponentCtx>, _: (), _: wasmtime::component::TaskGroupId) -> Pin<Box<dyn Future<Output = ()> + 'static + Send + Sync>> {
            match self.deadline {
                Some(limit) => Box::pin(tokio::time::sleep(limit)),
                None => Box::pin(std::future::pending()),
            }
        }

        fn drop(&self, _: Store<ComponentCtx>, result: wasmtime::Result<()>) {
            if let Err(error) = result {
                eprintln!("wasmhost.serve: an instance ended: {error:#}");
            }
        }
    }

    /// Drops an instance whose requests are all past their deadline, from
    /// outside its own event loop. Without a deadline an instance is kept, and
    /// an idle one is until the service stops.
    struct Expiry {
        deadline: Option<Duration>,
        stopped: Pin<Box<dyn Future<Output = ()> + Send + Sync>>,
        timer: Option<Pin<Box<tokio::time::Sleep>>>,
    }

    impl WorkerExpiration for Expiry {
        fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>, status: WorkerStatus, start: Instant) -> Poll<()> {
            let this = self.get_mut();
            match (status, this.deadline) {
                (WorkerStatus::Requests, Some(limit)) => this.timer.insert(Box::pin(tokio::time::sleep_until((start + limit + GRACE).into()))).as_mut().poll(cx),
                (WorkerStatus::Idle, _) => this.stopped.as_mut().poll(cx),
                _ => Poll::Pending,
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

    /// Serves `site` until a stop signal: accepting ends, and the requests in
    /// flight are answered first. `net` is the policy's two switches, sockets
    /// and lookups.
    pub fn serve(site: Site, net: (bool, bool)) -> Service {
        let Site { listener, bound, keep_alive, mut serving, asks, told } = site;
        let (stopping, done) = (serving.stopping.clone(), told.clone());
        serving.net = net;
        let task = wasmtime_wasi::runtime::spawn(async move {
            let drain = serving.deadline().map_or(DRAIN, |limit| limit + GRACE);
            if let Err(error) = take_requests(listener, bound, keep_alive, ProxyHandler::new(serving), drain).await {
                eprintln!("wasmhost.serve: {error}");
            }
            let _ = stopping.send(true);
            let _ = done.send(stopped());
        });
        Service { asks: Mutex::new(asks), told, _task: task }
    }

    async fn take_requests(listener: std::net::TcpListener, bound: SocketAddr, keep_alive: bool, handler: ProxyHandler<Serving>, drain: Duration) -> std::io::Result<()> {
        let listener = tokio::net::TcpListener::from_std(listener)?;
        let (stopping, stop) = tokio::sync::watch::channel(false);
        let mut connections = tokio::task::JoinSet::new();
        let mut stopped = std::pin::pin!(stop_signal());
        loop {
            tokio::select! {
                accepted = listener.accept() => {
                    let Ok((stream, _)) = accepted else {
                        // Out of descriptors and the like: do not spin.
                        tokio::time::sleep(Duration::from_millis(10)).await;
                        continue;
                    };
                    let _ = stream.set_nodelay(true);
                    let (handler, mut stop) = (handler.clone(), stop.clone());
                    connections.spawn(async move {
                        let service = hyper::service::service_fn(move |request| respond(handler.clone(), request, bound));
                        let io = wasmtime_wasi_http::io::TokioIo::new(stream);
                        let mut connection = std::pin::pin!(hyper::server::conn::http1::Builder::new().keep_alive(keep_alive).serve_connection(io, service));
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
        // A second signal does not wait for them.
        tokio::select! {
            _ = tokio::time::timeout(drain, async { while connections.join_next().await.is_some() {} }) => {}
            _ = stop_signal() => {}
        }
        Ok(())
    }

    /// SIGTERM or SIGINT (Ctrl-C).
    async fn stop_signal() {
        #[cfg(unix)]
        {
            use tokio::signal::unix::{signal, SignalKind};
            if let (Ok(mut terminate), Ok(mut interrupt)) = (signal(SignalKind::terminate()), signal(SignalKind::interrupt())) {
                tokio::select! {
                    _ = terminate.recv() => {}
                    _ = interrupt.recv() => {}
                }
                return;
            }
        }
        let _ = tokio::signal::ctrl_c().await;
    }

    /// One request through the guest. A request line carries a path only and
    /// `wasi:http` wants a whole URL, so the scheme and the authority are
    /// filled in: from `Host`, or from the listening address without one.
    async fn respond(handler: ProxyHandler<Serving>, request: hyper::Request<hyper::body::Incoming>, bound: SocketAddr) -> Result<hyper::Response<WasiBody>, std::convert::Infallible> {
        let (mut parts, body) = request.into_parts();
        if parts.uri.scheme().is_none() {
            let authority = parts.headers.get(http::header::HOST).and_then(|host| host.to_str().ok()).map(str::to_owned).unwrap_or_else(|| bound.to_string());
            let target = parts.uri.path_and_query().map_or("/", |target| target.as_str()).to_owned();
            if let Ok(uri) = http::Uri::builder().scheme("http").authority(authority).path_and_query(target).build() {
                parts.uri = uri;
            }
        }
        let body = body.map_err(HttpError::from).boxed_unsync();
        Ok(match handler.handle((), http::Request::from_parts(parts, body)).await {
            Ok(response) => response,
            Err(error) => {
                eprintln!("wasmhost.serve: a request failed: {error:#}");
                let empty = http_body_util::Empty::<Bytes>::new().map_err(|never| match never {}).boxed_unsync();
                let mut response = hyper::Response::new(empty);
                *response.status_mut() = http::StatusCode::INTERNAL_SERVER_ERROR;
                response
            }
        })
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
    pub fn serve_kept(id: i64, net: (bool, bool)) -> Result<Service, String> {
        let site = SITES.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).remove(&id);
        site.map(|site| serve(site, net)).ok_or_else(|| "wasmhost.serve: this site is served already".to_string())
    }
