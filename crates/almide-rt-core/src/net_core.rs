include!("net_error_core.rs");

#[derive(Default)]
pub struct AlmideNetTables {
    streams: std::vec::Vec<Option<std::net::TcpStream>>,
    listeners: std::vec::Vec<Option<std::net::TcpListener>>,
    udps: std::vec::Vec<Option<std::net::UdpSocket>>,
}

fn almide_net_slot<T: AlmideNetSlotKind>(v: &mut std::vec::Vec<Option<T>>, x: T) -> i64 {
    let h = match v.iter().position(|s| s.is_none()) {
        Some(i) => {
            v[i] = Some(x);
            i as i64
        }
        None => {
            v.push(Some(x));
            (v.len() - 1) as i64
        }
    };
    almide_net_note(T::opened(h));
    h
}

/// A handle an `http.serve` handler opened (#4203).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlmideNetOpened {
    Stream(i64),
    Listener(i64),
    Udp(i64),
}

/// Which table a slot belongs to.
pub trait AlmideNetSlotKind {
    fn opened(h: i64) -> AlmideNetOpened;
}

impl AlmideNetSlotKind for std::net::TcpStream {
    fn opened(h: i64) -> AlmideNetOpened {
        AlmideNetOpened::Stream(h)
    }
}

impl AlmideNetSlotKind for std::net::TcpListener {
    fn opened(h: i64) -> AlmideNetOpened {
        AlmideNetOpened::Listener(h)
    }
}

impl AlmideNetSlotKind for std::net::UdpSocket {
    fn opened(h: i64) -> AlmideNetOpened {
        AlmideNetOpened::Udp(h)
    }
}

thread_local! {
    static ALMIDE_NET_REQUEST: std::cell::RefCell<Option<std::vec::Vec<AlmideNetOpened>>> = const { std::cell::RefCell::new(None) };
}

fn almide_net_note(o: AlmideNetOpened) {
    ALMIDE_NET_REQUEST.with(|r| {
        if let Some(log) = r.borrow_mut().as_mut() {
            log.push(o);
        }
    });
}

/// Start recording this thread's opens (a handler call begins).
pub fn almide_net_request_begin() {
    ALMIDE_NET_REQUEST.with(|r| *r.borrow_mut() = Some(std::vec::Vec::new()));
}

/// Whether this thread is recording.
pub fn almide_net_request_active() -> bool {
    ALMIDE_NET_REQUEST.with(|r| r.borrow().is_some())
}

/// Stop recording; answers what this thread opened since the begin.
pub fn almide_net_request_end() -> std::vec::Vec<AlmideNetOpened> {
    ALMIDE_NET_REQUEST.with(|r| r.borrow_mut().take().unwrap_or_default())
}

fn almide_net_get<'a, T>(v: &'a mut [Option<T>], kind: &'static str, h: i64) -> Result<&'a mut T, String> {
    let i = usize::try_from(h).ok().filter(|i| *i < v.len()).ok_or_else(|| net_err_invalid_handle(kind, h))?;
    v[i].as_mut().ok_or_else(|| net_err_closed_handle(kind, h))
}

fn almide_net_len(f: &'static str, len: i64) -> Result<usize, String> {
    usize::try_from(len).map_err(|_| net_err_negative_len(f, len))
}

fn almide_net_look_up(host: &str, port: u16) -> std::io::Result<std::vec::Vec<std::net::SocketAddr>> {
    let ask = move |host: &str| std::net::ToSocketAddrs::to_socket_addrs(&(host, port)).map(|a| a.collect());
    if almide_rt_wait_until().is_none() {
        return ask(host);
    }
    let host = host.to_string();
    almide_rt_wait_off_thread(|| {}, move || ask(&host)).unwrap_or_else(|| Err(std::io::ErrorKind::TimedOut.into()))
}

fn almide_net_resolve(f: &'static str, host: &str, port: i64) -> Result<std::vec::Vec<std::net::SocketAddr>, String> {
    let head = format!("{f}({}:{port})", almide_rt_errtext_escape(host));
    let port = u16::try_from(port).map_err(|_| net_err_port_range(&head))?;
    let bare = host.strip_prefix('[').and_then(|h| h.strip_suffix(']')).unwrap_or(host);
    if let Ok(ip) = bare.parse::<std::net::IpAddr>() {
        return Ok(::std::vec![std::net::SocketAddr::new(ip, port)]);
    }
    match almide_net_look_up(bare, port) {
        Ok(addrs) => {
            if addrs.is_empty() { Err(net_err_unresolvable(&head, host)) } else { Ok(addrs) }
        }
        Err(_) => Err(net_err_unresolvable(&head, host)),
    }
}

pub fn almide_net_operand(operand: &str) -> (&str, std::vec::Vec<&str>) {
    match operand.split_once('\u{1e}') {
        Some((host, listed)) => (host, listed.split('\u{1f}').filter(|e| !e.is_empty()).collect()),
        None => (operand, std::vec::Vec::new()),
    }
}

fn almide_net_same_place(ip: std::net::IpAddr) -> std::net::IpAddr {
    match ip {
        std::net::IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(std::net::IpAddr::V6(v6), std::net::IpAddr::V4),
        v4 => v4,
    }
}

pub fn almide_net_excepted(addr: &std::net::SocketAddr, except: &[&str]) -> Option<String> {
    let ip = almide_net_same_place(addr.ip());
    except.iter().find_map(|entry| {
        let (host, port) = match entry.strip_prefix('[').and_then(|rest| rest.split_once(']')) {
            Some((host, tail)) => (host, tail.strip_prefix(':')),
            None => match entry.rsplit_once(':') {
                Some((host, port)) if !host.contains(':') && !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) => (host, Some(port)),
                _ => (*entry, None),
            },
        };
        let listed = almide_net_same_place(host.parse::<std::net::IpAddr>().ok()?);
        let same = listed == ip || (ip.is_unspecified() && listed.is_loopback());
        let port_same = port.is_none_or(|p| p.parse::<u16>().ok() == Some(addr.port()));
        (same && port_same).then(|| entry.to_string())
    })
}

fn almide_net_outbound(f: &'static str, operand: &str, port: i64) -> Result<std::vec::Vec<std::net::SocketAddr>, String> {
    let (host, except) = almide_net_operand(operand);
    let addrs = almide_net_resolve(f, host, port)?;
    match addrs.iter().find_map(|a| almide_net_excepted(a, &except).map(|entry| (a.ip(), entry))) {
        Some((ip, entry)) => Err(format!(
            "{f}({}:{port}): it resolves to `{ip}`, and `{entry}` is excepted by [permissions.except] net",
            almide_rt_errtext_escape(host)
        )),
        None => Ok(addrs),
    }
}

fn almide_net_each_out<T>(f: &'static str, operand: &str, port: i64, go: impl FnMut(&std::net::SocketAddr) -> std::io::Result<T>) -> Result<T, String> {
    let addrs = almide_net_outbound(f, operand, port)?;
    almide_net_try(f, almide_net_operand(operand).0, port, addrs, go)
}

fn almide_net_each<T>(f: &'static str, host: &str, port: i64, go: impl FnMut(&std::net::SocketAddr) -> std::io::Result<T>) -> Result<T, String> {
    let addrs = almide_net_resolve(f, host, port)?;
    almide_net_try(f, host, port, addrs, go)
}

fn almide_net_try<T>(
    f: &'static str,
    host: &str,
    port: i64,
    addrs: std::vec::Vec<std::net::SocketAddr>,
    mut go: impl FnMut(&std::net::SocketAddr) -> std::io::Result<T>,
) -> Result<T, String> {
    let mut last = None;
    for a in &addrs {
        match go(a) {
            Ok(x) => return Ok(x),
            Err(e) => last = Some(e),
        }
    }
    let head = format!("{f}({}:{port})", almide_rt_errtext_escape(host));
    Err(last.map_or_else(|| net_err_unresolvable(&head, host), |e| net_io_error_text(&head, &e)))
}

impl AlmideNetTables {
    fn stream(&mut self, h: i64) -> Result<&mut std::net::TcpStream, String> {
        almide_net_get(&mut self.streams, "TcpStream", h)
    }

    fn listener(&mut self, h: i64) -> Result<&mut std::net::TcpListener, String> {
        almide_net_get(&mut self.listeners, "TcpListener", h)
    }

    pub fn tcp_connect(&mut self, host: &str, port: i64) -> Result<i64, String> {
        let s = almide_net_each_out("tcp_connect", host, port, almide_net_dial)?;
        Ok(almide_net_slot(&mut self.streams, s))
    }

    pub fn tcp_listen(&mut self, host: &str, port: i64) -> Result<i64, String> {
        let l = almide_net_each("tcp_listen", host, port, |a| std::net::TcpListener::bind(a))?;
        Ok(almide_net_slot(&mut self.listeners, l))
    }

    pub fn tcp_local_port(&mut self, h: i64) -> Result<i64, String> {
        let l = self.listener(h)?;
        let a = l.local_addr().map_err(|e| net_io_error_text("tcp_local_port", &e))?;
        Ok(a.port() as i64)
    }

    pub fn tcp_accept(&mut self, h: i64) -> Result<i64, String> {
        let s = almide_net_accept(self.listener(h)?).map_err(|e| net_io_error_text("tcp_accept", &e))?;
        Ok(almide_net_slot(&mut self.streams, s))
    }

    pub fn tcp_read(&mut self, h: i64, len: i64) -> Result<AlmideList<u8>, String> {
        let n = almide_net_len("tcp_read", len)?;
        almide_net_read_once(self.stream(h)?, n, "tcp_read")
    }

    /// Read until `len` bytes arrived; EOF first is an err naming how many did.
    pub fn tcp_read_exact(&mut self, h: i64, len: i64) -> Result<AlmideList<u8>, String> {
        let n = almide_net_len("tcp_read_exact", len)?;
        let s = self.stream(h)?;
        let mut chunk = ::std::vec![0u8; n.min(ALMIDE_NET_READ_CHUNK)];
        let mut buf = AlmideList::new();
        while buf.len() < n {
            let want = (n - buf.len()).min(chunk.len());
            match std::io::Read::read(s, &mut chunk[..want]) {
                Ok(0) => return Err(net_err_short_read(buf.len(), len)),
                Ok(k) => buf.extend_from_slice(&chunk[..k]),
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => return Err(net_io_error_text("tcp_read_exact", &e)),
            }
        }
        Ok(buf)
    }

    /// One read bounded by `ms`; the stream's own timeout (`tcp_set_timeout`)
    /// is back in force afterwards.
    pub fn tcp_read_timeout(&mut self, h: i64, len: i64, ms: i64) -> Result<AlmideList<u8>, String> {
        let s = self.stream(h)?;
        let n = almide_net_len("tcp_read_timeout", len)?;
        if ms <= 0 {
            return Err(net_err_timeout_not_positive(ms));
        }
        let before = s.read_timeout().map_err(|e| net_io_error_text("tcp_read_timeout", &e))?;
        s.set_read_timeout(Some(std::time::Duration::from_millis(ms as u64)))
            .map_err(|e| net_io_error_text("tcp_read_timeout", &e))?;
        let r = almide_net_read_once(s, n, "tcp_read_timeout");
        let _ = s.set_read_timeout(before);
        r
    }

    pub fn tcp_write(&mut self, h: i64, data: &[u8]) -> Result<(), String> {
        let s = self.stream(h)?;
        almide_net_write_all(s, data).map_err(|e| net_io_error_text("tcp_write", &e))?;
        std::io::Write::flush(s).map_err(|e| net_io_error_text("tcp_write", &e))
    }

    /// The bytes readable now without waiting, at most 65536; 0 at EOF.
    pub fn tcp_available(&mut self, h: i64) -> Result<i64, String> {
        let s = self.stream(h)?;
        s.set_nonblocking(true).map_err(|e| net_io_error_text("tcp_available", &e))?;
        let mut buf = ::std::vec![0u8; 65536];
        let r = s.peek(&mut buf);
        let _ = s.set_nonblocking(false);
        match r {
            Ok(n) => Ok(n as i64),
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => Ok(0),
            Err(e) => Err(net_io_error_text("tcp_available", &e)),
        }
    }

    /// `ms <= 0` clears the timeout.
    pub fn tcp_set_timeout(&mut self, h: i64, ms: i64) -> Result<(), String> {
        let s = self.stream(h)?;
        let d = (ms > 0).then(|| std::time::Duration::from_millis(ms as u64));
        s.set_read_timeout(d).map_err(|e| net_io_error_text("tcp_set_timeout", &e))?;
        s.set_write_timeout(d).map_err(|e| net_io_error_text("tcp_set_timeout", &e))
    }

    /// Closing a closed stream is ok; a handle never issued is not.
    /// Close each handle in `opened` that is still open (#4203: what an
    /// aborted handler opened and left open). Answers how many it closed.
    pub fn close_opened(&mut self, opened: &[AlmideNetOpened]) -> usize {
        let mut n = 0;
        for o in opened {
            let closed = match *o {
                AlmideNetOpened::Stream(h) => self
                    .streams
                    .get_mut(h as usize)
                    .and_then(Option::take)
                    .map(|s| s.shutdown(std::net::Shutdown::Both))
                    .is_some(),
                AlmideNetOpened::Listener(h) => self.listeners.get_mut(h as usize).and_then(Option::take).is_some(),
                AlmideNetOpened::Udp(h) => self.udps.get_mut(h as usize).and_then(Option::take).is_some(),
            };
            n += usize::from(closed);
        }
        n
    }

    pub fn tcp_close(&mut self, h: i64) -> Result<(), String> {
        let i = usize::try_from(h).ok().filter(|i| *i < self.streams.len())
            .ok_or_else(|| net_err_invalid_handle("TcpStream", h))?;
        if let Some(s) = self.streams[i].take() {
            let _ = s.shutdown(std::net::Shutdown::Both);
        }
        Ok(())
    }

    pub fn tcp_close_listener(&mut self, h: i64) -> Result<(), String> {
        let i = usize::try_from(h).ok().filter(|i| *i < self.listeners.len())
            .ok_or_else(|| net_err_invalid_handle("TcpListener", h))?;
        self.listeners[i].take();
        Ok(())
    }

    pub fn tcp_is_open(&self, h: i64) -> bool {
        usize::try_from(h).ok().and_then(|i| self.streams.get(i)).is_some_and(|s| s.is_some())
    }

    fn udp(&mut self, h: i64) -> Result<&mut std::net::UdpSocket, String> {
        almide_net_get(&mut self.udps, "UdpSocket", h)
    }

    pub fn udp_bind(&mut self, host: &str, port: i64) -> Result<i64, String> {
        let u = almide_net_each("udp_bind", host, port, |a| std::net::UdpSocket::bind(a))?;
        Ok(almide_net_slot(&mut self.udps, u))
    }

    pub fn udp_local_port(&mut self, h: i64) -> Result<i64, String> {
        let a = self.udp(h)?.local_addr().map_err(|e| net_io_error_text("udp_local_port", &e))?;
        Ok(a.port() as i64)
    }

    /// One datagram; err unless all of `data` went out in it.
    pub fn udp_send_to(&mut self, h: i64, data: &[u8], host: &str, port: i64) -> Result<(), String> {
        let addrs = almide_net_outbound("udp_send_to", host, port)?;
        let u = self.udp(h)?;
        let sent = u.send_to(data, addrs[0]).map_err(|e| net_io_error_text("udp_send_to", &e))?;
        if sent != data.len() {
            return Err(format!("udp_send_to: sent {sent} of {} bytes", data.len()));
        }
        Ok(())
    }

    /// The next datagram, at most `max` bytes of it (the rest is dropped, as
    /// the OS does), and the sender's address and port. A huge `max` sizes no
    /// buffer: a datagram is at most 65535 bytes.
    pub fn udp_recv_from(&mut self, h: i64, max: i64) -> Result<(AlmideList<u8>, String, i64), String> {
        let n = almide_net_len("udp_recv_from", max)?;
        let u = self.udp(h)?;
        let limit = AlmideNetLimit::on(u.try_clone().ok(), |u| u.read_timeout(), |u, d| u.set_read_timeout(d), |_| {});
        let mut buf = almide_list![0u8; n.min(65535)];
        loop {
            match u.recv_from(&mut buf) {
                Ok((k, from)) => {
                    buf.truncate(k);
                    return Ok((buf, from.ip().to_string(), from.port() as i64));
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted || limit.again(&e) => {}
                Err(e) => return Err(net_io_error_text("udp_recv_from", &e)),
            }
        }
    }

    /// A table holding only a clone of UDP socket `h`, at `h`: a send or a
    /// datagram wait runs on it with the shared table's lock released, so
    /// one `fan` arm waiting never stalls another (the embedded host's ops
    /// 142 / 143, #4306; native's own `almide_net_udp_io` is the same shape).
    pub fn udp_scratch(&mut self, h: i64) -> Result<AlmideNetTables, String> {
        let clone = self.udp(h)?.try_clone().map_err(|e| net_io_error_text("UdpSocket", &e))?;
        let mut scratch = AlmideNetTables::default();
        scratch.udps.resize_with(h as usize, || None);
        scratch.udps.push(Some(clone));
        Ok(scratch)
    }

    /// Closing a closed socket is ok; a handle never issued is not.
    pub fn udp_close(&mut self, h: i64) -> Result<(), String> {
        let i = usize::try_from(h).ok().filter(|i| *i < self.udps.len())
            .ok_or_else(|| net_err_invalid_handle("UdpSocket", h))?;
        self.udps[i].take();
        Ok(())
    }
}

/// The addresses `host` resolves to, in the resolver's order, each once; an
/// IP literal is itself. Err when there are none.
pub fn almide_net_lookup_host(host: &str) -> Result<std::vec::Vec<String>, String> {
    let addrs = almide_net_resolve("lookup_host", almide_net_operand(host).0, 0)?;
    let mut out: std::vec::Vec<String> = std::vec::Vec::new();
    for a in addrs {
        let ip = a.ip().to_string();
        if !out.contains(&ip) {
            out.push(ip);
        }
    }
    Ok(out)
}

const ALMIDE_NET_READ_CHUNK: usize = 64 * 1024;

struct AlmideNetLimit<S> {
    held: Option<(S, Option<std::time::Duration>)>,
    since: std::time::Instant,
    set: fn(&S, Option<std::time::Duration>) -> std::io::Result<()>,
    end: fn(&S),
}

fn almide_net_hang_up(s: &std::net::TcpStream) {
    let _ = s.shutdown(std::net::Shutdown::Both);
}

impl<S> AlmideNetLimit<S> {
    fn on(
        s: Option<S>,
        get: fn(&S) -> std::io::Result<Option<std::time::Duration>>,
        set: fn(&S, Option<std::time::Duration>) -> std::io::Result<()>,
        end: fn(&S),
    ) -> Self {
        let held = almide_rt_wait_left().and_then(|left| {
            let s = s?;
            let before = get(&s).ok()?;
            set(&s, Some(before.map_or(left, |b| b.min(left)))).ok()?;
            Some((s, before))
        });
        AlmideNetLimit { held, since: std::time::Instant::now(), set, end }
    }

    /// Whether `e` is only this limit's own look at the clock: neither it nor
    /// the socket's own timeout has passed.
    fn again(&self, e: &std::io::Error) -> bool {
        let Some((_, own)) = &self.held else { return false };
        matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut)
            && !almide_rt_wait_over()
            && own.is_none_or(|own| self.since.elapsed() < own)
    }
}

impl<S> Drop for AlmideNetLimit<S> {
    fn drop(&mut self) {
        if let Some((s, before)) = self.held.take() {
            let _ = (self.set)(&s, before);
            if almide_rt_wait_over() {
                (self.end)(&s);
            }
        }
    }
}

pub fn almide_net_dial(a: &std::net::SocketAddr) -> std::io::Result<std::net::TcpStream> {
    let Some(until) = almide_rt_wait_until() else { return std::net::TcpStream::connect(a) };
    let left = until.saturating_duration_since(std::time::Instant::now()).max(std::time::Duration::from_millis(1));
    let a = *a;
    almide_rt_wait_off_thread(|| {}, move || std::net::TcpStream::connect_timeout(&a, left))
        .unwrap_or_else(|| Err(std::io::ErrorKind::TimedOut.into()))
}

pub fn almide_net_accept(l: &std::net::TcpListener) -> std::io::Result<std::net::TcpStream> {
    if almide_rt_wait_until().is_none() {
        return l.accept().map(|(s, _)| s);
    }
    l.set_nonblocking(true)?;
    let got = loop {
        match l.accept() {
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock && !almide_rt_wait_over() => {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            r => break r,
        }
    };
    l.set_nonblocking(false)?;
    let (s, _) = got?;
    s.set_nonblocking(false)?;
    Ok(s)
}

fn almide_net_write_all(s: &mut std::net::TcpStream, data: &[u8]) -> std::io::Result<()> {
    let limit = AlmideNetLimit::on(s.try_clone().ok(), |s| s.write_timeout(), |s, d| s.set_write_timeout(d), almide_net_hang_up);
    if limit.held.is_none() {
        return std::io::Write::write_all(s, data);
    }
    let mut sent = 0;
    while sent < data.len() {
        match std::io::Write::write(s, &data[sent..]) {
            Ok(0) => return Err(std::io::ErrorKind::WriteZero.into()),
            Ok(n) => sent += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted || limit.again(&e) => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

fn almide_net_read_once(s: &mut std::net::TcpStream, n: usize, f: &'static str) -> Result<AlmideList<u8>, String> {
    if n == 0 {
        return Ok(AlmideList::new());
    }
    let limit = AlmideNetLimit::on(s.try_clone().ok(), |s| s.read_timeout(), |s, d| s.set_read_timeout(d), almide_net_hang_up);
    let mut buf = almide_list![0u8; n.min(ALMIDE_NET_READ_CHUNK)];
    loop {
        match std::io::Read::read(s, &mut buf) {
            Ok(k) => {
                buf.truncate(k);
                return Ok(buf);
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted || limit.again(&e) => {}
            Err(e) => return Err(net_io_error_text(f, &e)),
        }
    }
}
