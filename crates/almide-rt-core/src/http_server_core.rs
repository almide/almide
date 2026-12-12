// The HTTP server core (#2650) — ONE definition of how `http.serve` binds,
// reads a request and writes a response, shared verbatim between the splice
// template (runtime/rs/src/http.rs `include!`s this file; the embed resolver
// inlines it) and the embedded wasm host (almide-wasm-run links it and serves
// the guest's serve ops 70..=72 with these functions). Requests and responses
// travel as plain tuples — the AlmideHttp{Request,Response} wrappers live in
// http.rs, the guest's List[String] reps in stdlib/http_serve.almd.
//
// EVERY byte written here is a cross-lane observable (C-367): the status
// line and its reason table, the header order, the Content-Length line, the
// close after one response, the limits' answers (413 / 400 / 503, #2823;
// 408 for a request head not whole by the header deadline, #4021, C-389).
// Change it here and both lanes change together.

// Splice discipline (see http_client_core.rs): NO `use` lines — every std
// path is written fully qualified, so this text imports nothing that could
// collide with http.rs's or the client core's imports in the flat module.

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
    // The text std gave a port outside 0..=65535 when the address was parsed
    // from `0.0.0.0:<port>`.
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
            header_timeout_ms: HTTP_SERVER_HEADER_TIMEOUT_MS,
            max_in_flight: usize::try_from(max_in_flight.max(1)).unwrap_or(1),
            keep_alive_ms: 0,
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
    header_timeout_ms: HTTP_SERVER_HEADER_TIMEOUT_MS,
    max_in_flight: HTTP_SERVER_MAX_IN_FLIGHT,
    keep_alive_ms: 0,
};

/// The longest request line and header line (`414` / `431` beyond), and the
/// most header lines (`431` beyond).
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
}

/// Where a response's bytes go: straight onto the socket (the sequential
/// [`http_server_next_with`]), or to the pool worker that read the request
/// and that writes the bytes, so a client slow to read its answer holds
/// that worker, never the thread running the handler (#4021).
enum HttpServerOut {
    Stream(std::net::TcpStream),
    Worker(std::sync::mpsc::SyncSender<HttpServerBytes>, std::sync::Arc<HttpServerGate>),
    /// The thread that read the request runs its handler and writes the
    /// answer itself, unless the clock answered first ([`HttpServerDesk`]).
    Owed(std::sync::Arc<HttpServerOwed>),
}

/// A response on the wire, and whether its connection is kept.
type HttpServerBytes = (std::vec::Vec<u8>, bool);

/// The time a read may take and the answer when it runs out: `408` for the
/// request head under the header deadline, `503` under the request timeout.
#[derive(Clone, Copy)]
struct HttpServerClock {
    at: std::time::Instant,
    late: i64,
}

impl HttpServerClock {
    /// The head's clock and the body's, both counted from `accepted`.
    fn for_request(accepted: std::time::Instant, limits: &HttpServerLimits) -> (HttpServerClock, HttpServerClock) {
        let total = http_server_after(accepted, limits.request_timeout_ms);
        let head = http_server_after(accepted, limits.header_timeout_ms);
        let body = HttpServerClock { at: total, late: 503 };
        // A request timeout shorter than the header deadline governs the head too.
        let head = if head < total { HttpServerClock { at: head, late: 408 } } else { body };
        (head, body)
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

/// Why a request was not handed to the handler: a connection closed or
/// silent before its first byte is dropped unanswered; anything else is
/// answered by the core with a status and the connection closes.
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
                return Some((HttpServerConn { out: HttpServerOut::Stream(stream), head, deadline, keep: None }, req));
            }
            Err(HttpServerReject::Drop) => {}
            Err(HttpServerReject::Status(status)) => {
                let _ = http_server_put(stream, &http_server_refusal_bytes(status));
            }
        }
    }
}

/// The bytes of the core's own refusal: `<status>` with its reason as a
/// `text/plain` body.
fn http_server_refusal_bytes(status: i64) -> std::vec::Vec<u8> {
    let headers = [("Content-Type".to_string(), "text/plain".to_string())];
    http_server_response_bytes_for(false, status, &headers, http_server_reason(status))
}

// ── Connections kept open (#5139, C-475) ──
//
// Under `keep_alive_ms` a connection whose answer is written waits that long
// for another request, on the thread that served it. Only a request that can
// be followed by another keeps it: HTTP/1.1, no `close` in its `Connection`
// field, and no byte read past its own end (a pipelined request read with it
// meets `Connection: close` and is the client's to send again, as it is
// without keep-alive; one that arrives later is simply the next request).
//
// A connection kept holds a place under `max_in_flight`, so the last place is
// never given to one. When a connection takes the last place, the one that has
// waited longest is closed; with none waiting, the next answer says
// `Connection: close`. A client that keeps its connection can therefore delay
// a new one by a request at most, never by its idle time.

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

/// One kept connection: since when it waits, and its stream, while it does.
#[derive(Default)]
struct HttpServerWaiting(std::sync::Mutex<Option<(std::time::Instant, std::sync::Arc<std::net::TcpStream>)>>);

impl HttpServerWaiting {
    fn lock(&self) -> std::sync::MutexGuard<'_, Option<(std::time::Instant, std::sync::Arc<std::net::TcpStream>)>> {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Give up its place, if it waits: its thread's read ends.
    fn wake(&self) -> bool {
        let waiting = self.lock().take();
        if let Some((_, stream)) = &waiting {
            http_server_wake(stream);
        }
        waiting.is_some()
    }
}

impl HttpServerRest {
    /// Whether a connection may be kept now.
    fn room(&self) -> bool {
        let order = std::sync::atomic::Ordering::SeqCst;
        !(self.wanted.load(order) || self.closed.load(order) || http_server_stopping())
    }

    fn all(&self) -> std::sync::MutexGuard<'_, std::vec::Vec<std::sync::Arc<HttpServerWaiting>>> {
        self.kept.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Every place is taken (`true`: the connection that has waited longest
    /// gives its own up), or one is free again.
    fn want(&self, wanted: bool) {
        self.wanted.store(wanted, std::sync::atomic::Ordering::SeqCst);
        if !wanted {
            return;
        }
        let mut waiting: std::vec::Vec<_> = self.all().iter().filter_map(|w| w.lock().as_ref().map(|(since, _)| (*since, w.clone()))).collect();
        waiting.sort_by_key(|(since, _)| *since);
        // One that has its request by now keeps its place: ask the next.
        let _ = waiting.iter().any(|(_, w)| w.wake());
    }

    /// The server is stopping: no connection waits any more.
    fn close(&self) {
        self.closed.store(true, std::sync::atomic::Ordering::SeqCst);
        for waiting in self.all().iter() {
            waiting.wake();
        }
    }
}

/// One connection's requests, from accept to close.
struct HttpServerVisit<'a> {
    rest: &'a std::sync::Arc<HttpServerRest>,
    /// When it was accepted, until its first request has been read.
    accepted: Option<std::time::Instant>,
    waiting: Option<std::sync::Arc<HttpServerWaiting>>,
    /// The read timeout its socket has ([`HttpServerReader`]).
    timeout: Option<std::time::Duration>,
}

impl<'a> HttpServerVisit<'a> {
    fn new(accepted: std::time::Instant, rest: &'a std::sync::Arc<HttpServerRest>) -> HttpServerVisit<'a> {
        HttpServerVisit { rest, accepted: Some(accepted), waiting: None, timeout: None }
    }

    /// Wait up to `ms` for the first byte of the next request; answers when it
    /// came. `None` closes the connection: nothing came, the client left, or
    /// its place was given up. A request that arrives at that very moment goes
    /// unanswered, and its handler has not run.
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
        // Gone: its place was given up.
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

/// End the read a thread is waiting in on `stream`. Windows ends it only with
/// the whole connection.
fn http_server_wake(stream: &std::net::TcpStream) {
    let _ = stream.shutdown(if cfg!(windows) { std::net::Shutdown::Both } else { std::net::Shutdown::Read });
}

/// Whether a byte arrives in the idle time `since`..`until`; it stays in the
/// buffer. The first read waits for the whole of that time and not for what is
/// left of it some nanoseconds later, so a connection that waits again and
/// again asks for the same read timeout, which its socket has already. A read
/// that ends early is tried again for what is left.
fn http_server_first_byte(reader: &mut HttpServerReader<'_>, since: std::time::Instant, until: std::time::Instant) -> bool {
    let mut left = Some(until.saturating_duration_since(since)).filter(|idle| !idle.is_zero());
    while let Some(wait) = left {
        if reader.wait_at_most(wait).is_err() {
            return false;
        }
        match std::io::BufRead::fill_buf(&mut reader.bytes) {
            Ok(bytes) => return !bytes.is_empty(),
            Err(e) => match e.kind() {
                // Interrupted, or out of time: look at the clock.
                std::io::ErrorKind::Interrupted | std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut => {}
                _ => return false,
            },
        }
        left = http_server_timeout(until);
    }
    false
}

/// A request read whole, with the connection it came on.
struct HttpServerReceived {
    stream: std::net::TcpStream,
    req: HttpServerRequest,
    deadline: std::time::Instant,
    keep: Option<std::sync::Arc<HttpServerRest>>,
}

/// The next request on `stream`: the first one's clocks run from its accept, a
/// later one's from its first byte. A request the limits refuse is
/// answered here and closes the connection; `None` when the connection is done.
fn http_server_receive(
    stream: std::net::TcpStream,
    visit: &mut HttpServerVisit<'_>,
    limits: &HttpServerLimits,
) -> Option<HttpServerReceived> {
    http_server_receive_after(stream, visit, limits, &mut |visit, stream, reader| visit.wait(stream, reader, limits.keep_alive_ms))
}

/// [`http_server_receive`], where `came` answers when a kept connection's next
/// request began, or `None` to close it: the wait on its own thread, or the
/// kernel's word that it is readable ([`HttpServerDesk::parked`]).
fn http_server_receive_after(
    stream: std::net::TcpStream,
    visit: &mut HttpServerVisit<'_>,
    limits: &HttpServerLimits,
    came: &mut dyn FnMut(&mut HttpServerVisit<'_>, &std::sync::Arc<std::net::TcpStream>, &mut HttpServerReader<'_>) -> Option<std::time::Instant>,
) -> Option<HttpServerReceived> {
    let accepted = visit.accepted.take();
    // Once for the whole connection: how long a kept answer's write may take.
    if accepted.is_some() && limits.keep_alive_ms > 0 {
        let _ = stream.set_write_timeout(Some(std::time::Duration::from_millis(HTTP_SERVER_DRAIN_MS)));
    }
    let stream = std::sync::Arc::new(stream);
    let (read, alone) = {
        let mut reader = HttpServerReader::new(&stream, visit.timeout);
        let at = match accepted {
            Some(at) => at,
            None => came(visit, &stream, &mut reader)?,
        };
        let read = http_server_read_request(&mut reader, at, limits);
        visit.timeout = reader.timeout;
        (read, reader.bytes.buffer().is_empty())
    };
    let stream = std::sync::Arc::into_inner(stream)?;
    match read {
        Ok((req, deadline, http11)) => {
            let keep = limits.keep_alive_ms > 0 && http11 && alone && !http_server_asks_close(&req.3);
            Some(HttpServerReceived { stream, req, deadline, keep: keep.then(|| visit.rest.clone()) })
        }
        Err(HttpServerReject::Drop) => None,
        Err(HttpServerReject::Status(status)) => {
            let _ = http_server_put(stream, &http_server_refusal_bytes(status));
            None
        }
    }
}

/// `close` among the options of the request's `Connection` fields (RFC 9110
/// §7.6.1).
fn http_server_asks_close(headers: &[(String, String)]) -> bool {
    headers.iter().filter(|(k, _)| k.eq_ignore_ascii_case("connection")).flat_map(|(_, v)| v.split(',')).any(|o| o.trim().eq_ignore_ascii_case("close"))
}

/// Write `bytes` on a connection that is kept; `None` when the client did not
/// take them, which closes it. [`http_server_receive`] bounded the write.
fn http_server_put_kept(mut stream: std::net::TcpStream, bytes: &[u8]) -> Option<std::net::TcpStream> {
    std::io::Write::write_all(&mut stream, bytes).ok()?;
    Some(stream)
}

// ── The connection pool (#4021, ADR-0020 §5.5) ──
//
// One slow client must not stall every other one (slowloris). The pool's
// ACCEPT thread admits up to `max_in_flight` connections; each gets a worker
// thread that reads its request (under the header deadline, then the request
// timeout), hands the parsed request to the serving thread, waits for the
// response's bytes and writes them. A client trickling its head, or slow to
// read its answer, holds one worker — never the thread that runs the handler,
// and never the accept loop. At `max_in_flight` the accept thread stops
// accepting, so new connections wait in the kernel's backlog: the thread
// count is bounded, never one per connection attempt.
//
// The HANDLER still runs on ONE thread, the one that called `serve`, one
// request at a time, in the order requests arrive whole. Natively the app is
// an `Rc<dyn Fn>` built on main's thread, and stdout is a per-thread buffer;
// running handlers on the workers needs the per-worker app factory and the
// process-global stdout of ADR-0020 §5.5 (#2665). The app is already
// instance-closed (E095) and cannot reach a `var` (E008), so that step
// changes timing only. The embedded wasm lane is one instance by design
// (C-367): it serves through this same pool, so its slow-client behaviour is
// native's.

/// The pool's shared counts: connections in flight (accepted, not yet
/// closed) and responses handed to a worker and not yet written.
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

/// One connection's place in the pool, released when its worker ends.
struct HttpServerSlot(std::sync::Arc<HttpServerGate>);

impl Drop for HttpServerSlot {
    fn drop(&mut self) {
        self.0.update(|c| c.0 -= 1);
    }
}

/// A request the pool read whole, or the accept thread's stop.
type HttpServerArrival = Option<(HttpServerConn, HttpServerRequest)>;

/// A running pool: [`HttpServerPool::next`] answers its requests in the order
/// they arrive whole. Dropping it waits until every response handed to a
/// worker has been written (each write is bounded by its own timeout).
pub struct HttpServerPool {
    ready: std::sync::mpsc::Receiver<HttpServerArrival>,
    gate: std::sync::Arc<HttpServerGate>,
    rest: std::sync::Arc<HttpServerRest>,
}

/// Start serving `listener` under `limits` (see the section comment).
pub fn http_server_pool(listener: std::net::TcpListener, limits: HttpServerLimits) -> HttpServerPool {
    let gate = std::sync::Arc::new(HttpServerGate { counts: std::sync::Mutex::new((0, 0)), changed: std::sync::Condvar::new() });
    let (tx, ready) = std::sync::mpsc::channel::<HttpServerArrival>();
    let rest = std::sync::Arc::new(HttpServerRest::default());
    let shared = (gate.clone(), rest.clone());
    // No accept thread (the OS refused one): its sender is gone with it, so
    // `next` answers `None` at once.
    let _ = std::thread::Builder::new()
        .name("almide-serve-accept".into())
        .spawn(move || http_server_accept_loop(listener, limits, shared, tx));
    HttpServerPool { ready, gate, rest }
}

impl HttpServerPool {
    /// The next request read whole; `None` once a shutdown signal arrived
    /// (ADR-0020 §5.6). A request read but not yet handed over when the
    /// signal arrived is closed unanswered, as an unaccepted connection is.
    pub fn next(&self) -> Option<(HttpServerConn, HttpServerRequest)> {
        loop {
            if http_server_stopping() {
                return None;
            }
            match self.ready.recv_timeout(std::time::Duration::from_millis(25)) {
                Ok(Some(arrival)) if !http_server_stopping() => return Some(arrival),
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
        while c.1 > 0 {
            c = match self.gate.changed.wait(c) {
                Ok(c) => c,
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
        // A free slot first: at `max_in_flight` nothing is accepted, and the
        // kernel's backlog holds the next connections.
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
                // Out of descriptors and the like: do not spin.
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
        // A worker that cannot start drops its slot and its stream: that
        // connection closes unanswered.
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
    // The listener closes here: connections not yet accepted are refused.
    drop(listener);
    let _ = tx.send(None);
}

/// One request of a connection: read it, hand it over, write its answer.
/// Answers the connection when it is kept for another.
fn http_server_exchange(
    stream: std::net::TcpStream,
    visit: &mut HttpServerVisit<'_>,
    limits: &HttpServerLimits,
    gate: &std::sync::Arc<HttpServerGate>,
    tx: &std::sync::mpsc::Sender<HttpServerArrival>,
) -> Option<std::net::TcpStream> {
    let HttpServerReceived { stream, req, deadline, keep } = http_server_receive(stream, visit, limits)?;
    let (reply, answer) = std::sync::mpsc::sync_channel::<HttpServerBytes>(1);
    let head = req.0 == "HEAD";
    let conn = HttpServerConn { out: HttpServerOut::Worker(reply, gate.clone()), head, deadline, keep };
    tx.send(Some((conn, req))).ok()?;
    // The answer, or the request timeout (ADR-0020 §5.7, C-475): at the
    // deadline the client is answered `503` and the connection closes,
    // whatever the handler is still doing — a handler that never returns holds
    // no client.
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
            // The late answer is dropped, but it is still waited for: this
            // connection's slot stays taken until its handler has ended, so
            // the handlers running never outnumber `max_in_flight`, and the
            // write it counted is uncounted.
            if answer.recv().is_ok() {
                gate.update(|c| c.1 -= 1);
            }
            None
        }
        // No bytes: the server stopped before handling it, or dropped the
        // connection — it closes unanswered.
        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => None,
    }
}

// ── One thread a connection (#5139) ──
//
// Where every thread can run the handler (natively, with an app factory,
// ADR-0020 §5.5), a request needs no hand-over: one worker accepts the
// connection, reads the request, runs the handler, writes the answer and
// closes, then accepts the next. A worker that takes the last accepting place
// starts another first, up to `max_in_flight`, so accepting never waits for a
// handler while the bound allows it, and the workers ARE the connections in
// flight: at the bound nothing accepts, and the kernel's backlog holds the
// rest. The pool above passed each connection through a new thread, the serving
// thread and a handler thread; for a request of a few hundred bytes that was
// most of the time it took.
//
// What the pool's reading thread did at the deadline — answer `503` while the
// handler is still running — is the CLOCK's here: the thread that called
// `serve` looks at every worker's deadline and answers for the late ones. The
// answer is owed once: whoever takes the stream out of [`HttpServerOwed`]
// writes it, and the other's is dropped.

/// The answer one worker's connection is waiting for.
pub struct HttpServerOwed(std::sync::Mutex<HttpServerDebt>);

/// `due` (the deadline, the stream, is it a HEAD) is there while the handler
/// runs and nobody has answered; `late` is the thread writing the clock's
/// `503`; `kept` is the connection once an answer that keeps it is written.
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

    /// Write `bytes`, when the clock has not answered already.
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

    /// The clock's look at `now`: a connection past its deadline is answered
    /// `503` by a thread of its own, so a client slow to read it delays no
    /// other. Answers the deadline still to come.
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
            // With no thread to be had the connection closes unanswered.
            debt.late = std::thread::Builder::new().name("almide-serve-late".into()).spawn(write).ok();
        }
        None
    }

    /// The handler has ended: the connection is this worker's until the
    /// clock's answer, if it gave one, is written too, and a connection the
    /// handler's side never answered closes here. Answers the connection when
    /// it is kept.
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
    /// Where idle connections wait, when this platform has a poller.
    park: Option<HttpServerPark>,
}

struct HttpServerDeskState {
    /// Gone once the server is stopping; a worker holds it while it accepts.
    listener: Option<std::sync::Arc<std::net::TcpListener>>,
    /// Workers waiting in `accept`, and when one last left it.
    accepting: usize,
    accepted: std::time::Instant,
    /// One for each worker started.
    owed: std::vec::Vec<std::sync::Arc<HttpServerOwed>>,
}

/// One worker's place at the desk.
pub struct HttpServerSeat(std::sync::Arc<HttpServerOwed>);

impl HttpServerDesk {
    pub fn new(listener: std::net::TcpListener, limits: HttpServerLimits) -> HttpServerDesk {
        let address = listener.local_addr().ok();
        let state = HttpServerDeskState { listener: Some(std::sync::Arc::new(listener)), accepting: 0, accepted: std::time::Instant::now(), owed: std::vec::Vec::new() };
        HttpServerDesk { limits, address, rest: std::sync::Arc::new(HttpServerRest::default()), state: std::sync::Mutex::new(state), park: None }
    }

    /// Let idle connections wait in the kernel instead of on a thread each
    /// (see "Connections parked in the kernel"). Where the platform has no
    /// poller, or it cannot be had, the desk is as it was.
    pub fn parked(mut self) -> HttpServerDesk {
        let listener = self.lock().listener.clone();
        if let Some(listener) = listener {
            self.park = HttpServerPark::open(&listener);
        }
        self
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

    /// The workers there are.
    pub fn seated(&self) -> usize {
        self.lock().owed.len()
    }

    /// No worker waits for a connection, and none has got one for a while:
    /// those there are have their hands full.
    pub fn unattended(&self) -> bool {
        let st = self.lock();
        st.listener.is_some() && st.accepting == 0 && st.accepted.elapsed() >= std::time::Duration::from_millis(10)
    }

    /// Gives the seat up when there are more than `most`, its connection
    /// done first; whether it did. Judged and given up in one step, so of the
    /// workers that ask together only as many leave as there are too many.
    pub fn step_down(&self, seat: &HttpServerSeat, most: usize) -> bool {
        seat.0.settle();
        let mut st = self.lock();
        let over = st.owed.len() > most.max(1);
        if over {
            st.owed.retain(|o| !std::sync::Arc::ptr_eq(o, &seat.0));
        }
        over
    }

    /// The seat's worker could not be started.
    pub fn leave(&self, seat: &HttpServerSeat) {
        self.lock().owed.retain(|o| !std::sync::Arc::ptr_eq(o, &seat.0));
    }

    /// Accept one connection. `None` once the server is stopping. `grow` is
    /// called when no other worker is accepting any more, and answers whether
    /// it started one.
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
            let alone = {
                let mut st = self.lock();
                st.accepting -= 1;
                st.accepted = at;
                st.accepting == 0
            };
            if http_server_stopping() {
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
                // Out of descriptors and the like: do not spin.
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
        self.serve_until(seat, grow, &|| false, answer);
    }

    /// [`Self::serve`], ended by `done` too, asked each time a connection is
    /// done.
    pub fn serve_until(
        &self,
        seat: &HttpServerSeat,
        grow: &dyn Fn() -> bool,
        done: &dyn Fn() -> bool,
        answer: &mut dyn FnMut(HttpServerConn, HttpServerRequest),
    ) {
        if let Some(park) = &self.park {
            return self.serve_parked(park, seat, grow, done, answer);
        }
        while let Some((stream, accepted)) = self.accept(grow) {
            let mut visit = HttpServerVisit::new(accepted, &self.rest);
            let mut next = Some(stream);
            while let Some(stream) = next {
                next = self.exchange(seat, stream, &mut visit, answer);
            }
            if done() {
                return;
            }
        }
    }

    /// One request of a connection; answers the connection when it is kept.
    fn exchange(
        &self,
        seat: &HttpServerSeat,
        stream: std::net::TcpStream,
        visit: &mut HttpServerVisit<'_>,
        answer: &mut dyn FnMut(HttpServerConn, HttpServerRequest),
    ) -> Option<std::net::TcpStream> {
        let received = http_server_receive(stream, visit, &self.limits);
        self.answer_received(seat, received?, answer)
    }

    /// Hand a request read whole to `answer`; the connection when it is kept.
    fn answer_received(
        &self,
        seat: &HttpServerSeat,
        HttpServerReceived { stream, req, deadline, keep }: HttpServerReceived,
        answer: &mut dyn FnMut(HttpServerConn, HttpServerRequest),
    ) -> Option<std::net::TcpStream> {
        if http_server_stopping() {
            return None;
        }
        let head = req.0 == "HEAD";
        seat.0.lock().due = Some((deadline, stream, head));
        answer(HttpServerConn { out: HttpServerOut::Owed(seat.0.clone()), head, deadline, keep }, req);
        seat.0.settle()
    }

    /// The clock, on the thread that called `serve`: answer for the handlers
    /// past their deadline until every worker has ended (`working`). On a
    /// shutdown signal it closes the listener and wakes the workers waiting
    /// on it; those with a request answer it first.
    pub fn watch(&self, working: &dyn Fn() -> bool) {
        let tick = std::time::Duration::from_millis(25);
        while working() {
            let owed = self.lock().owed.clone();
            let now = std::time::Instant::now();
            let next = owed.iter().filter_map(|o| o.check(now)).min();
            // A parked connection past its time is woken, and closes.
            let next = match &self.park {
                Some(park) => next.into_iter().chain(park.sweep(now)).min(),
                None => next,
            };
            let wait = next.map_or(tick, |at| at.saturating_duration_since(now).min(tick));
            if http_server_stopping() {
                self.rest.close();
                let accepting = {
                    let mut st = self.lock();
                    st.listener = None;
                    st.accepting
                };
                // A blocking accept wakes for a connection only; parked
                // workers look at the signal at least once a tick.
                if let (true, None, Some(at)) = (accepting > 0, &self.park, self.address) {
                    let ip = match at.ip() {
                        std::net::IpAddr::V4(ip) if ip.is_unspecified() => std::net::Ipv4Addr::LOCALHOST.into(),
                        std::net::IpAddr::V6(ip) if ip.is_unspecified() => std::net::Ipv6Addr::LOCALHOST.into(),
                        ip => ip,
                    };
                    for _ in 0..accepting {
                        let _ = std::net::TcpStream::connect_timeout(&std::net::SocketAddr::new(ip, at.port()), tick);
                    }
                }
                std::thread::sleep(wait.min(std::time::Duration::from_millis(2)));
                continue;
            }
            // A deadline under the tick that a worker set since the look above
            // is met at the next one: the tick is the 503's slack.
            std::thread::sleep(wait);
        }
    }
}

// ── Connections parked in the kernel (#5139) ──
//
// With a thread for each connection, every request on a kept connection is a
// thread put to sleep and woken: at 32 connections on 4 cores that was one
// switch a request, where hyper's few threads take several ready connections
// at a wake (0.34 a request), and hyper answered more requests a second.
//
// A parked desk keeps the threads to the cores. A connection waiting for its
// first or its next request is parked: its socket is armed in the poller
// (http_poll_sys.rs, one-shot) and no thread holds it. Workers wait in the
// poller and take what is ready, several at a wake; each connection taken is
// served as before — its request read under the same clocks, its handler run
// on the worker, its answer written — and parked again when kept. So the
// reading, the limits and the answers are the desk's own, unchanged.
//
// What a waiting thread did is done this way:
// - a kept connection waits at most `keep_alive_ms`, and a new one gets its
//   first byte by the header deadline, or it is closed unanswered: the clock
//   ([`HttpServerDesk::watch`]) wakes a parked connection past its time with
//   the same `shutdown(Read)` a waiting thread was woken with, and the worker
//   that takes it closes it;
// - giving a kept connection's place up (`max_in_flight`) and the stop wake it
//   the same way, through its [`HttpServerWaiting`];
// - at `max_in_flight` connections the listener is not armed again, so the
//   kernel's backlog holds the rest, as it did.
//
// Workers are started up to the number of cores while none waits in the
// poller; past that only when none has waited for a while (`unattended`), as
// when every worker runs a long handler. A worker that reads a request whose
// client trickles it holds that worker for the request's own deadlines, as a
// thread did.

/// The poller's token of the listening socket.
const HTTP_SERVER_LISTENER: u64 = u64::MAX;

/// Ready connections a worker takes from one wait.
const HTTP_SERVER_BATCH: usize = 8;

/// A connection that waits in the poller.
struct HttpServerParked {
    stream: std::sync::Arc<std::net::TcpStream>,
    /// When it was accepted, until its first request has been read.
    accepted: Option<std::time::Instant>,
    waiting: Option<std::sync::Arc<HttpServerWaiting>>,
    timeout: Option<std::time::Duration>,
    /// Closed unanswered when nothing came by then.
    until: std::time::Instant,
    /// Armed in the poller before (and fired since).
    armed: bool,
}

/// The parked connections, by token: a slot's index and its generation, so a
/// token whose connection has gone never names the next one in that slot.
#[derive(Default)]
struct HttpServerLot {
    slots: std::vec::Vec<(u32, Option<HttpServerParked>)>,
    free: std::vec::Vec<usize>,
    /// Connections accepted and not yet closed.
    conns: usize,
    /// The listener is armed, or a worker is accepting on it.
    listening: bool,
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
struct HttpServerPark {
    poller: almide_http_poll_sys::Poller,
    listener: std::sync::Arc<std::net::TcpListener>,
    lot: std::sync::Mutex<HttpServerLot>,
    cores: usize,
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
#[allow(dead_code)]
struct HttpServerPark {
    listener: std::sync::Arc<std::net::TcpListener>,
    lot: std::sync::Mutex<HttpServerLot>,
    cores: usize,
}

impl HttpServerPark {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn open(listener: &std::sync::Arc<std::net::TcpListener>) -> Option<HttpServerPark> {
        let poller = almide_http_poll_sys::Poller::new().ok()?;
        listener.set_nonblocking(true).ok()?;
        if poller.arm(std::os::fd::AsFd::as_fd(&**listener), HTTP_SERVER_LISTENER, false).is_err() {
            let _ = listener.set_nonblocking(false);
            return None;
        }
        let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
        let lot = HttpServerLot { listening: true, ..HttpServerLot::default() };
        Some(HttpServerPark { poller, listener: listener.clone(), lot: std::sync::Mutex::new(lot), cores })
    }

    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    fn open(_listener: &std::sync::Arc<std::net::TcpListener>) -> Option<HttpServerPark> {
        None
    }

    fn lot(&self) -> std::sync::MutexGuard<'_, HttpServerLot> {
        self.lot.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn arm(&self, fd: std::os::fd::BorrowedFd<'_>, token: u64, again: bool) -> bool {
        self.poller.arm(fd, token, again).is_ok()
    }

    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    fn arm(&self, _fd: (), _token: u64, _again: bool) -> bool {
        false
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn ready(&self, out: &mut std::vec::Vec<u64>) {
        if self.poller.wait(out, HTTP_SERVER_BATCH, std::time::Duration::from_millis(25)).is_err() {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    fn ready(&self, _out: &mut std::vec::Vec<u64>) {}

    /// Park `p` and arm it; a connection that cannot be armed closes.
    fn put(&self, p: HttpServerParked) -> bool {
        let stream = p.stream.clone();
        let again = p.armed;
        let token = {
            let mut lot = self.lot();
            let at = match lot.free.pop() {
                Some(at) => at,
                None => {
                    lot.slots.push((0, None));
                    lot.slots.len() - 1
                }
            };
            let slot = &mut lot.slots[at];
            slot.0 = slot.0.wrapping_add(1);
            slot.1 = Some(HttpServerParked { armed: true, ..p });
            (u64::from(slot.0) << 32) | at as u64
        };
        // Armed after it is in the lot: it may fire at once, on another worker.
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        let armed = self.arm(std::os::fd::AsFd::as_fd(&*stream), token, again);
        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        let armed = self.arm((), token, again);
        if !armed {
            drop(self.take(token));
            return false;
        }
        true
    }

    /// The connection `token` names, out of the lot; `None` once it is gone.
    fn take(&self, token: u64) -> Option<HttpServerParked> {
        let at = (token & u64::from(u32::MAX)) as usize;
        let mut lot = self.lot();
        let slot = lot.slots.get_mut(at)?;
        if u64::from(slot.0) != token >> 32 {
            return None;
        }
        let p = slot.1.take()?;
        lot.free.push(at);
        Some(p)
    }

    /// Wake each connection past its time; answers the next time to come.
    fn sweep(&self, now: std::time::Instant) -> Option<std::time::Instant> {
        let mut next: Option<std::time::Instant> = None;
        let mut late = std::vec::Vec::new();
        for (_, slot) in self.lot().slots.iter_mut() {
            let Some(p) = slot else { continue };
            if p.until <= now {
                // Once: the worker that takes it closes it.
                p.until = http_server_after(now, 60 * 60 * 1000);
                late.push((p.stream.clone(), p.waiting.clone()));
            } else {
                next = Some(next.map_or(p.until, |n| n.min(p.until)));
            }
        }
        for (stream, waiting) in late {
            match waiting {
                Some(w) => {
                    w.wake();
                }
                None => http_server_wake(&stream),
            }
        }
        next
    }
}

/// The stream alone. The other holders of a parked connection's stream hold it
/// for a moment only — the worker that parked it until its arm returns (it may
/// fire before), a sweep or a giving-up until its `shutdown` — so this waits
/// them out.
fn http_server_unshare(mut stream: std::sync::Arc<std::net::TcpStream>) -> std::net::TcpStream {
    loop {
        match std::sync::Arc::try_unwrap(stream) {
            Ok(alone) => return alone,
            Err(shared) => {
                stream = shared;
                std::thread::yield_now();
            }
        }
    }
}

impl HttpServerDesk {
    /// [`Self::serve_until`] on a parked desk: take ready connections from the
    /// poller until the server is stopping or `done`.
    fn serve_parked(
        &self,
        park: &HttpServerPark,
        seat: &HttpServerSeat,
        grow: &dyn Fn() -> bool,
        done: &dyn Fn() -> bool,
        answer: &mut dyn FnMut(HttpServerConn, HttpServerRequest),
    ) {
        let mut ready: std::vec::Vec<u64> = std::vec::Vec::with_capacity(HTTP_SERVER_BATCH);
        loop {
            if http_server_stopping() {
                return;
            }
            let Some(token) = ready.pop() else {
                self.lock().accepting += 1;
                park.ready(&mut ready);
                let mut st = self.lock();
                st.accepting -= 1;
                st.accepted = std::time::Instant::now();
                continue;
            };
            // One worker waits in the poller while there are cores for it.
            let waits = self.lock().accepting;
            if waits == 0 && self.seated() < park.cores {
                grow();
            }
            if token == HTTP_SERVER_LISTENER {
                self.take_new(park);
            } else if let Some(p) = park.take(token) {
                self.serve_ready(park, seat, p, answer);
            }
            if ready.is_empty() && done() {
                return;
            }
        }
    }

    /// Accept what the listener holds, up to `max_in_flight`, and park it.
    fn take_new(&self, park: &HttpServerPark) {
        let max = self.limits.max_in_flight.max(1);
        loop {
            if http_server_stopping() {
                return;
            }
            if park.lot().conns >= max {
                break;
            }
            let (stream, _) = match park.listener.accept() {
                Ok(s) => s,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                // Out of descriptors and the like: do not spin.
                Err(_) => {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                    break;
                }
            };
            let at = std::time::Instant::now();
            // An accepted socket inherits the listener's non-blocking mode on
            // some systems; its reads are bounded by timeouts instead.
            if stream.set_nonblocking(false).is_err() {
                continue;
            }
            let full = {
                let mut lot = park.lot();
                lot.conns += 1;
                lot.conns >= max
            };
            if full {
                self.rest.want(true);
            }
            let (head, _) = HttpServerClock::for_request(at, &self.limits);
            let p = HttpServerParked { stream: std::sync::Arc::new(stream), accepted: Some(at), waiting: None, timeout: None, until: head.at, armed: false };
            if !park.put(p) {
                self.closed(park);
            }
        }
        let again = {
            let mut lot = park.lot();
            lot.listening = lot.conns < max;
            lot.listening
        };
        if again {
            self.arm_listener(park);
        }
    }

    fn arm_listener(&self, park: &HttpServerPark) {
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        let _ = park.arm(std::os::fd::AsFd::as_fd(&*park.listener), HTTP_SERVER_LISTENER, true);
        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        let _ = park.arm((), HTTP_SERVER_LISTENER, true);
    }

    /// A connection closed: its place is free, and the listener is armed
    /// again when it was full.
    fn closed(&self, park: &HttpServerPark) {
        let max = self.limits.max_in_flight.max(1);
        let again = {
            let mut lot = park.lot();
            lot.conns = lot.conns.saturating_sub(1);
            let again = !lot.listening && lot.conns < max;
            if again {
                lot.listening = true;
            }
            again
        };
        if again && !http_server_stopping() {
            self.rest.want(false);
            self.arm_listener(park);
        }
    }

    /// One parked connection the poller says is ready: its request, if one
    /// came, served; parked again when it is kept, else closed.
    fn serve_ready(&self, park: &HttpServerPark, seat: &HttpServerSeat, p: HttpServerParked, answer: &mut dyn FnMut(HttpServerConn, HttpServerRequest)) {
        let HttpServerParked { stream, accepted, waiting, timeout, .. } = p;
        let mut visit = HttpServerVisit { rest: &self.rest, accepted, waiting, timeout };
        // A kept connection's place: gone when it was given up or its idle
        // time ran out ([`HttpServerPark::sweep`]), which closes it.
        let had = visit.waiting.as_ref().and_then(|w| w.lock().take()).is_some();
        let kept = match http_server_unshare(stream) {
            stream if visit.accepted.is_some() || had => {
                let mut came = |_: &mut HttpServerVisit<'_>, _: &std::sync::Arc<std::net::TcpStream>, _: &mut HttpServerReader<'_>| {
                    Some(std::time::Instant::now())
                };
                http_server_receive_after(stream, &mut visit, &self.limits, &mut came).and_then(|r| self.answer_received(seat, r, answer))
            }
            _ => None,
        };
        let Some(stream) = kept else {
            drop(visit);
            return self.closed(park);
        };
        if !self.rest.room() {
            drop(visit);
            return self.closed(park);
        }
        let now = std::time::Instant::now();
        let stream = std::sync::Arc::new(stream);
        let rest = self.rest.clone();
        let waiting = visit.waiting.get_or_insert_with(|| {
            let waiting = std::sync::Arc::new(HttpServerWaiting::default());
            rest.all().push(waiting.clone());
            waiting
        });
        *waiting.lock() = Some((now, stream.clone()));
        let p = HttpServerParked {
            stream,
            accepted: None,
            waiting: visit.waiting.take(),
            timeout: visit.timeout,
            until: http_server_after(now, self.limits.keep_alive_ms),
            armed: true,
        };
        drop(visit);
        if !park.put(p) {
            self.closed(park);
        }
    }
}

// ── Shutdown (ADR-0020 §5.6, #2692, C-367) ──
//
// On the first SIGTERM or SIGINT (Ctrl-C / Ctrl-Break on Windows) a socket
// host stops accepting, lets the request in flight finish, flushes stdout and
// returns from `http.serve`. A second signal, or a drain that outlasts the
// request timeout, flushes and exits 1 — never a 128+signal code (C-350).
//
// This core holds the part both lanes share and that needs no `unsafe`: the
// signal count, the accept loop's stop test (above), and the WATCHER thread.
// Installing the handler is each host's own: the native runtime calls the C
// `signal` / `SetConsoleCtrlHandler` directly (runtime/rs/src/http.rs), the
// embedded host uses the `ctrlc` crate (almide-wasm-run/src/host_serve.rs).
// Either handler only calls `http_server_signal`, which is async-signal-safe
// (one atomic add).
//
// The handler runs on one thread, so "in flight" is at most the one request
// the serving thread is handling, plus the responses the pool's workers are
// still writing (dropping the pool waits for those, #4021); the watcher never
// touches them. When handlers run on the workers (§5.5, #2665) the drain
// waits for every worker's request instead, and the forced path gets a
// process-global stdout buffer to flush from any thread.

/// Shutdown signals received since the server armed (see
/// [`http_server_watch`]).
pub static HTTP_SERVER_SIGNALS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// The drain bound: `request_timeout_ms`'s default (ADR-0020 §5.7). A
/// request still in flight this long after the first signal is abandoned and
/// the run ends as a forced stop.
pub const HTTP_SERVER_DRAIN_MS: u64 = 30_000;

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
/// run `drain_ms` (the server's `request_timeout_ms`; [`HTTP_SERVER_DRAIN_MS`]
/// for `http.serve`), it calls `force`, every tick until the process ends:
/// `force` flushes stdout and exits 1, and returns when the buffer is held by
/// a print in progress, to be called again on the next tick.
pub fn http_server_watch(listener: &std::net::TcpListener, drain_ms: u64, force: Box<dyn Fn() + Send>) -> HttpServerWatch {
    HTTP_SERVER_SIGNALS.store(0, std::sync::atomic::Ordering::SeqCst);
    let port = listener.local_addr().map(|a| a.port()).ok();
    let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let seen = done.clone();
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
                    if http_server_forced() || from.elapsed() >= std::time::Duration::from_millis(drain_ms) {
                        force();
                    }
                }
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
        })
        .ok();
    HttpServerWatch { done, thread }
}

// ── Reading a request (#2823) ──
//
// Every read is bounded: by the request's deadline (the socket's read timeout
// is set to what is left before each read, so a client trickling bytes cannot
// stretch it), by the line length, the header count and the body limit. The
// body is allocated only up to the limit, never from the declared length.

/// A connection's bytes, and the read timeout its socket has, as this code
/// last set it: asking for the same one again is no system call.
struct HttpServerReader<'a> {
    bytes: std::io::BufReader<&'a std::net::TcpStream>,
    /// `None`: none was set yet.
    timeout: Option<std::time::Duration>,
}

impl<'a> HttpServerReader<'a> {
    fn new(stream: &'a std::net::TcpStream, timeout: Option<std::time::Duration>) -> HttpServerReader<'a> {
        HttpServerReader { bytes: std::io::BufReader::new(stream), timeout }
    }

    /// Let each read from here on take `time` at most.
    fn wait_at_most(&mut self, time: std::time::Duration) -> std::io::Result<()> {
        if self.timeout != Some(time) {
            self.bytes.get_ref().set_read_timeout(Some(time))?;
            self.timeout = Some(time);
        }
        Ok(())
    }
}

fn http_server_timeout(deadline: std::time::Instant) -> Option<std::time::Duration> {
    let left = deadline.saturating_duration_since(std::time::Instant::now());
    (!left.is_zero()).then_some(left)
}

/// Buffered bytes, refilled under the deadline. `Ok(&[])` is the peer's EOF.
fn http_server_fill<'a>(
    reader: &'a mut HttpServerReader<'_>,
    clock: HttpServerClock,
    started: bool,
) -> Result<&'a [u8], HttpServerReject> {
    // Nothing read yet: a silent or vanished connection is dropped. Past the
    // first byte, running out of time is the clock's answer: the header
    // deadline's 408 while the head is read, the request timeout's 503 after.
    let late = if started { HttpServerReject::Status(clock.late) } else { HttpServerReject::Drop };
    let Some(left) = http_server_timeout(clock.at) else {
        return Err(late);
    };
    // Bytes already here are read without asking the kernel for anything.
    if reader.bytes.buffer().is_empty() && reader.wait_at_most(left).is_err() {
        return Err(HttpServerReject::Drop);
    }
    // An interrupted read moved no bytes: read again (EINTR under
    // SO_RCVTIMEO — the client core's `http_read_retrying` says why). The
    // retry is a separate call so the borrow of the buffer ends with it.
    while let Err(e) = std::io::BufRead::fill_buf(&mut reader.bytes) {
        if e.kind() == std::io::ErrorKind::Interrupted {
            continue;
        }
        return Err(if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) {
            late
        } else {
            HttpServerReject::Drop
        });
    }
    std::io::BufRead::fill_buf(&mut reader.bytes).map_err(|_| HttpServerReject::Drop)
}

/// One line without its line ending; `too_long` answers a line over the limit.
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
            // EOF: before the first byte the peer just left; mid-request the
            // request is cut short.
            return Err(if started || !line.is_empty() { HttpServerReject::Status(400) } else { HttpServerReject::Drop });
        }
        let (take, done) = match buf.iter().position(|&b| b == b'\n') {
            Some(i) => (i + 1, true),
            None => (buf.len(), false),
        };
        line.extend_from_slice(&buf[..take]);
        std::io::BufRead::consume(&mut reader.bytes, take);
        if line.len() > HTTP_SERVER_MAX_LINE {
            return Err(too_long);
        }
        if done {
            // RFC 9112 §2.2 (C-405): a line ends in CRLF, and a CR anywhere
            // else is refused — a bare LF or a bare CR is read differently by
            // a proxy that accepts it.
            if !line.ends_with(b"\r\n") {
                return Err(HttpServerReject::Status(400));
            }
            line.truncate(line.len() - 2);
            if line.contains(&b'\r') {
                return Err(HttpServerReject::Status(400));
            }
            return Ok(String::from_utf8_lossy(&line).into_owned());
        }
    }
}

/// The most of a body read at once.
const HTTP_SERVER_BODY_STEP: usize = 64 * 1024;

/// Some bytes of body from the socket itself, the reader's buffer being
/// empty; a peer that has gone is the cut-short body [`http_server_exact`]
/// refuses.
fn http_server_read_into(
    reader: &mut HttpServerReader<'_>,
    clock: HttpServerClock,
    out: &mut [u8],
) -> Result<usize, HttpServerReject> {
    let late = || HttpServerReject::Status(clock.late);
    loop {
        let left = http_server_timeout(clock.at).ok_or_else(late)?;
        reader.wait_at_most(left).map_err(|_| HttpServerReject::Drop)?;
        match std::io::Read::read(reader.bytes.get_mut(), out) {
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

/// Exactly `n` bytes of body (`n` is already within the limit).
fn http_server_exact(
    reader: &mut HttpServerReader<'_>,
    clock: HttpServerClock,
    n: usize,
    out: &mut std::vec::Vec<u8>,
) -> Result<(), HttpServerReject> {
    let mut left = n;
    while left > 0 {
        // A body larger than the buffer is read straight into its place, up
        // to `HTTP_SERVER_BODY_STEP` of it at a time: what is allocated is
        // what has arrived and one step more.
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
            // Fewer bytes than Content-Length, then EOF: the handler never
            // sees a zero-filled tail (#2823).
            return Err(HttpServerReject::Status(400));
        }
        let take = buf.len().min(left);
        out.extend_from_slice(&buf[..take]);
        std::io::BufRead::consume(&mut reader.bytes, take);
        left -= take;
    }
    Ok(())
}

/// A chunked request body (RFC 9112 §7.1), chunk extensions and trailers
/// skipped, bounded by `max_body` as it arrives.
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
    // Trailer fields up to the empty line; their count shares the header cap.
    for _ in 0..=HTTP_SERVER_MAX_HEADERS {
        if http_server_line(reader, clock, true, HttpServerReject::Status(431))?.is_empty() {
            return Ok(body);
        }
    }
    Err(HttpServerReject::Status(431))
}

/// The body framing a request head declares.
#[derive(Default)]
struct HttpServerFraming {
    content_length: Option<u64>,
    chunked: bool,
}

impl HttpServerFraming {
    /// Fold one header field into the framing: a garbled or conflicting
    /// length is 400, a coding other than `chunked` is 501.
    fn note(&mut self, key: &str, val: &str) -> Result<(), HttpServerReject> {
        if key.eq_ignore_ascii_case("content-length") {
            // Digits only; a length past u64 is too large, not garbage.
            if val.is_empty() || !val.bytes().all(|b| b.is_ascii_digit()) {
                return Err(HttpServerReject::Status(400));
            }
            let n = val.parse::<u64>().unwrap_or(u64::MAX);
            if self.content_length.is_some_and(|m| m != n) {
                return Err(HttpServerReject::Status(400));
            }
            self.content_length = Some(n);
        } else if key.eq_ignore_ascii_case("transfer-encoding") {
            // Only `chunked` is decoded; any other coding is 501.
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

/// The header fields up to the empty line, read by RFC 9112 (ALS-R5, C-405,
/// #4112): a line starting with space or tab (obs-fold, §5.2), a line without
/// a colon, and a field name that is not a token — whitespace before the
/// colon included (§5.1) — are each `400`. The core used to trim the name,
/// skip a colon-less line and read a folded line as a new field, so a proxy in
/// front and the program could disagree about what a request carried. The
/// value is trimmed of optional whitespace (SP / HTAB) on both sides.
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
        let key = name.to_string();
        let val = line[idx + 1..].trim_matches([' ', '\t']).to_string();
        framing.note(&key, &val)?;
        headers.push((key, val));
    }
}

/// What a declared body is given before its first byte: 64 KiB. The rest
/// grows with the bytes received, so a connection that declares the largest
/// body the limits admit and sends none of it holds no more than this.
const HTTP_SERVER_BODY_ROOM: usize = 64 * 1024;

/// The body the framing declares, bounded by `max_body`.
fn http_server_read_body(
    reader: &mut HttpServerReader<'_>,
    clock: HttpServerClock,
    max_body: usize,
    framing: &HttpServerFraming,
) -> Result<std::vec::Vec<u8>, HttpServerReject> {
    if framing.chunked {
        // Both framings at once is a smuggling shape (RFC 9112 §6.3): refused.
        if framing.content_length.is_some() {
            return Err(HttpServerReject::Status(400));
        }
        return http_server_chunked(reader, clock, max_body);
    }
    let n = framing.content_length.unwrap_or(0);
    if n > max_body as u64 {
        return Err(HttpServerReject::Status(413));
    }
    // Room for what the client sent, not for what it declared: `max_body` is
    // whatever a program wrote in `ServeLimits.max_body_bytes`, and a length
    // is only the client's word until its bytes arrive.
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

/// The next request of `reader`, its clocks counted from `from`: its head under
/// the header deadline, its body under the request timeout. Answers the
/// request, the instant its response is due by, and whether it is HTTP/1.1.
fn http_server_read_request(
    reader: &mut HttpServerReader<'_>,
    from: std::time::Instant,
    limits: &HttpServerLimits,
) -> Result<(HttpServerRequest, std::time::Instant, bool), HttpServerReject> {
    let (head, body_clock) = HttpServerClock::for_request(from, limits);
    let first_line = http_server_line(reader, head, false, HttpServerReject::Status(414))?;
    if first_line.is_empty() {
        return Err(HttpServerReject::Drop);
    }
    let (method, path, http11) = http_server_request_line(&first_line).ok_or(HttpServerReject::Status(400))?;
    let (headers, framing) = http_server_read_headers(reader, head)?;
    // RFC 9112 §3.2: an HTTP/1.1 request carries exactly one Host field, and
    // no request carries two.
    let hosts = headers.iter().filter(|(k, _)| k.eq_ignore_ascii_case("host")).count();
    if hosts > 1 || (http11 && hosts == 0) {
        return Err(HttpServerReject::Status(400));
    }
    let body = http_server_read_body(reader, body_clock, limits.max_body_bytes, &framing)?;
    Ok(((method, path, body, headers), body_clock.at, http11))
}

// ── Writing a response ──

/// The reason phrase: the IANA HTTP Status Code Registry (RFC 9110 §15 and
/// the codes registered since); a code outside it gets an empty reason, which
/// the status line allows (RFC 9112 §4). C-367 does not compare it.
pub fn http_server_reason(status: i64) -> &'static str {
    match HTTP_SERVER_REASONS.binary_search_by_key(&status, |&(code, _)| code) {
        Ok(i) => HTTP_SERVER_REASONS[i].1,
        Err(_) => "",
    }
}

/// Sorted by code: `http_server_reason` binary-searches it.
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
// A handler's err never reaches the client (C-409, #4150, CWE-209): it can
// carry paths, operands, errno text and whatever the program interpolated.
// The client gets a fixed body naming the request's id; the full error goes
// to stderr under the same id, quoted by `http_server_quote` so input in it
// cannot forge a log line or emit a terminal escape. TODO(#4126): share that
// issue's escaping function once it lands. The id is computed from the request
// itself — 8 lowercase hex digits of the 32-bit FNV-1a of `method SP target LF
// body`, `hash.fnv1a32`'s function — so every lane names the same request the
// same way (a per-loop counter cannot: a stock `wasmtime serve` instance sees
// one request). stdlib/http_serve.almd writes the same texts on the wasm legs.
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
            // C-418's set (#4126): the C0 and C1 controls, DEL and the bidi
            // controls, every one as `\u{hex}` — a bidi control in a handler's
            // err no longer reorders the stderr line.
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

/// [`http_server_response_bytes_for`] on a connection that is kept or closed:
/// a kept one's response is the same without its `Connection` line.
fn http_server_response_bytes_on(keep: bool, head: bool, status: i64, headers: &[(String, String)], body: impl AsRef<[u8]>) -> std::vec::Vec<u8> {
    let body = body.as_ref();
    let mut out = format!("HTTP/1.1 {} {}\r\n", status, http_server_reason(status));
    for (k, v) in headers {
        if HTTP_SERVER_OWNED_FIELDS.iter().any(|f| k.eq_ignore_ascii_case(f)) {
            continue;
        }
        out.push_str(&format!("{}: {}\r\n", k, v));
    }
    // A secure field (C-407, #4134, owner ruling 2026-11-25): every response
    // says `X-Content-Type-Options: nosniff`; a handler's own is dropped above,
    // so a script-capable body the application granted itself is never sniffed.
    out.push_str("X-Content-Type-Options: nosniff\r\n");
    if !keep {
        out.push_str("Connection: close\r\n");
    }
    let informational = (100..200).contains(&status);
    if !(informational || status == 204) {
        out.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    out.push_str("\r\n");
    let mut out = out.into_bytes();
    if !(head || informational || status == 204 || status == 304) {
        out.extend_from_slice(body);
    }
    out
}

/// Write the handler's response and close the connection. Two answers
/// replace it: a header that would split the response (#2822) is a `500`
/// plus one stderr line, and a response that arrives after the request
/// timeout (ADR-0020 §5.7) is a `503`.
pub fn http_server_write(mut conn: HttpServerConn, status: i64, headers: &[(String, String)], body: impl AsRef<[u8]>) -> Result<(), String> {
    let plain = [("Content-Type".to_string(), "text/plain".to_string())];
    if let Some(why) = headers.iter().find_map(|(k, v)| http_server_bad_header(k, v)).or_else(|| http_server_bad_status(status)) {
        eprintln!("http.serve: refused the response: {why}");
        return http_server_send(conn, 500, &plain, "Internal Server Error");
    }
    if std::time::Instant::now() >= conn.deadline {
        conn.keep = None;
        return http_server_send(conn, 503, &plain, http_server_reason(503));
    }
    http_server_send(conn, status, headers, body)
}

/// Send the response: on the socket directly, or through the pool worker
/// that holds the connection (it writes while the serving thread goes on).
fn http_server_send(conn: HttpServerConn, status: i64, headers: &[(String, String)], body: impl AsRef<[u8]>) -> Result<(), String> {
    let keep = conn.keep.is_some_and(|rest| rest.room());
    let bytes = http_server_response_bytes_on(keep, conn.head, status, headers, body);
    match conn.out {
        HttpServerOut::Stream(stream) => http_server_put(stream, &bytes),
        HttpServerOut::Owed(owed) => owed.pay((bytes, keep)),
        HttpServerOut::Worker(reply, gate) => {
            // Counted before it is handed over, so a pool dropped right after
            // still waits for this write.
            gate.update(|c| c.1 += 1);
            reply.send((bytes, keep)).map_err(|_| {
                gate.update(|c| c.1 -= 1);
                "the connection's worker is gone".to_string()
            })
        }
    }
}

/// Write `bytes`, then close without resetting: the write side is shut first
/// and whatever the client still sends (a body the core refused, a pipelined
/// request) is read and dropped for a moment, so the close does not turn
/// into a TCP reset that could discard the response before the client read
/// it.
fn http_server_put(mut stream: std::net::TcpStream, bytes: &[u8]) -> Result<(), String> {
    let _ = stream.set_write_timeout(Some(std::time::Duration::from_millis(HTTP_SERVER_DRAIN_MS)));
    let sent = std::io::Write::write_all(&mut stream, bytes).map_err(|e| e.to_string());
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
