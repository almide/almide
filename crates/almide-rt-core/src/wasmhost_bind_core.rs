// wasmhost_core's binds: a bind the guest asks for is decided by the run's
// policy, which may make it at another address, and the guest is told the
// address it asked for (#5197). `include!`d inside wasmhost_core.rs's
// `almide_wasmhost` module, so it shares that module's imports and types;
// inlined at embed time like every runtime `include!`.
//
// Four functions of wasmtime's own sockets are replaced: bind and the local
// address, for TCP and UDP, in WASI 0.2 and in 0.3. Each asks or tells the
// policy's side of it and leaves the socket to wasmtime's. Should a wasmtime
// rename what is replaced here, wasmtime's own bind runs: it asks the same
// policy through the address check, which refuses a bind it would have to
// move, so nothing is ever opened at an address the policy did not give.

    /// What the policy decides about one socket use.
    pub enum SocketReply {
        Deny,
        Allow,
        /// A bind, made at this address instead.
        BindAt(SocketAddr),
    }

    /// The [`SocketReply`] a policy function's answer stands for: kind (0
    /// deny, 1 allow, 2 bind at the address and port). An address that is
    /// none, or a port past 65535, denies.
    pub fn socket_reply_of(kind: i64, address: &str, port: i64) -> SocketReply {
        let address = address.trim_start_matches('[').trim_end_matches(']').parse::<IpAddr>();
        match (kind, address, u16::try_from(port)) {
            (1, _, _) => SocketReply::Allow,
            (2, Ok(address), Ok(port)) => SocketReply::BindAt(SocketAddr::new(address, port)),
            _ => SocketReply::Deny,
        }
    }

    /// A bind made somewhere else than asked.
    struct Moved {
        used: &'static str,
        at: SocketAddr,
        asked: SocketAddr,
    }

    /// The socket uses of one run: each asked of its policy, and the binds
    /// the policy moved.
    struct Binds {
        asker: Asker,
        /// Binds decided and being made: wasmtime asks its address check
        /// about each once more, and is answered from here.
        decided: Mutex<Vec<(&'static str, SocketAddr)>>,
        moved: Mutex<Vec<Moved>>,
    }

    fn held<T>(of: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
        of.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    impl Binds {
        fn new(asker: Asker) -> Binds {
            Binds { asker, decided: Mutex::default(), moved: Mutex::default() }
        }

        /// Whether a bind at `at` was decided already; it is answered once.
        fn take_decided(&self, used: &'static str, at: SocketAddr) -> bool {
            let mut decided = held(&self.decided);
            let found = decided.iter().position(|bind| *bind == (used, at));
            found.map(|i| decided.swap_remove(i)).is_some()
        }

        /// wasmtime's address check. A use it makes itself (the implicit bind
        /// of a connect, a listen, a datagram) is allowed or not: there is no
        /// bind of the guest's to move.
        fn check(&self, used: &'static str, at: SocketAddr) -> Pin<Box<dyn Future<Output = bool> + Send + Sync>> {
            if self.take_decided(used, at) {
                return Box::pin(async { true });
            }
            let answer = self.asker.ask(Call::Socket(used, at));
            Box::pin(async move { matches!(answer.await, Ok(Answer::Socket(SocketReply::Allow))) })
        }

        /// Where a bind the guest asks for is made; `None` is refused.
        async fn place(&self, used: &'static str, asked: SocketAddr) -> Option<SocketAddr> {
            match self.asker.ask(Call::Socket(used, asked)).await {
                Ok(Answer::Socket(SocketReply::Allow)) => Some(asked),
                Ok(Answer::Socket(SocketReply::BindAt(at))) => Some(at),
                _ => None,
            }
        }

        /// A bind asked for at `asked` was made, and is at `at`.
        fn made(&self, used: &'static str, asked: SocketAddr, placed: SocketAddr, at: SocketAddr) {
            let mut moved = held(&self.moved);
            moved.retain(|bind| (bind.used, bind.at) != (used, at));
            if placed != asked {
                moved.push(Moved { used, at, asked });
            }
        }

        /// The local address the guest is told for a socket at `local`: of a
        /// moved bind, or of a connection that came in through one, the
        /// address the guest asked for. What it left open is filled in as it
        /// would have been: port 0 is the port the socket got, and a
        /// connection on every address has the one it came to.
        fn told(&self, used: &'static str, local: SocketAddr, connected: bool) -> SocketAddr {
            let moved = held(&self.moved);
            let through = |bind: &&Moved| bind.used == used && bind.at.port() == local.port() && (bind.at.ip() == local.ip() || bind.at.ip().is_unspecified());
            let Some(Moved { asked, .. }) = moved.iter().rev().find(through) else { return local };
            let mut told = *asked;
            if told.port() == 0 {
                told.set_port(local.port());
            }
            if connected && told.ip().is_unspecified() {
                told.set_ip(local.ip());
            }
            told
        }
    }

    /// Replaces the bind and the local address of one kind of socket in one
    /// version of WASI: the interface, its two functions, the use a bind is
    /// asked as, the host trait and its methods, and the error's converter.
    macro_rules! replace_binds {
        ($linker:ident, $interface:literal, $used:literal, $socket:ty, $host:path, $convert:path, $address:ty,
         $bind:literal => $bind_fn:ident($($network:ident: $network_ty:ty)?), $local:literal => $local_fn:ident, $remote_fn:ident) => {{
            use $convert as Errors;
            use $host as Sockets;
            let mut interface = $linker.instance($interface)?;
            interface.func_wrap_async($bind, |mut store: wasmtime::StoreContextMut<'_, ComponentCtx>, (this, $($network,)? address): (Resource<$socket>, $(Resource<$network_ty>,)? $address)| {
                Box::new(async move {
                    let ctx = store.data_mut();
                    let binds = ctx.binds.clone();
                    let (rep, asked) = (this.rep(), SocketAddr::from(address));
                    let placed = match &binds {
                        Some(binds) => binds.place($used, asked).await,
                        None => Some(asked),
                    };
                    let Some(placed) = placed else { return Ok((Err(ErrorCode::AccessDenied),)) };
                    if let Some(binds) = &binds {
                        held(&binds.decided).push(($used, placed));
                    }
                    let bound = Sockets::$bind_fn(&mut ctx.sockets(), this, $($network,)? placed.into()).await;
                    if let Some(binds) = &binds {
                        // Left when wasmtime refused the bind before its check.
                        binds.take_decided($used, placed);
                        if bound.is_ok() {
                            if let Ok(at) = Sockets::$local_fn(&mut ctx.sockets(), Resource::new_borrow(rep)) {
                                binds.made($used, asked, placed, at.into());
                            }
                        }
                    }
                    Ok((match bound {
                        Ok(()) => Ok(()),
                        Err(error) => Err(Errors::convert_error_code(&mut ctx.sockets(), error)?),
                    },))
                })
            })?;
            interface.func_wrap($local, |mut store: wasmtime::StoreContextMut<'_, ComponentCtx>, (this,): (Resource<$socket>,)| {
                let ctx = store.data_mut();
                let rep = this.rep();
                match Sockets::$local_fn(&mut ctx.sockets(), this) {
                    Ok(local) => {
                        let connected = Sockets::$remote_fn(&mut ctx.sockets(), Resource::new_borrow(rep)).is_ok();
                        let local = SocketAddr::from(local);
                        let told = ctx.binds.as_ref().map_or(local, |binds| binds.told($used, local, connected));
                        Ok((Ok(<$address>::from(told)),))
                    }
                    Err(error) => Ok((Err(Errors::convert_error_code(&mut ctx.sockets(), error)?),)),
                }
            })?;
        }};
    }

    /// Puts the policy's binds in place of wasmtime's.
    fn guard_binds(linker: &mut ComponentLinker<ComponentCtx>, p3: bool) -> wasmtime::Result<()> {
        linker.allow_shadowing(true);
        if p3 {
            use wasmtime_wasi::p3::bindings::sockets::types::{self, ErrorCode, IpSocketAddress};
            replace_binds!(linker, "wasi:sockets/types@0.3.0", "TcpBind", types::TcpSocket, types::HostTcpSocket, types::Host, IpSocketAddress,
                "[method]tcp-socket.bind" => bind(), "[method]tcp-socket.get-local-address" => get_local_address, get_remote_address);
            replace_binds!(linker, "wasi:sockets/types@0.3.0", "UdpBind", types::UdpSocket, types::HostUdpSocket, types::Host, IpSocketAddress,
                "[method]udp-socket.bind" => bind(), "[method]udp-socket.get-local-address" => get_local_address, get_remote_address);
        } else {
            use wasmtime_wasi::p2::bindings::sockets::network::{self, ErrorCode, IpSocketAddress, Network};
            use wasmtime_wasi::p2::bindings::sockets::{tcp, udp};
            replace_binds!(linker, "wasi:sockets/tcp@0.2.12", "TcpBind", tcp::TcpSocket, tcp::HostTcpSocket, network::Host, IpSocketAddress,
                "[method]tcp-socket.start-bind" => start_bind(network: Network), "[method]tcp-socket.local-address" => local_address, remote_address);
            replace_binds!(linker, "wasi:sockets/udp@0.2.12", "UdpBind", udp::UdpSocket, udp::HostUdpSocket, network::Host, IpSocketAddress,
                "[method]udp-socket.start-bind" => start_bind(network: Network), "[method]udp-socket.local-address" => local_address, remote_address);
        }
        linker.allow_shadowing(false);
        Ok(())
    }
