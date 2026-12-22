/// A parsed request: (method, target, the body's bytes as they arrived,
/// headers in wire order).
pub type HttpServerRequest = (String, String, std::vec::Vec<u8>, std::vec::Vec<(String, String)>);

pub fn http_server_body_text(body: std::vec::Vec<u8>) -> (String, Option<std::vec::Vec<u8>>) {
    match String::from_utf8(body) {
        Ok(text) => (text, None),
        Err(e) => {
            let raw = e.into_bytes();
            (String::from_utf8_lossy(&raw).into_owned(), Some(raw))
        }
    }
}

/// Bind the listener `http.serve(port, _)` accepts on: every interface
/// (`0.0.0.0`), as C-367 states. A loopback-only default would break every
/// deployed server that is reached from outside its host, so the default
/// stays; choosing the address is an explicit option that rides on
/// `serve_with_limits` (ADR-0020 §5.7, #2826).
pub fn http_server_bind(port: i64) -> Result<std::net::TcpListener, String> {
    http_server_bind_on(HTTP_SERVER_DEFAULT_HOST, port)
}

/// `http.serve`'s listening address: every IPv4 interface (C-367).
pub const HTTP_SERVER_DEFAULT_HOST: &str = "0.0.0.0";

/// Bind the listener of `http.serve_with_limits` (ADR-0020 §5.7, #2829,
/// C-475): `host` is an IPv4 or IPv6 address literal. No name is resolved —
/// which address a name means is the resolver's answer, not the program's —
/// so anything else is refused as a bind failure, before a socket exists. The
/// refused `host` is quoted as every error text's operand is (C-418).
pub fn http_server_bind_on(host: &str, port: i64) -> Result<std::net::TcpListener, String> {
    let ip: std::net::IpAddr = host
        .parse()
        .map_err(|_| format!("bind failed: the host is not an IP address: {}", almide_rt_errtext_quote(host)))?;
    let port = u16::try_from(port).map_err(|_| "bind failed: invalid port value".to_string())?;
    std::net::TcpListener::bind(std::net::SocketAddr::new(ip, port)).map_err(|e| format!("bind failed: {}", e))
}

/// The server's limits (ADR-0020 §5.7). `http.serve` runs with
/// [`HTTP_SERVER_DEFAULT_LIMITS`]; `serve_with_limits` will pass its record's
/// values here.
#[derive(Clone, Copy, Debug)]
pub struct HttpServerLimits {
    /// A larger body (declared or chunked) is `413`, and the handler is not
    /// called (#2823).
    pub max_body_bytes: usize,
    /// From accept: a request not read by then is `503`; a handler that
    /// answers after it has its response replaced by `503`.
    pub request_timeout_ms: u64,
    /// From the end of the request head, or from the handler's
    /// `http.receive` when the handler reads the body: a body not whole by
    /// then is `408` (C-475).
    pub body_timeout_ms: u64,
    /// The handler is called with the head and asks for the body itself
    /// (`http.receive`, [`HttpServerConn::receive`]).
    pub handler_reads_body: bool,
    /// From the stop signal: how long the requests in flight are waited for.
    /// One still running then is given up and its connection closed
    /// unanswered. At `request_timeout_ms` or above, that bound alone holds
    /// and its end is a forced stop (C-367).
    pub stop_timeout_ms: u64,
    /// From accept: a client that has sent part of its request head (the
    /// request line and the header fields) but not all of it by then is
    /// `408` (#4021). Separate from the body's read and from the handler's
    /// own time, which stay under `request_timeout_ms`. A client that sent
    /// nothing at all by then is closed unanswered (a browser's speculative
    /// pre-connect must not log a `408`).
    pub header_timeout_ms: u64,
    /// Connections accepted and not yet closed, at most (ADR-0020 §5.7
    /// `max_in_flight`). When that many are in flight the server stops
    /// accepting and new connections wait in the kernel's backlog.
    pub max_in_flight: usize,
    /// How long a connection is kept for its next request once an answer is
    /// written (#5139, C-475). 0: every answer closes its connection.
    pub keep_alive_ms: u64,
}

impl HttpServerLimits {
    /// The limits of a `ServeLimits` record (ADR-0020 §5.7, C-475): a
    /// `max_in_flight` or `request_timeout_ms` below 1 is 1, a negative
    /// `max_body_bytes` is 0, and the request head keeps its own 10 s
    /// deadline (the shorter of the two governs it, [`HttpServerClock`]).
    pub fn of(max_in_flight: i64, request_timeout_ms: i64, max_body_bytes: i64) -> HttpServerLimits {
        HttpServerLimits {
            max_body_bytes: usize::try_from(max_body_bytes.max(0)).unwrap_or(usize::MAX),
            request_timeout_ms: u64::try_from(request_timeout_ms.max(1)).unwrap_or(1),
            max_in_flight: usize::try_from(max_in_flight.max(1)).unwrap_or(1),
            ..HTTP_SERVER_DEFAULT_LIMITS
        }
    }

    /// These limits with the body's and the stop's own (C-475): a
    /// `body_timeout_ms` below 1 is 1, and a negative `stop_timeout_ms` is 0.
    pub fn reading(self, body_timeout_ms: i64, handler_reads_body: bool, stop_timeout_ms: i64) -> HttpServerLimits {
        HttpServerLimits {
            body_timeout_ms: u64::try_from(body_timeout_ms.max(1)).unwrap_or(1),
            handler_reads_body,
            stop_timeout_ms: u64::try_from(stop_timeout_ms).unwrap_or(0),
            ..self
        }
    }

    /// These limits with connections kept for `keep_alive_ms`, as
    /// `http.serve_keep_alive` asks: below 1, none is kept.
    pub fn keeping(self, keep_alive_ms: i64) -> HttpServerLimits {
        HttpServerLimits { keep_alive_ms: u64::try_from(keep_alive_ms).unwrap_or(0), ..self }
    }
}

/// `http.serve`'s request-head deadline: 10 s from accept (#4021).
pub const HTTP_SERVER_HEADER_TIMEOUT_MS: u64 = 10_000;

/// `http.serve`'s connections in flight at once (ADR-0020 §5.7).
pub const HTTP_SERVER_MAX_IN_FLIGHT: usize = 64;

/// `http.serve`'s limits: 1 MiB of body, a 10 s request-head deadline, a 30 s
/// request timeout, 64 connections in flight (ADR-0020 §5.7, #4021).
pub const HTTP_SERVER_DEFAULT_LIMITS: HttpServerLimits = HttpServerLimits {
    max_body_bytes: 1 << 20,
    request_timeout_ms: HTTP_SERVER_DRAIN_MS,
    body_timeout_ms: HTTP_SERVER_DRAIN_MS,
    handler_reads_body: false,
    stop_timeout_ms: HTTP_SERVER_STOP_MS,
    header_timeout_ms: HTTP_SERVER_HEADER_TIMEOUT_MS,
    max_in_flight: HTTP_SERVER_MAX_IN_FLIGHT,
    keep_alive_ms: 0,
};

const HTTP_SERVER_MAX_LINE: usize = 8 * 1024;
const HTTP_SERVER_MAX_HEADERS: usize = 100;

/// A connection whose request has been read: the response goes back on it.
/// It remembers what shapes that response — a HEAD gets no body (#2826) —
/// and when the request arrived, for the request timeout.
pub struct HttpServerConn {
    out: HttpServerOut,
    head: bool,
    deadline: std::time::Instant,
    /// Set when the request lets its connection be kept; whether it is kept
    /// is decided when the answer is written.
    keep: Option<std::sync::Arc<HttpServerRest>>,
    /// The body the handler has not asked for yet.
    unread: Option<Box<HttpServerUnread>>,
    /// The body was given to the handler.
    received: bool,
    refused: Option<HttpServerNoBody>,
}

struct HttpServerUnread {
    stream: Option<std::net::TcpStream>,
    timeout: Option<std::time::Duration>,
    inbox: HttpServerSpare,
    framing: HttpServerFraming,
    max_body: usize,
    timeout_ms: u64,
}

#[derive(Default)]
struct HttpServerSpare {
    buf: std::vec::Vec<u8>,
    pos: usize,
    end: usize,
}

/// Why `http.receive` has no body to give: the status the server answers when
/// the handler gives up with it, and the err's text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HttpServerNoBody {
    pub status: i64,
    pub why: &'static str,
}

/// `http.receive`'s err on a thread that has no request of the server.
pub const HTTP_SERVER_RECEIVED_ELSEWHERE: &str = "http.receive: only the thread the handler runs on can receive the body";

/// `http.receive`'s err for a body it already gave.
pub const HTTP_SERVER_RECEIVED_TWICE: &str = "http.receive: this request's body was already received";

impl HttpServerNoBody {
    fn of(reject: HttpServerReject) -> HttpServerNoBody {
        let (status, why) = match reject {
            HttpServerReject::Drop => (400, "the client closed the connection"),
            HttpServerReject::Status(408) => (408, "the body did not arrive in time"),
            HttpServerReject::Status(413) => (413, "the body is larger than max_body_bytes"),
            HttpServerReject::Status(503) => (503, "the request timeout passed"),
            HttpServerReject::Status(status) => (status, "the body is not framed as HTTP/1.1 frames one"),
        };
        HttpServerNoBody { status, why }
    }
}

impl HttpServerConn {
    /// The handler was called before the body was read.
    pub fn has_unread_body(&self) -> bool {
        self.unread.is_some()
    }

    /// Read the body the handler asks for, within `max_body_bytes`,
    /// `body_timeout_ms` from now and the request's own deadline; the err is
    /// `http.receive`'s. `None`: the request came whole.
    pub fn receive(&mut self) -> Option<Result<std::vec::Vec<u8>, String>> {
        let Some(unread) = self.unread.take() else {
            return self.received.then(|| Err(HTTP_SERVER_RECEIVED_TWICE.to_string()));
        };
        self.received = true;
        let clock = HttpServerClock { at: self.deadline, late: 503 }.within(unread.timeout_ms);
        let mut reader = HttpServerReader { bytes: HttpServerInbox::over(unread.stream.as_ref(), unread.inbox), timeout: unread.timeout };
        let read = http_server_read_body(&mut reader, clock, unread.max_body, &unread.framing);
        if read.is_err() || !reader.bytes.buffer().is_empty() {
            self.keep = None;
        }
        Some(read.map_err(|reject| {
            let no_body = HttpServerNoBody::of(reject);
            self.refused = Some(no_body);
            format!("http.receive: {}", no_body.why)
        }))
    }

    /// Why [`Self::receive`] had no body to give.
    pub fn refused(&self) -> Option<HttpServerNoBody> {
        self.refused
    }
}

enum HttpServerOut {
    Stream(std::net::TcpStream),
    Worker(std::sync::mpsc::SyncSender<HttpServerBytes>, std::sync::Arc<HttpServerGate>),
    Owed(std::sync::Arc<HttpServerOwed>),
}

type HttpServerBytes = (std::vec::Vec<u8>, bool);

#[derive(Clone, Copy)]
struct HttpServerClock {
    at: std::time::Instant,
    late: i64,
}

impl HttpServerClock {
    fn for_request(accepted: std::time::Instant, limits: &HttpServerLimits) -> (HttpServerClock, HttpServerClock) {
        let total = http_server_after(accepted, limits.request_timeout_ms);
        let head = http_server_after(accepted, limits.header_timeout_ms);
        let body = HttpServerClock { at: total, late: 503 };
        let head = if head < total { HttpServerClock { at: head, late: 408 } } else { body };
        (head, body)
    }

    fn within(self, ms: u64) -> HttpServerClock {
        let at = http_server_after(std::time::Instant::now(), ms);
        if at < self.at { HttpServerClock { at, late: 408 } } else { self }
    }
}

/// `ms` milliseconds after `from`, as a deadline. A `ServeLimits` carries any
/// Int, and an `Instant` plus a span the clock cannot name panics (a clock
/// counted in nanoseconds holds some 580 years): such a deadline is a year
/// away instead, which no request outlives.
pub fn http_server_after(from: std::time::Instant, ms: u64) -> std::time::Instant {
    let far = std::time::Duration::from_secs(60 * 60 * 24 * 365);
    from.checked_add(std::time::Duration::from_millis(ms)).or_else(|| from.checked_add(far)).unwrap_or(from)
}

enum HttpServerReject {
    Drop,
    Status(i64),
}

/// The next request: accept, then parse. A failed accept or an unparsable
/// request line drops that connection unanswered and waits for the next one;
/// a request the limits refuse (#2823) is answered here — `413`, `400`,
/// `503`, … — and the handler never sees it.
/// `None` once a shutdown signal has arrived (ADR-0020 §5.6): the server
/// stops accepting, and a connection accepted after the signal — the
/// watcher's wake-up or a late client — is closed unanswered.
pub fn http_server_next(listener: &std::net::TcpListener) -> Option<(HttpServerConn, HttpServerRequest)> {
    http_server_next_with(listener, &HTTP_SERVER_DEFAULT_LIMITS)
}

/// [`http_server_next`] under explicit limits.
pub fn http_server_next_with(listener: &std::net::TcpListener, limits: &HttpServerLimits) -> Option<(HttpServerConn, HttpServerRequest)> {
    loop {
        if http_server_stopping() {
            return None;
        }
        let accepted = listener.accept();
        if http_server_stopping() {
            return None;
        }
        let stream = match accepted {
            Ok((s, _)) => s,
            Err(_) => continue,
        };
        let accepted = std::time::Instant::now();
        let read = http_server_read_request(&mut HttpServerReader::new(&stream, None), accepted, limits);
        match read {
            Ok((req, deadline, _)) => {
                let head = req.0 == "HEAD";
                return Some((HttpServerConn { out: HttpServerOut::Stream(stream), head, deadline, keep: None, unread: None, received: false, refused: None }, req));
            }
            Err(HttpServerReject::Drop) => {}
            Err(HttpServerReject::Status(status)) => {
                let _ = http_server_put(stream, &http_server_refusal_bytes(status));
            }
        }
    }
}

fn http_server_refusal_bytes(status: i64) -> std::vec::Vec<u8> {
    let headers = [("Content-Type".to_string(), "text/plain".to_string())];
    http_server_response_bytes_for(false, status, &headers, http_server_reason(status))
}

/// The connections of one server that wait for their next request.
///
/// A request takes no lock another connection's request takes: each connection
/// has a [`HttpServerWaiting`] of its own, and the list of them is touched when
/// one is first kept and when it closes. A connection that starts to wait
/// shows itself first and then looks at the flags, and whoever raises a flag
/// looks at the connections after it, so one of the two sees the other.
#[derive(Default)]
pub struct HttpServerRest {
    /// Every place is taken: keep none.
    wanted: std::sync::atomic::AtomicBool,
    /// The server has stopped.
    closed: std::sync::atomic::AtomicBool,
    kept: std::sync::Mutex<std::vec::Vec<std::sync::Arc<HttpServerWaiting>>>,
}

#[derive(Default)]
struct HttpServerWaiting(std::sync::Mutex<Option<(std::time::Instant, std::sync::Arc<std::net::TcpStream>)>>);

impl HttpServerWaiting {
    fn lock(&self) -> std::sync::MutexGuard<'_, Option<(std::time::Instant, std::sync::Arc<std::net::TcpStream>)>> {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn wake(&self) -> bool {
        let waiting = self.lock().take();
        if let Some((_, stream)) = &waiting {
            http_server_wake(stream);
        }
        waiting.is_some()
    }
}

impl HttpServerRest {
    fn room(&self) -> bool {
        let order = std::sync::atomic::Ordering::SeqCst;
        !(self.wanted.load(order) || self.closed.load(order) || http_server_stopping())
    }

    fn all(&self) -> std::sync::MutexGuard<'_, std::vec::Vec<std::sync::Arc<HttpServerWaiting>>> {
        self.kept.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn want(&self, wanted: bool) {
        self.wanted.store(wanted, std::sync::atomic::Ordering::SeqCst);
        if !wanted {
            return;
        }
        let mut waiting: std::vec::Vec<_> = self.all().iter().filter_map(|w| w.lock().as_ref().map(|(since, _)| (*since, w.clone()))).collect();
        waiting.sort_by_key(|(since, _)| *since);
        let _ = waiting.iter().any(|(_, w)| w.wake());
    }

    fn is_closed(&self) -> bool {
        self.closed.load(std::sync::atomic::Ordering::SeqCst)
    }

    fn close(&self) {
        self.closed.store(true, std::sync::atomic::Ordering::SeqCst);
        for waiting in self.all().iter() {
            waiting.wake();
        }
    }
}

struct HttpServerVisit<'a> {
    rest: &'a std::sync::Arc<HttpServerRest>,
    accepted: Option<std::time::Instant>,
    waiting: Option<std::sync::Arc<HttpServerWaiting>>,
    timeout: Option<std::time::Duration>,
    inbox: std::vec::Vec<u8>,
}

impl<'a> HttpServerVisit<'a> {
    fn new(accepted: std::time::Instant, rest: &'a std::sync::Arc<HttpServerRest>) -> HttpServerVisit<'a> {
        HttpServerVisit { rest, accepted: Some(accepted), waiting: None, timeout: None, inbox: std::vec::Vec::new() }
    }

    fn wait(&mut self, stream: &std::sync::Arc<std::net::TcpStream>, reader: &mut HttpServerReader<'_>, ms: u64) -> Option<std::time::Instant> {
        let rest = self.rest;
        let waiting = self.waiting.get_or_insert_with(|| {
            let waiting = std::sync::Arc::new(HttpServerWaiting::default());
            rest.all().push(waiting.clone());
            waiting
        });
        let since = std::time::Instant::now();
        *waiting.lock() = Some((since, stream.clone()));
        let came = rest.room() && http_server_first_byte(reader, since, http_server_after(since, ms));
        waiting.lock().take()?;
        came.then(std::time::Instant::now)
    }
}

impl Drop for HttpServerVisit<'_> {
    fn drop(&mut self) {
        if let Some(mine) = self.waiting.take() {
            self.rest.all().retain(|w| !std::sync::Arc::ptr_eq(w, &mine));
        }
    }
}

fn http_server_wake(stream: &std::net::TcpStream) {
    let _ = stream.shutdown(if cfg!(windows) { std::net::Shutdown::Both } else { std::net::Shutdown::Read });
}

fn http_server_first_byte(reader: &mut HttpServerReader<'_>, since: std::time::Instant, until: std::time::Instant) -> bool {
    let mut left = Some(until.saturating_duration_since(since)).filter(|idle| !idle.is_zero());
    while let Some(wait) = left {
        if reader.wait_at_most(wait).is_err() {
            return false;
        }
        match reader.bytes.fill_buf() {
            Ok(bytes) => return !bytes.is_empty(),
            Err(e) => match e.kind() {
                std::io::ErrorKind::Interrupted | std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut => {}
                _ => return false,
            },
        }
        left = http_server_timeout(until);
    }
    false
}

struct HttpServerReceived {
    stream: std::net::TcpStream,
    req: HttpServerRequest,
    deadline: std::time::Instant,
    keep: Option<std::sync::Arc<HttpServerRest>>,
    unread: Option<Box<HttpServerUnread>>,
}

fn http_server_receive(
    stream: std::net::TcpStream,
    visit: &mut HttpServerVisit<'_>,
    limits: &HttpServerLimits,
) -> Option<HttpServerReceived> {
    let accepted = visit.accepted.take();
    if accepted.is_some() && limits.keep_alive_ms > 0 {
        let _ = stream.set_write_timeout(Some(std::time::Duration::from_millis(HTTP_SERVER_DRAIN_MS)));
    }
    let stream = std::sync::Arc::new(stream);
    let (read, alone, unread) = {
        let mut reader = HttpServerReader::with(&stream, visit.timeout, std::mem::take(&mut visit.inbox));
        let at = match accepted {
            Some(at) => at,
            None => visit.wait(&stream, &mut reader, limits.keep_alive_ms)?,
        };
        let mut unread = None;
        let read = http_server_read_head(&mut reader, at, limits).and_then(|head| {
            if !(limits.handler_reads_body && head.framing.has_body()) {
                return http_server_read_rest(&mut reader, head, limits);
            }
            let whole = !head.framing.chunked && head.framing.content_length.is_some_and(|n| n <= reader.bytes.buffer().len() as u64);
            unread = Some(Box::new(HttpServerUnread {
                stream: if whole { None } else { Some(stream.try_clone().map_err(|_| HttpServerReject::Drop)?) },
                timeout: reader.timeout,
                inbox: reader.bytes.take_spare(),
                framing: head.framing,
                max_body: limits.max_body_bytes,
                timeout_ms: limits.body_timeout_ms,
            }));
            Ok(((head.method, head.path, std::vec::Vec::new(), head.headers), head.clock.at, head.http11))
        });
        visit.timeout = reader.timeout;
        let alone = reader.bytes.buffer().is_empty();
        visit.inbox = reader.bytes.into_buf();
        (read, alone, unread)
    };
    let stream = std::sync::Arc::into_inner(stream)?;
    match read {
        Ok((req, deadline, http11)) => {
            let keep = limits.keep_alive_ms > 0 && http11 && alone && !http_server_asks_close(&req.3);
            Some(HttpServerReceived { stream, req, deadline, keep: keep.then(|| visit.rest.clone()), unread })
        }
        Err(HttpServerReject::Drop) => None,
        Err(HttpServerReject::Status(status)) => {
            let _ = http_server_put(stream, &http_server_refusal_bytes(status));
            None
        }
    }
}

fn http_server_asks_close(headers: &[(String, String)]) -> bool {
    headers.iter().filter(|(k, _)| k.eq_ignore_ascii_case("connection")).flat_map(|(_, v)| v.split(',')).any(|o| o.trim().eq_ignore_ascii_case("close"))
}

fn http_server_put_kept(mut stream: std::net::TcpStream, bytes: &[u8]) -> Option<std::net::TcpStream> {
    http_server_give(&mut stream, bytes, HTTP_SERVER_DRAIN_MS, HTTP_SERVER_SLOWEST_READER).ok()?;
    Some(stream)
}

struct HttpServerGate {
    counts: std::sync::Mutex<(usize, usize)>,
    changed: std::sync::Condvar,
}

impl HttpServerGate {
    fn update(&self, f: impl FnOnce(&mut (usize, usize))) {
        if let Ok(mut c) = self.counts.lock() {
            f(&mut c);
        }
        self.changed.notify_all();
    }
}

struct HttpServerSlot(std::sync::Arc<HttpServerGate>);

impl Drop for HttpServerSlot {
    fn drop(&mut self) {
        self.0.update(|c| c.0 -= 1);
    }
}

type HttpServerArrival = Option<(HttpServerConn, HttpServerRequest)>;

/// A running pool: [`HttpServerPool::next`] answers its requests in the order
/// they arrive whole. Dropping it waits until every response handed to a
/// worker has been written (each write is bounded by its own timeout, and all
/// of them by the stop's).
pub struct HttpServerPool {
    ready: std::sync::mpsc::Receiver<HttpServerArrival>,
    gate: std::sync::Arc<HttpServerGate>,
    rest: std::sync::Arc<HttpServerRest>,
    limits: HttpServerLimits,
}

/// Start serving `listener` under `limits` (see the section comment).
pub fn http_server_pool(listener: std::net::TcpListener, limits: HttpServerLimits) -> HttpServerPool {
    let gate = std::sync::Arc::new(HttpServerGate { counts: std::sync::Mutex::new((0, 0)), changed: std::sync::Condvar::new() });
    let (tx, ready) = std::sync::mpsc::channel::<HttpServerArrival>();
    let rest = std::sync::Arc::new(HttpServerRest::default());
    let shared = (gate.clone(), rest.clone());
    let _ = std::thread::Builder::new()
        .name("almide-serve-accept".into())
        .spawn(move || http_server_accept_loop(listener, limits, shared, tx));
    HttpServerPool { ready, gate, rest, limits }
}

impl HttpServerPool {
    /// The next request read whole; `None` once a shutdown signal arrived
    /// (ADR-0020 §5.6). A request read but not yet handed over when the
    /// signal arrived is closed unanswered, as an unaccepted connection is.
    pub fn next(&self) -> Option<(HttpServerConn, HttpServerRequest)> {
        let handling = |now| HTTP_SERVER_HANDLING.store(now, std::sync::atomic::Ordering::SeqCst);
        handling(false);
        loop {
            if http_server_stopping() {
                return None;
            }
            match self.ready.recv_timeout(std::time::Duration::from_millis(25)) {
                Ok(Some(arrival)) if !http_server_stopping() => {
                    handling(true);
                    return Some(arrival);
                }
                Ok(_) | Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return None,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            }
        }
    }
}

impl Drop for HttpServerPool {
    fn drop(&mut self) {
        self.rest.close();
        let Ok(mut c) = self.gate.counts.lock() else { return };
        while c.1 > 0 && !http_server_given_up(&self.limits) {
            c = match self.gate.changed.wait_timeout(c, std::time::Duration::from_millis(25)) {
                Ok((c, _)) => c,
                Err(_) => return,
            };
        }
    }
}

fn http_server_accept_loop(
    listener: std::net::TcpListener,
    limits: HttpServerLimits,
    (gate, rest): (std::sync::Arc<HttpServerGate>, std::sync::Arc<HttpServerRest>),
    tx: std::sync::mpsc::Sender<HttpServerArrival>,
) {
    let max = limits.max_in_flight.max(1);
    loop {
        if let Ok(mut c) = gate.counts.lock() {
            while c.0 >= max && !http_server_stopping() {
                c = match gate.changed.wait_timeout(c, std::time::Duration::from_millis(25)) {
                    Ok((c, _)) => c,
                    Err(_) => break,
                };
            }
        }
        if http_server_stopping() {
            break;
        }
        rest.want(false);
        let accepted = listener.accept();
        if http_server_stopping() {
            break;
        }
        let stream = match accepted {
            Ok((s, _)) => s,
            Err(_) => {
                std::thread::sleep(std::time::Duration::from_millis(10));
                continue;
            }
        };
        let at = std::time::Instant::now();
        let mut full = false;
        gate.update(|c| {
            c.0 += 1;
            full = c.0 >= max;
        });
        if full {
            rest.want(true);
        }
        let slot = HttpServerSlot(gate.clone());
        let worker_tx = tx.clone();
        let worker_gate = gate.clone();
        let worker_rest = rest.clone();
        let _ = std::thread::Builder::new()
            .name("almide-serve-conn".into())
            .spawn(move || {
                let _slot = slot;
                let mut visit = HttpServerVisit::new(at, &worker_rest);
                let mut next = Some(stream);
                while let Some(stream) = next {
                    next = http_server_exchange(stream, &mut visit, &limits, &worker_gate, &worker_tx);
                }
            });
    }
    drop(listener);
    let _ = tx.send(None);
}

fn http_server_exchange(
    stream: std::net::TcpStream,
    visit: &mut HttpServerVisit<'_>,
    limits: &HttpServerLimits,
    gate: &std::sync::Arc<HttpServerGate>,
    tx: &std::sync::mpsc::Sender<HttpServerArrival>,
) -> Option<std::net::TcpStream> {
    let HttpServerReceived { stream, req, deadline, keep, unread } = http_server_receive(stream, visit, limits)?;
    let (reply, answer) = std::sync::mpsc::sync_channel::<HttpServerBytes>(1);
    let head = req.0 == "HEAD";
    let conn = HttpServerConn { out: HttpServerOut::Worker(reply, gate.clone()), head, deadline, keep, unread, received: false, refused: None };
    tx.send(Some((conn, req))).ok()?;
    let left = deadline.saturating_duration_since(std::time::Instant::now());
    match answer.recv_timeout(left) {
        Ok((bytes, keep)) => {
            let kept = if keep {
                http_server_put_kept(stream, &bytes)
            } else {
                let _ = http_server_put(stream, &bytes);
                None
            };
            gate.update(|c| c.1 -= 1);
            kept
        }
        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
            let plain = [("Content-Type".to_string(), "text/plain".to_string())];
            let _ = http_server_put(stream, &http_server_response_bytes_for(head, 503, &plain, http_server_reason(503)));
            if answer.recv().is_ok() {
                gate.update(|c| c.1 -= 1);
            }
            None
        }
        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => None,
    }
}

/// The answer one worker's connection is waiting for.
pub struct HttpServerOwed(std::sync::Mutex<HttpServerDebt>);

#[derive(Default)]
struct HttpServerDebt {
    due: Option<(std::time::Instant, std::net::TcpStream, bool)>,
    late: Option<std::thread::JoinHandle<()>>,
    kept: Option<std::net::TcpStream>,
}

impl HttpServerOwed {
    fn lock(&self) -> std::sync::MutexGuard<'_, HttpServerDebt> {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn pay(&self, (bytes, keep): HttpServerBytes) -> Result<(), String> {
        let due = self.lock().due.take();
        match due {
            Some((_, stream, _)) if keep => {
                let kept = http_server_put_kept(stream, &bytes);
                self.lock().kept = kept;
                Ok(())
            }
            Some((_, stream, _)) => http_server_put(stream, &bytes),
            None => Err("the request timeout answered this connection".to_string()),
        }
    }

    fn check(&self, now: std::time::Instant) -> Option<std::time::Instant> {
        let mut debt = self.lock();
        let at = debt.due.as_ref()?.0;
        if at > now {
            return Some(at);
        }
        if let Some((_, stream, head)) = debt.due.take() {
            let write = move || {
                let plain = [("Content-Type".to_string(), "text/plain".to_string())];
                let _ = http_server_put(stream, &http_server_response_bytes_for(head, 503, &plain, http_server_reason(503)));
            };
            debt.late = std::thread::Builder::new().name("almide-serve-late".into()).spawn(write).ok();
        }
        None
    }

    fn give_up(&self) {
        if let Some((_, stream, _)) = self.lock().due.take() {
            let _ = stream.shutdown(std::net::Shutdown::Both);
        }
    }

    fn settle(&self) -> Option<std::net::TcpStream> {
        let debt = std::mem::take(&mut *self.lock());
        drop(debt.due);
        if let Some(late) = debt.late {
            let _ = late.join();
        }
        debt.kept
    }
}

/// The listener and the workers serving it (see the section comment).
pub struct HttpServerDesk {
    limits: HttpServerLimits,
    address: Option<std::net::SocketAddr>,
    rest: std::sync::Arc<HttpServerRest>,
    state: std::sync::Mutex<HttpServerDeskState>,
}

struct HttpServerDeskState {
    listener: Option<std::sync::Arc<std::net::TcpListener>>,
    accepting: usize,
    accepted: std::time::Instant,
    owed: std::vec::Vec<std::sync::Arc<HttpServerOwed>>,
}

/// One worker's place at the desk.
pub struct HttpServerSeat(std::sync::Arc<HttpServerOwed>);

impl HttpServerDesk {
    pub fn new(listener: std::net::TcpListener, limits: HttpServerLimits) -> HttpServerDesk {
        let address = listener.local_addr().ok();
        let state = HttpServerDeskState { listener: Some(std::sync::Arc::new(listener)), accepting: 0, accepted: std::time::Instant::now(), owed: std::vec::Vec::new() };
        HttpServerDesk { limits, address, rest: std::sync::Arc::new(HttpServerRest::default()), state: std::sync::Mutex::new(state) }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HttpServerDeskState> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// A place for one more worker; `None` at `max_in_flight`.
    pub fn seat(&self) -> Option<HttpServerSeat> {
        let mut st = self.lock();
        if st.owed.len() >= self.limits.max_in_flight.max(1) {
            return None;
        }
        let owed = std::sync::Arc::new(HttpServerOwed(std::sync::Mutex::new(HttpServerDebt::default())));
        st.owed.push(owed.clone());
        Some(HttpServerSeat(owed))
    }

    /// No worker waits for a connection, and none has got one for a while:
    /// those there are have their hands full.
    pub fn unattended(&self) -> bool {
        let st = self.lock();
        st.listener.is_some() && st.accepting == 0 && st.accepted.elapsed() >= std::time::Duration::from_millis(10)
    }

    /// The seat's worker could not be started.
    pub fn leave(&self, seat: &HttpServerSeat) {
        self.lock().owed.retain(|o| !std::sync::Arc::ptr_eq(o, &seat.0));
    }

    fn accept(&self, grow: &dyn Fn() -> bool) -> Option<(std::net::TcpStream, std::time::Instant)> {
        loop {
            let listener = {
                let mut st = self.lock();
                let listener = st.listener.clone()?;
                st.accepting += 1;
                self.rest.want(false);
                listener
            };
            let accepted = listener.accept();
            let at = std::time::Instant::now();
            drop(listener);
            let (alone, closed) = {
                let mut st = self.lock();
                st.accepting -= 1;
                st.accepted = at;
                (st.accepting == 0, st.listener.is_none())
            };
            if closed || http_server_stopping() {
                return None;
            }
            match accepted {
                Ok((stream, _)) => {
                    if alone && !grow() {
                        let st = self.lock();
                        if st.accepting == 0 {
                            self.rest.want(true);
                        }
                    }
                    return Some((stream, at));
                }
                Err(_) => std::thread::sleep(std::time::Duration::from_millis(10)),
            }
        }
    }

    /// Serve connections from `seat` until a shutdown signal (ADR-0020 §5.6):
    /// `answer` is called with each request read whole and has sent its
    /// response ([`http_server_write`]) when it returns. A request read but not
    /// yet handed over when the signal arrived is closed unanswered, as the
    /// pool does.
    pub fn serve(&self, seat: &HttpServerSeat, grow: &dyn Fn() -> bool, answer: &mut dyn FnMut(HttpServerConn, HttpServerRequest)) {
        while let Some((stream, accepted)) = self.accept(grow) {
            let mut visit = HttpServerVisit::new(accepted, &self.rest);
            let mut next = Some(stream);
            while let Some(stream) = next {
                next = self.exchange(seat, stream, &mut visit, answer);
            }
        }
    }

    fn exchange(
        &self,
        seat: &HttpServerSeat,
        stream: std::net::TcpStream,
        visit: &mut HttpServerVisit<'_>,
        answer: &mut dyn FnMut(HttpServerConn, HttpServerRequest),
    ) -> Option<std::net::TcpStream> {
        let HttpServerReceived { stream, req, deadline, keep, unread } = http_server_receive(stream, visit, &self.limits)?;
        if http_server_stopping() || self.rest.is_closed() {
            return None;
        }
        let head = req.0 == "HEAD";
        seat.0.lock().due = Some((deadline, stream, head));
        answer(HttpServerConn { out: HttpServerOut::Owed(seat.0.clone()), head, deadline, keep, unread, received: false, refused: None }, req);
        seat.0.settle()
    }

    /// The clock, on the thread that called `serve`: answer for the handlers
    /// past their deadline until every worker has ended (`working`). On a
    /// shutdown signal it closes the listener and wakes the workers waiting
    /// on it; those with a request answer it first, within `stop_timeout_ms`:
    /// then it closes their connections and returns with them still working.
    pub fn watch(&self, working: &dyn Fn() -> bool) {
        let tick = std::time::Duration::from_millis(25);
        while working() {
            let owed = self.lock().owed.clone();
            let now = std::time::Instant::now();
            let next = owed.iter().filter_map(|o| o.check(now)).min();
            let wait = next.map_or(tick, |at| at.saturating_duration_since(now).min(tick));
            if http_server_stopping() {
                self.rest.close();
                let accepting = {
                    let mut st = self.lock();
                    st.listener = None;
                    st.accepting
                };
                if let (true, Some(at)) = (accepting > 0, self.address) {
                    let ip = match at.ip() {
                        std::net::IpAddr::V4(ip) if ip.is_unspecified() => std::net::Ipv4Addr::LOCALHOST.into(),
                        std::net::IpAddr::V6(ip) if ip.is_unspecified() => std::net::Ipv6Addr::LOCALHOST.into(),
                        ip => ip,
                    };
                    for _ in 0..accepting {
                        let _ = std::net::TcpStream::connect_timeout(&std::net::SocketAddr::new(ip, at.port()), tick);
                    }
                }
                if accepting == 0 && http_server_given_up(&self.limits) {
                    return self.lock().owed.iter().for_each(|o| o.give_up());
                }
                std::thread::sleep(wait.min(std::time::Duration::from_millis(2)));
                continue;
            }
            std::thread::sleep(wait);
        }
    }
}

/// Shutdown signals received since the server armed (see
/// [`http_server_watch`]).
pub static HTTP_SERVER_SIGNALS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

static HTTP_SERVER_STOPPED: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);

static HTTP_SERVER_HANDLING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The server is stopping and its `stop_timeout_ms` has passed since the
/// signal was seen: what is still in flight is given up. Never when
/// `request_timeout_ms` is the shorter, whose end is the forced stop.
pub fn http_server_given_up(limits: &HttpServerLimits) -> bool {
    if !http_server_stopping() || limits.stop_timeout_ms >= limits.request_timeout_ms {
        return false;
    }
    let mut at = HTTP_SERVER_STOPPED.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    at.get_or_insert_with(std::time::Instant::now).elapsed() >= std::time::Duration::from_millis(limits.stop_timeout_ms)
}

/// The drain bound: `request_timeout_ms`'s default (ADR-0020 §5.7). A
/// request still in flight this long after the first signal is abandoned and
/// the run ends as a forced stop.
pub const HTTP_SERVER_DRAIN_MS: u64 = 30_000;

/// `stop_timeout_ms`'s default: shorter than the request timeout, so a stop
/// gives up a handler still running and `serve` returns, and shorter than the
/// 30 s an orchestrator commonly waits after a SIGTERM before it kills.
pub const HTTP_SERVER_STOP_MS: u64 = 10_000;

/// Count one shutdown signal; answers the count so far. The one thing a
/// signal handler does, so it stays async-signal-safe.
pub fn http_server_signal() -> usize {
    HTTP_SERVER_SIGNALS.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1
}

/// A first signal arrived: stop accepting and drain.
pub fn http_server_stopping() -> bool {
    HTTP_SERVER_SIGNALS.load(std::sync::atomic::Ordering::SeqCst) >= 1
}

/// A second signal arrived: skip the drain, flush and exit 1.
pub fn http_server_forced() -> bool {
    HTTP_SERVER_SIGNALS.load(std::sync::atomic::Ordering::SeqCst) >= 2
}

/// The watcher of one `http.serve` run; dropping it stops the thread.
pub struct HttpServerWatch {
    done: std::sync::Arc<std::sync::atomic::AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for HttpServerWatch {
    fn drop(&mut self) {
        self.done.store(true, std::sync::atomic::Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Arm shutdown for `listener`: reset the count and start the watcher. On the
/// first signal the watcher wakes the blocking `accept` with a loopback
/// connection (a blocking accept restarts after a signal), so the serve loop
/// sees [`http_server_stopping`]. On a second signal, or once the drain has
/// run `request_timeout_ms`, it calls `force(1)`, every tick until the process
/// ends: `force` flushes stdout and exits with the code, and returns when the
/// buffer is held by a print in progress, to be called again on the next tick.
/// `handled_here`: the handler runs on the thread that called `serve` (an
/// [`HttpServerPool`]), which cannot return from it at `stop_timeout_ms`, so
/// the run ends there with `force(0)`.
pub fn http_server_watch(listener: &std::net::TcpListener, limits: HttpServerLimits, handled_here: bool, force: Box<dyn Fn(i32) + Send>) -> HttpServerWatch {
    HTTP_SERVER_SIGNALS.store(0, std::sync::atomic::Ordering::SeqCst);
    HTTP_SERVER_HANDLING.store(false, std::sync::atomic::Ordering::SeqCst);
    *HTTP_SERVER_STOPPED.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
    let port = listener.local_addr().map(|a| a.port()).ok();
    let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let seen = done.clone();
    let handling = move || handled_here && HTTP_SERVER_HANDLING.load(std::sync::atomic::Ordering::SeqCst);
    let thread = std::thread::Builder::new()
        .name("almide-serve-watch".into())
        .spawn(move || {
            let mut drain_from: Option<std::time::Instant> = None;
            while !seen.load(std::sync::atomic::Ordering::SeqCst) {
                if http_server_stopping() {
                    let from = *drain_from.get_or_insert_with(|| {
                        if let Some(p) = port {
                            let wake = std::net::SocketAddr::from(([127, 0, 0, 1], p));
                            let _ = std::net::TcpStream::connect_timeout(&wake, std::time::Duration::from_secs(1));
                        }
                        std::time::Instant::now()
                    });
                    if http_server_forced() || from.elapsed() >= std::time::Duration::from_millis(limits.request_timeout_ms) {
                        force(1);
                    } else if http_server_given_up(&limits) && handling() {
                        force(0);
                    }
                }
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
        })
        .ok();
    HttpServerWatch { done, thread }
}

struct HttpServerReader<'a> {
    bytes: HttpServerInbox<'a>,
    timeout: Option<std::time::Duration>,
}

struct HttpServerInbox<'a> {
    stream: Option<&'a std::net::TcpStream>,
    buf: std::vec::Vec<u8>,
    pos: usize,
    end: usize,
}

const HTTP_SERVER_INBOX: usize = 8 * 1024;

impl<'a> HttpServerInbox<'a> {
    fn over(stream: Option<&'a std::net::TcpStream>, spare: HttpServerSpare) -> HttpServerInbox<'a> {
        HttpServerInbox { stream, buf: spare.buf, pos: spare.pos, end: spare.end }
    }

    fn take_spare(&mut self) -> HttpServerSpare {
        let left = self.buffer().to_vec();
        self.pos = self.end;
        HttpServerSpare { end: left.len(), buf: left, pos: 0 }
    }

    fn buffer(&self) -> &[u8] {
        &self.buf[self.pos..self.end]
    }

    fn fill_buf(&mut self) -> std::io::Result<&[u8]> {
        if self.pos >= self.end {
            if self.buf.len() < HTTP_SERVER_INBOX {
                self.buf.resize(HTTP_SERVER_INBOX, 0);
            }
            let n = self.stream.map_or(Ok(0), |mut stream| std::io::Read::read(&mut stream, &mut self.buf))?;
            self.pos = 0;
            self.end = n;
        }
        Ok(self.buffer())
    }

    fn consume(&mut self, n: usize) {
        self.pos = (self.pos + n).min(self.end);
    }

    fn read_direct(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        self.stream.map_or(Ok(0), |mut stream| std::io::Read::read(&mut stream, out))
    }

    fn into_buf(self) -> std::vec::Vec<u8> {
        self.buf
    }
}

impl<'a> HttpServerReader<'a> {
    fn new(stream: &'a std::net::TcpStream, timeout: Option<std::time::Duration>) -> HttpServerReader<'a> {
        HttpServerReader::with(stream, timeout, std::vec::Vec::new())
    }

    fn with(stream: &'a std::net::TcpStream, timeout: Option<std::time::Duration>, buf: std::vec::Vec<u8>) -> HttpServerReader<'a> {
        HttpServerReader { bytes: HttpServerInbox::over(Some(stream), HttpServerSpare { buf, pos: 0, end: 0 }), timeout }
    }

    fn wait_at_most(&mut self, time: std::time::Duration) -> std::io::Result<()> {
        if self.timeout != Some(time) {
            self.bytes.stream.map_or(Ok(()), |stream| stream.set_read_timeout(Some(time)))?;
            self.timeout = Some(time);
        }
        Ok(())
    }
}

fn http_server_timeout(deadline: std::time::Instant) -> Option<std::time::Duration> {
    let left = deadline.saturating_duration_since(std::time::Instant::now());
    (!left.is_zero()).then_some(left)
}

fn http_server_fill<'a>(
    reader: &'a mut HttpServerReader<'_>,
    clock: HttpServerClock,
    started: bool,
) -> Result<&'a [u8], HttpServerReject> {
    if !reader.bytes.buffer().is_empty() {
        return reader.bytes.fill_buf().map_err(|_| HttpServerReject::Drop);
    }
    let late = if started { HttpServerReject::Status(clock.late) } else { HttpServerReject::Drop };
    let Some(left) = http_server_timeout(clock.at) else {
        return Err(late);
    };
    if reader.wait_at_most(left).is_err() {
        return Err(HttpServerReject::Drop);
    }
    while let Err(e) = reader.bytes.fill_buf() {
        if e.kind() == std::io::ErrorKind::Interrupted {
            continue;
        }
        return Err(if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) {
            late
        } else {
            HttpServerReject::Drop
        });
    }
    reader.bytes.fill_buf().map_err(|_| HttpServerReject::Drop)
}

fn http_server_line(
    reader: &mut HttpServerReader<'_>,
    clock: HttpServerClock,
    started: bool,
    too_long: HttpServerReject,
) -> Result<String, HttpServerReject> {
    let mut line: std::vec::Vec<u8> = std::vec::Vec::new();
    loop {
        let buf = http_server_fill(reader, clock, started || !line.is_empty())?;
        if buf.is_empty() {
            return Err(if started || !line.is_empty() { HttpServerReject::Status(400) } else { HttpServerReject::Drop });
        }
        let (take, done) = match buf.iter().position(|&b| b == b'\n') {
            Some(i) => (i + 1, true),
            None => (buf.len(), false),
        };
        if done && line.is_empty() {
            let text = if take > HTTP_SERVER_MAX_LINE { Err(too_long) } else { http_server_line_text(&buf[..take]) };
            reader.bytes.consume(take);
            return text;
        }
        line.extend_from_slice(&buf[..take]);
        reader.bytes.consume(take);
        if line.len() > HTTP_SERVER_MAX_LINE {
            return Err(too_long);
        }
        if done {
            return http_server_line_text(&line);
        }
    }
}

fn http_server_line_text(raw: &[u8]) -> Result<String, HttpServerReject> {
    let Some(text) = raw.strip_suffix(b"\r\n") else {
        return Err(HttpServerReject::Status(400));
    };
    if text.contains(&b'\r') {
        return Err(HttpServerReject::Status(400));
    }
    Ok(match std::str::from_utf8(text) {
        Ok(t) => t.to_owned(),
        Err(_) => String::from_utf8_lossy(text).into_owned(),
    })
}

const HTTP_SERVER_BODY_STEP: usize = 64 * 1024;

fn http_server_read_into(
    reader: &mut HttpServerReader<'_>,
    clock: HttpServerClock,
    out: &mut [u8],
) -> Result<usize, HttpServerReject> {
    let late = || HttpServerReject::Status(clock.late);
    loop {
        let left = http_server_timeout(clock.at).ok_or_else(late)?;
        reader.wait_at_most(left).map_err(|_| HttpServerReject::Drop)?;
        match reader.bytes.read_direct(out) {
            Ok(0) => return Err(HttpServerReject::Status(400)),
            Ok(n) => return Ok(n),
            Err(e) => match e.kind() {
                std::io::ErrorKind::Interrupted => {}
                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut => return Err(late()),
                _ => return Err(HttpServerReject::Drop),
            },
        }
    }
}

fn http_server_exact(
    reader: &mut HttpServerReader<'_>,
    clock: HttpServerClock,
    n: usize,
    out: &mut std::vec::Vec<u8>,
) -> Result<(), HttpServerReject> {
    let mut left = n;
    while left > 0 {
        if reader.bytes.buffer().is_empty() && left > HTTP_SERVER_BODY_STEP / 8 {
            let at = out.len();
            out.resize(at + left.min(HTTP_SERVER_BODY_STEP), 0);
            let got = http_server_read_into(reader, clock, &mut out[at..]);
            out.truncate(at + got.as_ref().copied().unwrap_or(0));
            left -= got?;
            continue;
        }
        let buf = http_server_fill(reader, clock, true)?;
        if buf.is_empty() {
            return Err(HttpServerReject::Status(400));
        }
        let take = buf.len().min(left);
        out.extend_from_slice(&buf[..take]);
        reader.bytes.consume(take);
        left -= take;
    }
    Ok(())
}

fn http_server_chunked(
    reader: &mut HttpServerReader<'_>,
    clock: HttpServerClock,
    max_body: usize,
) -> Result<std::vec::Vec<u8>, HttpServerReject> {
    let bad = || HttpServerReject::Status(400);
    let mut body = std::vec::Vec::new();
    loop {
        let line = http_server_line(reader, clock, true, bad())?;
        let size = line.split(';').next().unwrap_or_default().trim();
        if size.is_empty() || !size.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(bad());
        }
        let n = match usize::from_str_radix(size, 16) {
            Ok(n) => n,
            Err(_) => return Err(HttpServerReject::Status(413)),
        };
        if n == 0 {
            break;
        }
        if n > max_body.saturating_sub(body.len()) {
            return Err(HttpServerReject::Status(413));
        }
        http_server_exact(reader, clock, n, &mut body)?;
        if !http_server_line(reader, clock, true, bad())?.is_empty() {
            return Err(bad());
        }
    }
    for _ in 0..=HTTP_SERVER_MAX_HEADERS {
        if http_server_line(reader, clock, true, HttpServerReject::Status(431))?.is_empty() {
            return Ok(body);
        }
    }
    Err(HttpServerReject::Status(431))
}

#[derive(Default)]
struct HttpServerFraming {
    content_length: Option<u64>,
    chunked: bool,
}

impl HttpServerFraming {
    fn has_body(&self) -> bool {
        self.chunked || self.content_length.is_some_and(|n| n > 0)
    }

    fn note(&mut self, key: &str, val: &str) -> Result<(), HttpServerReject> {
        if key.eq_ignore_ascii_case("content-length") {
            if val.is_empty() || !val.bytes().all(|b| b.is_ascii_digit()) {
                return Err(HttpServerReject::Status(400));
            }
            let n = val.parse::<u64>().unwrap_or(u64::MAX);
            if self.content_length.is_some_and(|m| m != n) {
                return Err(HttpServerReject::Status(400));
            }
            self.content_length = Some(n);
        } else if key.eq_ignore_ascii_case("transfer-encoding") {
            for coding in val.split(',').map(|c| c.trim()).filter(|c| !c.is_empty()) {
                if coding.eq_ignore_ascii_case("chunked") && !self.chunked {
                    self.chunked = true;
                } else {
                    return Err(HttpServerReject::Status(501));
                }
            }
        }
        Ok(())
    }
}

fn http_server_read_headers(
    reader: &mut HttpServerReader<'_>,
    clock: HttpServerClock,
) -> Result<(std::vec::Vec<(String, String)>, HttpServerFraming), HttpServerReject> {
    let too_many = || HttpServerReject::Status(431);
    let mut headers = std::vec::Vec::new();
    let mut framing = HttpServerFraming::default();
    let mut lines = 0usize;
    loop {
        let line = http_server_line(reader, clock, true, too_many())?;
        if line.is_empty() {
            return Ok((headers, framing));
        }
        lines += 1;
        if lines > HTTP_SERVER_MAX_HEADERS {
            return Err(too_many());
        }
        if line.starts_with([' ', '\t']) {
            return Err(HttpServerReject::Status(400));
        }
        let Some(idx) = line.find(':') else {
            return Err(HttpServerReject::Status(400));
        };
        let tchar = |b: u8| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b);
        let name = &line[..idx];
        if name.is_empty() || !name.bytes().all(tchar) {
            return Err(HttpServerReject::Status(400));
        }
        let val = line[idx + 1..].trim_matches([' ', '\t']).to_string();
        let mut key = line;
        key.truncate(idx);
        framing.note(&key, &val)?;
        headers.push((key, val));
    }
}

const HTTP_SERVER_BODY_ROOM: usize = 64 * 1024;

fn http_server_read_body(
    reader: &mut HttpServerReader<'_>,
    clock: HttpServerClock,
    max_body: usize,
    framing: &HttpServerFraming,
) -> Result<std::vec::Vec<u8>, HttpServerReject> {
    if framing.chunked {
        if framing.content_length.is_some() {
            return Err(HttpServerReject::Status(400));
        }
        return http_server_chunked(reader, clock, max_body);
    }
    let n = framing.content_length.unwrap_or(0);
    if n > max_body as u64 {
        return Err(HttpServerReject::Status(413));
    }
    let mut body = std::vec::Vec::with_capacity((n as usize).min(HTTP_SERVER_BODY_ROOM));
    http_server_exact(reader, clock, n as usize, &mut body)?;
    Ok(body)
}

/// The request line by RFC 9112 §3 (C-405, #4112): exactly three parts
/// separated by single spaces — a token method, a target, and `HTTP/1.1` or
/// `HTTP/1.0`. The target is origin-form (`/…`, no control character or
/// DEL), or absolute-form `http://` / `https://` mapped to its origin-form
/// path and query; asterisk-form and authority-form are refused. Answers
/// (method, origin-form target, is HTTP/1.1), or None for a `400`.
pub fn http_server_request_line(line: &str) -> Option<(String, String, bool)> {
    let parts: std::vec::Vec<&str> = line.split(' ').collect();
    if parts.len() != 3 {
        return None;
    }
    let (method, target, version) = (parts[0], parts[1], parts[2]);
    let tchar = |b: u8| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b);
    if method.is_empty() || !method.bytes().all(tchar) {
        return None;
    }
    let http11 = match version {
        "HTTP/1.1" => true,
        "HTTP/1.0" => false,
        _ => return None,
    };
    if target.is_empty() || target.bytes().any(|b| b <= 0x20 || b == 0x7f) {
        return None;
    }
    let origin = if target.starts_with('/') {
        target.to_string()
    } else {
        let lower = target.to_ascii_lowercase();
        let rest = if lower.starts_with("http://") {
            &target[7..]
        } else if lower.starts_with("https://") {
            &target[8..]
        } else {
            return None;
        };
        let cut = rest.find(['/', '?']).unwrap_or(rest.len());
        if cut == 0 {
            return None;
        }
        let tail = &rest[cut..];
        if tail.starts_with('/') {
            tail.to_string()
        } else {
            format!("/{tail}")
        }
    };
    Some((method.to_string(), origin, http11))
}

/// Whether these header fields announce a body.
pub fn http_server_announces_body(headers: &[(String, String)]) -> bool {
    let mut framing = HttpServerFraming::default();
    headers.iter().any(|(k, v)| framing.note(k, v).is_err()) || framing.has_body()
}

struct HttpServerHead {
    method: String,
    path: String,
    headers: std::vec::Vec<(String, String)>,
    framing: HttpServerFraming,
    clock: HttpServerClock,
    http11: bool,
}

fn http_server_read_head(reader: &mut HttpServerReader<'_>, from: std::time::Instant, limits: &HttpServerLimits) -> Result<HttpServerHead, HttpServerReject> {
    let (head, clock) = HttpServerClock::for_request(from, limits);
    let first_line = http_server_line(reader, head, false, HttpServerReject::Status(414))?;
    if first_line.is_empty() {
        return Err(HttpServerReject::Drop);
    }
    let (method, path, http11) = http_server_request_line(&first_line).ok_or(HttpServerReject::Status(400))?;
    let (headers, framing) = http_server_read_headers(reader, head)?;
    let hosts = headers.iter().filter(|(k, _)| k.eq_ignore_ascii_case("host")).count();
    if hosts > 1 || (http11 && hosts == 0) {
        return Err(HttpServerReject::Status(400));
    }
    Ok(HttpServerHead { method, path, headers, framing, clock, http11 })
}

type HttpServerRead = Result<(HttpServerRequest, std::time::Instant, bool), HttpServerReject>;

fn http_server_read_rest(reader: &mut HttpServerReader<'_>, head: HttpServerHead, limits: &HttpServerLimits) -> HttpServerRead {
    let clock = if head.framing.has_body() { head.clock.within(limits.body_timeout_ms) } else { head.clock };
    let body = http_server_read_body(reader, clock, limits.max_body_bytes, &head.framing)?;
    Ok(((head.method, head.path, body, head.headers), head.clock.at, head.http11))
}

fn http_server_read_request(reader: &mut HttpServerReader<'_>, from: std::time::Instant, limits: &HttpServerLimits) -> HttpServerRead {
    let head = http_server_read_head(reader, from, limits)?;
    http_server_read_rest(reader, head, limits)
}

/// The reason phrase: the IANA HTTP Status Code Registry (RFC 9110 §15 and
/// the codes registered since); a code outside it gets an empty reason, which
/// the status line allows (RFC 9112 §4). C-367 does not compare it.
pub fn http_server_reason(status: i64) -> &'static str {
    match HTTP_SERVER_REASONS.binary_search_by_key(&status, |&(code, _)| code) {
        Ok(i) => HTTP_SERVER_REASONS[i].1,
        Err(_) => "",
    }
}

const HTTP_SERVER_REASONS: &[(i64, &str)] = &[
    (100, "Continue"),
    (101, "Switching Protocols"),
    (102, "Processing"),
    (103, "Early Hints"),
    (200, "OK"),
    (201, "Created"),
    (202, "Accepted"),
    (203, "Non-Authoritative Information"),
    (204, "No Content"),
    (205, "Reset Content"),
    (206, "Partial Content"),
    (207, "Multi-Status"),
    (208, "Already Reported"),
    (226, "IM Used"),
    (300, "Multiple Choices"),
    (301, "Moved Permanently"),
    (302, "Found"),
    (303, "See Other"),
    (304, "Not Modified"),
    (305, "Use Proxy"),
    (307, "Temporary Redirect"),
    (308, "Permanent Redirect"),
    (400, "Bad Request"),
    (401, "Unauthorized"),
    (402, "Payment Required"),
    (403, "Forbidden"),
    (404, "Not Found"),
    (405, "Method Not Allowed"),
    (406, "Not Acceptable"),
    (407, "Proxy Authentication Required"),
    (408, "Request Timeout"),
    (409, "Conflict"),
    (410, "Gone"),
    (411, "Length Required"),
    (412, "Precondition Failed"),
    (413, "Content Too Large"),
    (414, "URI Too Long"),
    (415, "Unsupported Media Type"),
    (416, "Range Not Satisfiable"),
    (417, "Expectation Failed"),
    (418, "I'm a teapot"),
    (421, "Misdirected Request"),
    (422, "Unprocessable Content"),
    (423, "Locked"),
    (424, "Failed Dependency"),
    (425, "Too Early"),
    (426, "Upgrade Required"),
    (428, "Precondition Required"),
    (429, "Too Many Requests"),
    (431, "Request Header Fields Too Large"),
    (451, "Unavailable For Legal Reasons"),
    (500, "Internal Server Error"),
    (501, "Not Implemented"),
    (502, "Bad Gateway"),
    (503, "Service Unavailable"),
    (504, "Gateway Timeout"),
    (505, "HTTP Version Not Supported"),
    (506, "Variant Also Negotiates"),
    (507, "Insufficient Storage"),
    (508, "Loop Detected"),
    (510, "Not Extended"),
    (511, "Network Authentication Required"),
];

/// A header the response may not carry as written (#2822, C-367): a name
/// that is not an RFC 9110 token, or a value holding a control character
/// other than HTAB (§5.5) — CR or LF would let the handler's text end the
/// field and start another (response splitting). `None` for a well-formed
/// field. The wasm legs apply the same rule, with the same text, in
/// `stdlib/http_serve.almd` (`__hs_refusal`).
pub fn http_server_bad_header(name: &str, value: &str) -> Option<String> {
    let tchar = |b: u8| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b);
    if name.is_empty() || !name.bytes().all(tchar) {
        return Some(format!("response header name {} is not a token", http_server_quote(name)));
    }
    if value.bytes().any(|b| (b < 0x20 && b != b'\t') || b == 0x7f) {
        return Some(format!("response header {} has a control character in its value", name));
    }
    None
}

/// A status the response may not carry (C-367): a final status is a
/// 3-digit code in 200..=599 (RFC 9110 §15; a 1xx is interim, and a client
/// would wait on for the final answer).
pub fn http_server_bad_status(status: i64) -> Option<String> {
    (!(200..=599).contains(&status)).then(|| format!("response status {status} is not a final status code"))
}

/// `s` in double quotes for a refusal text: `\` and `"` escaped, and every
/// control character (U+0000..=U+001F, U+007F..=U+009F) as `\u{hex}`, so
/// the text is one printable line on every leg.
/// The request id the handler-error texts carry.
pub fn http_server_request_id(method: &str, target: &str, body: &str) -> String {
    let mut h: u32 = 0x811c_9dc5;
    for b in method.bytes().chain(std::iter::once(b' ')).chain(target.bytes()).chain(std::iter::once(b'\n')).chain(body.bytes()) {
        h ^= u32::from(b);
        h = h.wrapping_mul(16_777_619);
    }
    format!("{h:08x}")
}

/// The 500 body for a handler err of the request `id` names.
pub fn http_server_handler_error_body(id: &str) -> String {
    format!("Internal Server Error (request {id})")
}

/// The stderr line for that err.
pub fn http_server_handler_error_line(id: &str, err: &str) -> String {
    format!("http.serve: request {id}: handler error: {}", http_server_quote(err))
}

/// The stderr line for a runtime ABORT inside the handler (#4203): the request
/// is answered with the same fixed 500 as an err, and the server keeps
/// serving. `abort` is the text the abort would have printed after `Error: `
/// (or after `PANIC: ` for a `panic(msg)`, which keeps that prefix).
pub fn http_server_handler_abort_line(id: &str, abort: &str) -> String {
    format!("http.serve: request {id}: handler aborted: {}", http_server_quote(abort))
}

pub fn http_server_quote(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            c if almide_rt_errtext_is_escaped(c) => out.push_str(&format!("\\u{{{:x}}}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The fields the server owns (the framing, the connection's lifetime, and
/// `X-Content-Type-Options`, which it always writes as `nosniff`, C-407): a
/// handler's are dropped from its response.
pub const HTTP_SERVER_OWNED_FIELDS: &[&str] = &["connection", "content-length", "transfer-encoding", "keep-alive", "x-content-type-options"];

/// The response bytes for a request of any method but HEAD: see
/// [`http_server_response_bytes_for`].
pub fn http_server_response_bytes(status: i64, headers: &[(String, String)], body: impl AsRef<[u8]>) -> std::vec::Vec<u8> {
    http_server_response_bytes_for(false, status, headers, body)
}

/// The response bytes: status line, the response's headers in order (a
/// handler's `Connection` field dropped — the core owns the connection),
/// `X-Content-Type-Options: nosniff` (a handler's own field dropped),
/// `Connection: close` (unless `keep_alive_ms` keeps the connection, C-475),
/// Content-Length, the body. A HEAD request, a 1xx, a 204 and a 304 get no
/// body (RFC 9110 §6.4.1); 1xx and 204 get no Content-Length either
/// (§8.6). The headers must already have passed [`http_server_bad_header`].
/// The body is bytes: a `Body`'s bytes are sent exactly (#4311).
pub fn http_server_response_bytes_for(head: bool, status: i64, headers: &[(String, String)], body: impl AsRef<[u8]>) -> std::vec::Vec<u8> {
    http_server_response_bytes_on(false, head, status, headers, body)
}

fn http_server_response_bytes_on(keep: bool, head: bool, status: i64, headers: &[(String, String)], body: impl AsRef<[u8]>) -> std::vec::Vec<u8> {
    let body = body.as_ref();
    let informational = (100..200).contains(&status);
    let sends_body = !(head || informational || status == 204 || status == 304);
    let fields: usize = headers.iter().map(|(k, v)| k.len() + v.len() + 4).sum();
    let mut out = std::vec::Vec::with_capacity(128 + fields + if sends_body { body.len() } else { 0 });
    let _ = std::io::Write::write_fmt(&mut out, format_args!("HTTP/1.1 {} {}\r\n", status, http_server_reason(status)));
    for (k, v) in headers {
        if HTTP_SERVER_OWNED_FIELDS.iter().any(|f| k.eq_ignore_ascii_case(f)) {
            continue;
        }
        out.extend_from_slice(k.as_bytes());
        out.extend_from_slice(b": ");
        out.extend_from_slice(v.as_bytes());
        out.extend_from_slice(b"\r\n");
    }
    out.extend_from_slice(b"X-Content-Type-Options: nosniff\r\n");
    if !keep {
        out.extend_from_slice(b"Connection: close\r\n");
    }
    if !(informational || status == 204) {
        let _ = std::io::Write::write_fmt(&mut out, format_args!("Content-Length: {}\r\n", body.len()));
    }
    out.extend_from_slice(b"\r\n");
    if sends_body {
        out.extend_from_slice(body);
    }
    out
}

/// Write the handler's response and close the connection. Two answers
/// replace it: a header that would split the response (#2822) is a `500`
/// plus one stderr line, and a response that arrives after the request
/// timeout (ADR-0020 §5.7) is a `503`.
pub fn http_server_write(mut conn: HttpServerConn, status: i64, headers: &[(String, String)], body: impl AsRef<[u8]>) -> Result<(), String> {
    let plain = || [("Content-Type".to_string(), "text/plain".to_string())];
    if conn.unread.take().is_some() {
        conn.keep = None;
    }
    if let Some(why) = headers.iter().find_map(|(k, v)| http_server_bad_header(k, v)).or_else(|| http_server_bad_status(status)) {
        eprintln!("http.serve: refused the response: {why}");
        return http_server_send(conn, 500, &plain(), "Internal Server Error");
    }
    if std::time::Instant::now() >= conn.deadline {
        conn.keep = None;
        return http_server_send(conn, 503, &plain(), http_server_reason(503));
    }
    http_server_send(conn, status, headers, body)
}

/// Answer with the server's own refusal and close: the handler gave up
/// because [`HttpServerConn::receive`] had no body to give it.
pub fn http_server_refuse(mut conn: HttpServerConn) -> Result<(), String> {
    let status = conn.refused.map_or(400, |no_body| no_body.status);
    conn.keep = None;
    let plain = [("Content-Type".to_string(), "text/plain".to_string())];
    http_server_write(conn, status, &plain, http_server_reason(status))
}

fn http_server_send(conn: HttpServerConn, status: i64, headers: &[(String, String)], body: impl AsRef<[u8]>) -> Result<(), String> {
    let keep = conn.keep.is_some_and(|rest| rest.room());
    let bytes = http_server_response_bytes_on(keep, conn.head, status, headers, body);
    match conn.out {
        HttpServerOut::Stream(stream) => http_server_put(stream, &bytes),
        HttpServerOut::Owed(owed) => owed.pay((bytes, keep)),
        HttpServerOut::Worker(reply, gate) => {
            gate.update(|c| c.1 += 1);
            reply.send((bytes, keep)).map_err(|_| {
                gate.update(|c| c.1 -= 1);
                "the connection's worker is gone".to_string()
            })
        }
    }
}

const HTTP_SERVER_SLOWEST_READER: u64 = 32 * 1024;

fn http_server_piece(left: usize) -> usize {
    if cfg!(target_os = "linux") { left } else { left.min(64 * 1024) }
}

/// Write all of `bytes` to a stream whose write timeout is `stall_ms`, within
/// `stall_ms` and a second for each `slowest` bytes.
pub fn http_server_give(stream: &mut std::net::TcpStream, bytes: &[u8], stall_ms: u64, slowest: u64) -> std::io::Result<()> {
    let until = http_server_after(std::time::Instant::now(), stall_ms.saturating_add((bytes.len() as u64).saturating_mul(1000) / slowest.max(1)));
    let mut rest = bytes;
    while !rest.is_empty() {
        match std::io::Write::write(stream, &rest[..http_server_piece(rest.len())]) {
            Ok(0) => return Err(std::io::Error::from(std::io::ErrorKind::WriteZero)),
            Ok(n) => rest = &rest[n..],
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
        if !rest.is_empty() && std::time::Instant::now() >= until {
            return Err(std::io::Error::new(std::io::ErrorKind::TimedOut, "the client takes the answer too slowly"));
        }
    }
    Ok(())
}

fn http_server_put(mut stream: std::net::TcpStream, bytes: &[u8]) -> Result<(), String> {
    let _ = stream.set_write_timeout(Some(std::time::Duration::from_millis(HTTP_SERVER_DRAIN_MS)));
    let sent = http_server_give(&mut stream, bytes, HTTP_SERVER_DRAIN_MS, HTTP_SERVER_SLOWEST_READER).map_err(|e| e.to_string());
    let _ = stream.shutdown(std::net::Shutdown::Write);
    let until = std::time::Instant::now() + std::time::Duration::from_millis(250);
    let mut sink = [0u8; 16 * 1024];
    let mut drained = 0usize;
    while drained < 1 << 20 {
        let Some(left) = http_server_timeout(until) else { break };
        if stream.set_read_timeout(Some(left)).is_err() {
            break;
        }
        match std::io::Read::read(&mut stream, &mut sink) {
            Ok(0) | Err(_) => break,
            Ok(n) => drained += n,
        }
    }
    sent
}
