// wasmhost_core's network: the guest's name lookups and outgoing wasi:http
// requests, each answered by the run's policy (#5136). `include!`d inside
// wasmhost_core.rs's `almide_wasmhost` module, so it shares that module's
// imports and types; inlined at embed time like every runtime `include!`.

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
            p2_lookup::ask_while_waiting(linker)?;
        }
        linker.allow_shadowing(false);
        Ok(())
    }

    mod p2_lookup {
        use wasmtime_wasi::p2::bindings::sockets::ip_name_lookup::{self, HostResolveAddressStream, ResolveAddressStream};
        use wasmtime_wasi::p2::bindings::sockets::network::{self, ErrorCode, IpAddress, Network};
        use wasmtime_wasi::p2::{DynPollable, SocketError};

        use super::{view, Answer, Call, ComponentCtx, ComponentLinker, IpAddr, Resource, View};

        /// Puts the lookup itself in place of the interface's, which is a
        /// plain call in wasmtime's bindings: it waits for the policy's
        /// answer, and the thread it would hold may be the one to answer.
        pub fn ask_while_waiting(linker: &mut ComponentLinker<ComponentCtx>) -> wasmtime::Result<()> {
            let mut interface = linker.instance("wasi:sockets/ip-name-lookup@0.2.12")?;
            interface.func_wrap_async("resolve-addresses", |mut store: wasmtime::StoreContextMut<'_, ComponentCtx>, (network, name): (Resource<Network>, String)| {
                Box::new(async move {
                    let asker = store.data().outgoing.asker.clone();
                    let answer = match asker {
                        Some(asker) => asker.ask(Call::Lookup(name)).await.ok(),
                        None => None,
                    };
                    let Some(Answer::Addresses(Some(addresses))) = answer else { return Ok((Err(ErrorCode::AccessDenied),)) };
                    let mut view = view(store.data_mut());
                    Ok((match view.told(network, addresses) {
                        Ok(stream) => Ok(stream),
                        Err(error) => Err(network::Host::convert_error_code(&mut view, error)?),
                    },))
                })
            })
        }

        impl View<'_> {
            /// wasmtime answers an address written out itself, at once; the
            /// stream it makes is the guest's handle, and the addresses it
            /// hands out are the policy's.
            fn told(&mut self, network: Resource<Network>, addresses: Vec<IpAddr>) -> Result<Resource<ResolveAddressStream>, SocketError> {
                let stream = ip_name_lookup::Host::resolve_addresses(&mut self.sockets, network, "0.0.0.0".to_string())?;
                self.answers.insert(stream.rep(), addresses.into_iter().collect());
                Ok(stream)
            }
        }

        impl ip_name_lookup::Host for View<'_> {
            /// Replaced by [`ask_while_waiting`]; refused if ever reached.
            fn resolve_addresses(&mut self, _: Resource<Network>, _: String) -> Result<Resource<ResolveAddressStream>, SocketError> {
                Err(ErrorCode::AccessDenied.into())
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

    /// The request a policy decided on: who to report to, what it saw.
    struct Asked<'a> {
        asker: &'a Asker,
        head: &'a Arc<Head>,
        seen: &'a Arc<Seen>,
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
                Reply::Forward { addresses, headers, keep, replace } => {
                    let body = match (read.take(), body.take()) {
                        (Some(bytes), _) => whole(bytes),
                        (None, Some(stream)) => stream,
                        (None, None) => return Err(HttpError::HttpRequestDenied),
                    };
                    parts.headers = header_map(&headers)?;
                    if !replace.is_empty() {
                        ask_plain(&mut parts.headers);
                    }
                    let request = http::Request::from_parts(parts, body);
                    return forward(Asked { asker: &asker, head: &head, seen: &seen }, request, options, &addresses, keep, Arc::new(replace)).await;
                }
            }
        }
    }

    /// Sends a request the policy let go, to the addresses it gave, and
    /// reports what became of it. From here on the response is the one with
    /// `replace` done.
    async fn forward(asked: Asked<'_>, request: http::Request<WasiBody>, options: Option<RequestOptions>, addresses: &[IpAddr], keep: bool, replace: Arc<Replacements>) -> Sending {
        let Asked { asker, head, seen } = asked;
        let sent = send(request, options, addresses, head.port).await;
        let (response, io, address) = match sent.and_then(|(response, io, address)| Ok((replace_in(response, replace)?, io, address))) {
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
            let config = tls_offer::https_client_config(rustls::RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.into() })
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
