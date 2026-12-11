// The HTTP call-handle core (#2631 native, #2633 wasm) — ONE definition of
// the in-flight call (`http.start` / `poll` / `read_new` / `wait` / `cancel`
// and the `_with_limits` streaming step), shared the way the client core is:
// http_client_core.rs `include!`s this file, so the splice template inlines it
// into runtime/rs/src/http.rs's flat module and the embedded wasm host
// (almide-wasm-run) links the same text through the crate. The C-366
// observables — the limit and cancel error texts, the close-on-end, the
// UTF-8-safe `read_new` split — are equal on both lanes by shared code.
//
// Headers travel as `&[(String, String)]` and a finished response as
// `HttpCallResponse` (its body the exact bytes); the AlmideMap / AlmideHttpResponse
// wrappers stay in http.rs. No `use` lines: the includer's
// `std::io::{Read, Write}` and `std::net::TcpStream` are in scope.

/// The length of an incomplete UTF-8 sequence at the END of `b` (0..=3):
/// the bytes from the last lead byte on, when that lead byte announces more
/// bytes than follow it. Splitting just before a lead byte never changes
/// what `from_utf8_lossy` produces, so holding these back and decoding them
/// with the next read gives the same text as decoding the whole body.
pub fn http_stream_incomplete_utf8_tail(b: &[u8]) -> usize {
    for back in 1..=b.len().min(4) {
        let byte = b[b.len() - back];
        if byte & 0xC0 == 0x80 {
            continue; // continuation byte — keep looking for its lead
        }
        let want = match byte {
            0xC0..=0xDF => 2,
            0xE0..=0xEF => 3,
            0xF0..=0xF7 => 4,
            _ => 1,
        };
        return if want > back { back } else { 0 };
    }
    0
}

// ── Call handle (#2631) ──
//
// `http.start` returns at once with an `HttpCall`: a worker thread dials,
// writes the request and reads the response into the shared state below, and
// the caller looks at it without blocking (`poll`, `read_new`), blocks for the
// end (`wait`), or closes the connection (`cancel`). Two limits ride along,
// both in milliseconds and both 0 = no limit:
//   total_ms  a WALL CLOCK from `start`: dial, write, first byte and body all
//             count. The worker's socket timeouts are clipped to it, and every
//             `poll` / `read_new` / `wait` checks it too, so it fires even while
//             the worker is stuck in a name lookup.
//   idle_ms   the longest gap between two reads that bring bytes (the wait for
//             the first byte counts) — the socket read timeout.
// ALMIDE_HTTP_TIMEOUT_SECS is NOT read by a call that has limits: it is the
// default of the calls that take none. Plain `request_stream` is such a call,
// and it runs here too, as a CLASSIC call (`http_call_spawn_classic`): its
// one bound is the client read timeout (ALMIDE_HTTP_TIMEOUT_SECS, 120 s by
// default) between arrivals, which fires as C-328's timeout class.
//
// A body is complete only by its own framing: the Content-Length reached, the
// terminal `0` chunk read, or — for a body framed by the close — the close.
// A read that fails, or a close that comes, before that is C-328's protocol
// class (`malformed or incomplete response from "<url>"`), the text the
// buffered client gives a truncated response, never a silent `ok` with part of
// the body (owner decision 2026-10-17: Go, Python requests, curl, reqwest and
// fetch all report it). What arrived before the cut has been delivered. A finished call (answered, failed, timed out or
// cancelled) has its socket shut down, so the server sees the close at once.
// Dropping the last copy of the handle cancels it.

pub struct AlmideHttpCallHead {
    status: i64,
    headers: std::vec::Vec<(String, String)>,
}

pub struct AlmideHttpCallState {
    head: Option<AlmideHttpCallHead>,
    /// The transfer-decoded body received so far.
    body: std::vec::Vec<u8>,
    /// How much of `body` `read_new` has handed out.
    delivered: usize,
    /// `Some` once the call is over: `Ok` = a complete response.
    outcome: Option<Result<(), String>>,
    /// A duplicate of the connection, kept only to shut it down.
    socket: Option<std::net::TcpStream>,
}

pub struct AlmideHttpCallShared {
    state: std::sync::Mutex<AlmideHttpCallState>,
    cv: std::sync::Condvar,
    deadline: Option<std::time::Instant>,
    total_ms: i64,
    idle_ms: i64,
    /// A plain `request_stream` call (see the header): `idle_ms` is the
    /// client read timeout, not a limit the program named.
    classic: bool,
}

fn http_call_total_msg(total_ms: i64) -> String {
    format!("request timeout: total_ms {} exceeded", total_ms)
}

fn http_call_idle_msg(idle_ms: i64) -> String {
    format!("request timeout: idle_ms {} exceeded", idle_ms)
}

const HTTP_CALL_CANCELLED: &str = "request cancelled";

impl AlmideHttpCallShared {
    fn lock(&self) -> std::sync::MutexGuard<'_, AlmideHttpCallState> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// End the call with `outcome` unless it already ended, and close the
    /// connection either way.
    fn finish(&self, outcome: Result<(), String>) {
        let mut st = self.lock();
        if st.outcome.is_none() {
            st.outcome = Some(outcome);
        }
        if let Some(s) = st.socket.take() {
            let _ = s.shutdown(std::net::Shutdown::Both);
        }
        drop(st);
        self.cv.notify_all();
    }

    /// `cancel`: a running call ends as `err("request cancelled")` and the
    /// body bytes nobody has read yet are dropped, so nothing more arrives. A
    /// call that already ended is left as it is.
    pub fn cancel(&self) {
        let mut st = self.lock();
        if st.outcome.is_some() {
            return;
        }
        st.outcome = Some(Err(HTTP_CALL_CANCELLED.to_string()));
        st.delivered = st.body.len();
        if let Some(s) = st.socket.take() {
            let _ = s.shutdown(std::net::Shutdown::Both);
        }
        drop(st);
        self.cv.notify_all();
    }

    fn past_deadline(&self) -> bool {
        self.deadline.is_some_and(|d| std::time::Instant::now() >= d)
    }

    /// The wall clock, checked from the caller's side.
    fn check_deadline(&self) {
        if self.past_deadline() {
            self.finish(Err(http_call_total_msg(self.total_ms)));
        }
    }

    /// Block until `ready` holds or the call ends, never past the deadline.
    fn wait_until(&self, ready: impl Fn(&AlmideHttpCallState) -> bool) -> std::sync::MutexGuard<'_, AlmideHttpCallState> {
        let mut st = self.lock();
        loop {
            if st.outcome.is_some() || ready(&st) {
                return st;
            }
            match self.deadline {
                Some(d) => {
                    let now = std::time::Instant::now();
                    if now >= d {
                        drop(st);
                        self.finish(Err(http_call_total_msg(self.total_ms)));
                        st = self.lock();
                        continue;
                    }
                    st = self.cv.wait_timeout(st, d - now).unwrap_or_else(|p| p.into_inner()).0;
                }
                None => {
                    st = self.cv.wait(st).unwrap_or_else(|p| p.into_inner());
                }
            }
        }
    }
}

pub fn http_call_take_new(st: &mut AlmideHttpCallState) -> String {
    let fresh = &st.body[st.delivered..];
    let keep = if st.outcome.is_some() { 0 } else { http_stream_incomplete_utf8_tail(fresh) };
    let ready = fresh.len() - keep;
    let text = String::from_utf8_lossy(&fresh[..ready]).into_owned();
    st.delivered += ready;
    text
}

/// A finished call: status, header fields and the body EXACTLY as the server
/// sent it (#4746) — `http.body_bytes` of the waited response answers these
/// bytes on every lane, as it does for `http.send`; `http.body` decodes them.
pub type HttpCallResponse = (i64, std::vec::Vec<(String, String)>, std::vec::Vec<u8>);

fn http_call_result(st: &AlmideHttpCallState, outcome: &Result<(), String>) -> Result<HttpCallResponse, String> {
    match (outcome, &st.head) {
        (Err(e), _) => Err(e.clone()),
        (Ok(()), Some(h)) => Ok((h.status, http_response_fields(h.headers.clone()), st.body.clone())),
        (Ok(()), None) => Err("connection closed before headers received".to_string()),
    }
}

/// How the body is framed on the wire.
pub enum HttpCallFraming {
    Chunked { remaining: usize, awaiting_size: bool },
    Length(usize),
    UntilClose,
}

/// Move the decoded body bytes out of `raw` into `out`; `Ok(true)` once the
/// body is complete by its own framing, `Err` on a malformed chunk size.
pub fn http_call_decode(f: &mut HttpCallFraming, raw: &mut std::vec::Vec<u8>, out: &mut std::vec::Vec<u8>) -> Result<bool, String> {
    match f {
        HttpCallFraming::Length(left) => {
            let take = (*left).min(raw.len());
            out.extend(raw.drain(..take));
            *left -= take;
            Ok(*left == 0)
        }
        HttpCallFraming::UntilClose => {
            out.append(raw);
            Ok(false)
        }
        HttpCallFraming::Chunked { remaining, awaiting_size } => {
            // Walk the buffer with a cursor and drop what was consumed ONCE:
            // draining each size line, data run and CRLF off the front moved
            // the rest of the buffer per chunk — bytes × chunks (the
            // http.request_stream inspection, 2026-10-17).
            let mut at = 0;
            let done = http_call_decode_chunks(remaining, awaiting_size, raw, &mut at, out);
            raw.drain(..at);
            done
        }
    }
}

/// The chunked framing from `raw[*at..]` on: decoded data appended to `out`,
/// `*at` advanced past everything consumed; `Ok(true)` at the terminal chunk.
fn http_call_decode_chunks(
    remaining: &mut usize,
    awaiting_size: &mut bool,
    raw: &[u8],
    at: &mut usize,
    out: &mut std::vec::Vec<u8>,
) -> Result<bool, String> {
    loop {
        if !*awaiting_size && *remaining == 0 {
            // The CRLF that closes a chunk's data.
            if raw.len() - *at < 2 {
                return Ok(false);
            }
            if raw[*at..].starts_with(b"\r\n") {
                *at += 2;
            }
            *awaiting_size = true;
        }
        if *awaiting_size {
            let Some(nl) = raw[*at..].windows(2).position(|w| w == b"\r\n") else {
                return Ok(false);
            };
            let size = http_chunk_size(&raw[*at..*at + nl])?;
            *at += nl + 2;
            if size == 0 {
                return Ok(true);
            }
            *remaining = size;
            *awaiting_size = false;
        }
        let take = (*remaining).min(raw.len() - *at);
        out.extend_from_slice(&raw[*at..*at + take]);
        *at += take;
        *remaining -= take;
        if *remaining > 0 {
            return Ok(false);
        }
    }
}

/// Split the head off `raw` once it is whole: status, header lines
/// (wire order, repeats kept — the `request_response` rule) and framing. A
/// 1xx interim head (`100 Continue`) is dropped and the next one awaited
/// (#2824); a head past `HTTP_MAX_HEAD_BYTES` is an error.
fn http_call_parse_head(raw: &mut std::vec::Vec<u8>) -> Result<Option<(AlmideHttpCallHead, HttpCallFraming)>, String> {
    let (section, status) = loop {
        let Some(idx) = raw.windows(4).position(|w| w == b"\r\n\r\n") else {
            return if raw.len() > HTTP_MAX_HEAD_BYTES { Err("head too large".to_string()) } else { Ok(None) };
        };
        let status = http_status_of(&raw[..idx]);
        let section = String::from_utf8_lossy(&raw[..idx]).into_owned();
        raw.drain(..idx + 4);
        if !http_is_interim(status) {
            break (section, status);
        }
    };
    let headers = http_head_fields(&section);
    let chunked = http_fields_chunked(&headers);
    let length = headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("content-length"))
        .and_then(|(_, v)| v.trim().parse::<usize>().ok());
    let framing = match (chunked, length) {
        (true, _) => HttpCallFraming::Chunked { remaining: 0, awaiting_size: true },
        (false, Some(n)) => HttpCallFraming::Length(n),
        (false, None) => HttpCallFraming::UntilClose,
    };
    Ok(Some((AlmideHttpCallHead { status, headers }, framing)))
}

/// The socket timeout for the next blocking step: the idle limit (reads
/// only) clipped to what is left of the wall clock. `Err` once the wall clock
/// ran out.
fn http_call_step_timeout(sh: &AlmideHttpCallShared, idle: bool) -> Result<Option<std::time::Duration>, String> {
    let left = match sh.deadline {
        Some(d) => {
            let now = std::time::Instant::now();
            if now >= d {
                return Err(http_call_total_msg(sh.total_ms));
            }
            Some(d - now)
        }
        None => None,
    };
    let idle = (idle && sh.idle_ms > 0).then(|| std::time::Duration::from_millis(sh.idle_ms as u64));
    let t = match (left, idle) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    };
    Ok(t.map(|d| d.max(std::time::Duration::from_millis(1))))
}

/// Name the limit a read error ran into; any other error is `url`'s
/// classified text.
fn http_call_io_error(sh: &AlmideHttpCallShared, url: &str, e: &std::io::Error) -> String {
    if sh.past_deadline() {
        return http_call_total_msg(sh.total_ms);
    }
    if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) && sh.idle_ms > 0 && !sh.classic {
        return http_call_idle_msg(sh.idle_ms);
    }
    http_io_error_text(url, e)
}

fn http_call_run(
    sh: &AlmideHttpCallShared,
    method: &str,
    url: &str,
    body: &[u8],
    headers: &[(String, String)],
    to: Option<&[std::net::IpAddr]>,
) -> Result<(), String> {
    let u = http_prepare(method, url, headers)?;
    // The dial (origin or proxy, #2819) is bounded by the wall clock: each
    // address gets what is left of it, and the proxy handshakes read under
    // the same clipped timeout.
    let mut dial = |host: &str, port: u16| {
        let left = || http_call_step_timeout(sh, false).unwrap_or(Some(std::time::Duration::from_millis(1)));
        // #5134: given addresses replace the lookup (and the proxy below).
        let dialed = match to {
            Some(addresses) => http_dial_to(addresses, port, &u.except, &left),
            None => http_dial(host, port, &u.except, &left),
        };
        let s = dialed.map_err(|e| {
            if sh.past_deadline() { http_call_total_msg(sh.total_ms) } else { http_dial_error_text(&u.url, &e) }
        })?;
        let t = http_call_step_timeout(sh, false)?;
        s.set_read_timeout(t).ok();
        s.set_write_timeout(t).ok();
        Ok(s)
    };
    let opened = match to {
        // No proxy: the connection goes only to an address the caller gave.
        Some(_) => dial(&u.host, u.port).map(|s| (s, AlmideHttpRoute { target: u.target.clone(), proxy_auth: None })),
        None => http_open_route(&u, &mut dial),
    };
    let (stream, route) = opened.map_err(|e| if sh.past_deadline() { http_call_total_msg(sh.total_ms) } else { e })?;
    let request = http_request_bytes(method, &u, &route, body, headers);
    // The control copy is what `cancel` shuts down. The timeouts go on the
    // socket that is READ (`AlmideHttpCallSock::tcp`), never on this copy: on
    // Windows `try_clone` is WSADuplicateSocket, and SO_RCVTIMEO set through
    // the duplicate does not govern reads on the original handle, so an idle
    // server outlived `idle_ms` there.
    let ctl = stream.try_clone().map_err(|e| format!("connection failed: {}", e))?;
    {
        let mut st = sh.lock();
        if st.outcome.is_some() {
            let _ = ctl.shutdown(std::net::Shutdown::Both);
            return Err(HTTP_CALL_CANCELLED.to_string());
        }
        st.socket = Some(ctl.try_clone().map_err(|e| format!("connection failed: {}", e))?);
    }
    if u.https {
        #[cfg(not(target_arch = "wasm32"))]
        {
            // The handshake reads under the idle limit, clipped to the clock.
            stream.set_read_timeout(http_call_step_timeout(sh, true)?).ok();
            let mut tls = make_tls_stream(&u.host, url, stream)
                .map_err(|e| if sh.past_deadline() { http_call_total_msg(sh.total_ms) } else { e })?;
            http_call_pump(sh, url, &mut tls, &request)
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = (stream, request);
            Err("HTTPS is not supported on WASM target".to_string())
        }
    } else {
        let mut s = stream;
        http_call_pump(sh, url, &mut s, &request)
    }
}

/// The stream a call reads and writes, and the TCP socket under it — the one
/// the per-step timeouts must be set on (see `http_call_run`).
trait AlmideHttpCallSock: std::io::Read + std::io::Write {
    fn tcp(&self) -> &std::net::TcpStream;
}

impl AlmideHttpCallSock for std::net::TcpStream {
    fn tcp(&self) -> &std::net::TcpStream {
        self
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl AlmideHttpCallSock for rustls::StreamOwned<rustls::ClientConnection, std::net::TcpStream> {
    fn tcp(&self) -> &std::net::TcpStream {
        &self.sock
    }
}

fn http_call_pump<S: AlmideHttpCallSock>(
    sh: &AlmideHttpCallShared,
    url: &str,
    s: &mut S,
    request: &[u8],
) -> Result<(), String> {
    let malformed = |_: String| http_error_text(HttpErrorClass::Protocol, url);
    s.tcp().set_write_timeout(http_call_step_timeout(sh, false)?).ok();
    if let Err(e) = s.write_all(request) {
        return Err(if sh.past_deadline() { http_call_total_msg(sh.total_ms) } else { http_io_error_text(url, &e) });
    }
    let mut raw: std::vec::Vec<u8> = std::vec::Vec::new();
    let mut framing: Option<HttpCallFraming> = None;
    let mut buf = ::std::vec![0u8; 8192];
    loop {
        s.tcp().set_read_timeout(http_call_step_timeout(sh, true)?).ok();
        let n = match http_read_retrying(s, &mut buf) {
            Ok(n) => n,
            Err(e) => {
                if sh.lock().outcome.is_some() {
                    return Err(HTTP_CALL_CANCELLED.to_string());
                }
                // A peer that closes without TLS close_notify after a body
                // framed by the close itself has answered completely (#1592).
                if e.kind() == std::io::ErrorKind::UnexpectedEof && matches!(framing, Some(HttpCallFraming::UntilClose)) {
                    return Ok(());
                }
                return Err(http_call_io_error(sh, url, &e));
            }
        };
        if n == 0 {
            // A close before the framing is complete is a truncated body (see
            // the header); only a body framed by the close ends here whole.
            return match framing {
                Some(HttpCallFraming::UntilClose) => Ok(()),
                _ => Err(http_error_text(HttpErrorClass::Protocol, url)),
            };
        }
        raw.extend_from_slice(&buf[..n]);
        if framing.is_none() {
            let Some((head, f)) = http_call_parse_head(&mut raw).map_err(malformed)? else {
                continue;
            };
            let mut st = sh.lock();
            if st.outcome.is_some() {
                return Err(HTTP_CALL_CANCELLED.to_string());
            }
            st.head = Some(head);
            framing = Some(f);
        }
        let mut decoded = std::vec::Vec::new();
        let complete = http_call_decode(framing.as_mut().expect("framing is set"), &mut raw, &mut decoded).map_err(malformed)?;
        {
            let mut st = sh.lock();
            if st.outcome.is_some() {
                return Err(HTTP_CALL_CANCELLED.to_string());
            }
            st.body.extend_from_slice(&decoded);
        }
        sh.cv.notify_all();
        if complete {
            return Ok(());
        }
    }
}


/// Validate the limits and the url, then start the worker: the shared state
/// the handle wraps. `start`'s whole synchronous half — both lanes answer the
/// same `invalid limits: ...` / url error before any thread exists.
pub fn http_call_spawn(
    method: &str,
    url: &str,
    body: impl AsRef<[u8]>,
    headers: std::vec::Vec<(String, String)>,
    total_ms: i64,
    idle_ms: i64,
) -> Result<std::sync::Arc<AlmideHttpCallShared>, String> {
    if total_ms < 0 || idle_ms < 0 {
        return Err(format!(
            "invalid limits: total_ms and idle_ms must be >= 0 (0 = no limit), got total_ms {} idle_ms {}",
            total_ms, idle_ms
        ));
    }
    http_call_spawn_with(method, url, body.as_ref(), headers, (total_ms, idle_ms), HttpCallRoute { classic: false, to: None })
}

/// Start a call that connects to `addresses` in order (#5134, `http.start_to`):
/// IP literals the caller already checked, never a name lookup and never a
/// proxy, while the URL's host stays the TLS server name and `Host`. An
/// empty list, or an entry that is not an IP address, is refused before
/// anything is sent.
pub fn http_call_spawn_to(
    method: &str,
    url: &str,
    body: impl AsRef<[u8]>,
    headers: std::vec::Vec<(String, String)>,
    (total_ms, idle_ms): (i64, i64),
    addresses: &[impl AsRef<str>],
) -> Result<std::sync::Arc<AlmideHttpCallShared>, String> {
    if total_ms < 0 || idle_ms < 0 {
        return Err(format!(
            "invalid limits: total_ms and idle_ms must be >= 0 (0 = no limit), got total_ms {} idle_ms {}",
            total_ms, idle_ms
        ));
    }
    if addresses.is_empty() {
        return Err("http.start_to: no address to connect to".to_string());
    }
    let to = addresses
        .iter()
        .map(|a| {
            let a = a.as_ref();
            a.parse::<std::net::IpAddr>()
                .map_err(|_| format!("http.start_to: {} is not an IP address", almide_rt_errtext_quote(a)))
        })
        .collect::<Result<std::vec::Vec<_>, _>>()?;
    http_call_spawn_with(method, url, body.as_ref(), headers, (total_ms, idle_ms), HttpCallRoute { classic: false, to: Some(to) })
}

/// Start a CLASSIC call — plain `request_stream` on every leg: no wall
/// clock, the client read timeout between arrivals.
pub fn http_call_spawn_classic(
    method: &str,
    url: &str,
    body: impl AsRef<[u8]>,
    headers: std::vec::Vec<(String, String)>,
) -> Result<std::sync::Arc<AlmideHttpCallShared>, String> {
    let idle_ms = client_read_timeout(120).map_or(0, |d| d.as_millis() as i64);
    http_call_spawn_with(method, url, body.as_ref(), headers, (0, idle_ms), HttpCallRoute { classic: true, to: None })
}

/// How a call is made: CLASSIC or not, and the addresses it connects to
/// (`None`: the URL's host, through any proxy).
struct HttpCallRoute {
    classic: bool,
    to: Option<std::vec::Vec<std::net::IpAddr>>,
}

// The request body is bytes and is sent exactly as given (#4744).
fn http_call_spawn_with(
    method: &str,
    url: &str,
    body: &[u8],
    headers: std::vec::Vec<(String, String)>,
    (total_ms, idle_ms): (i64, i64),
    route: HttpCallRoute,
) -> Result<std::sync::Arc<AlmideHttpCallShared>, String> {
    let HttpCallRoute { classic, to } = route;
    http_prepare(method, url, &headers)?;
    let shared = std::sync::Arc::new(AlmideHttpCallShared {
        state: std::sync::Mutex::new(AlmideHttpCallState {
            head: None,
            body: std::vec::Vec::new(),
            delivered: 0,
            outcome: None,
            socket: None,
        }),
        cv: std::sync::Condvar::new(),
        deadline: (total_ms > 0)
            .then(|| std::time::Instant::now() + std::time::Duration::from_millis(total_ms as u64)),
        total_ms,
        idle_ms,
        classic,
    });
    let worker = shared.clone();
    let (method, url, body) = (method.to_string(), url.to_string(), body.to_vec());
    std::thread::Builder::new()
        .name("almide-http-call".to_string())
        .spawn(move || {
            let outcome = http_call_run(&worker, &method, &url, &body, &headers, to.as_deref());
            worker.finish(outcome);
        })
        .map_err(|e| format!("could not start the request: {}", e))?;
    Ok(shared)
}

/// `poll`: never blocks — `None` while the call runs, the result once it ended.
pub fn http_call_poll(sh: &AlmideHttpCallShared) -> Option<Result<HttpCallResponse, String>> {
    sh.check_deadline();
    let st = sh.lock();
    st.outcome.as_ref().map(|o| http_call_result(&st, o))
}

/// `wait`: block until the call ends (bounded by its limits) and answer it —
/// ANY complete response is `Ok`, as with `request_response`.
pub fn http_call_wait(sh: &AlmideHttpCallShared) -> Result<HttpCallResponse, String> {
    let st = sh.wait_until(|_| false);
    let o = st.outcome.as_ref().expect("wait_until returns an ended call");
    http_call_result(&st, o)
}

/// `read_new`: the body text since the previous read; never blocks.
pub fn http_call_read_new(sh: &AlmideHttpCallShared) -> String {
    sh.check_deadline();
    let mut st = sh.lock();
    http_call_take_new(&mut st)
}

/// One turn of the streaming client on the handle (`request_stream_with_limits`
/// and the SSE twins): block until bytes arrive or the call ends, then answer
/// the text to deliver and — once the call is over — how it ended. A non-2xx
/// status is refused the way `request_stream` refuses it (after the whole
/// body, `http_status_refusal` and its first 500 chars), with nothing delivered.
pub fn http_call_stream_step(sh: &AlmideHttpCallShared) -> (String, Option<Result<(), String>>) {
    let mut st = sh.wait_until(|st| st.head.is_some() && st.body.len() > st.delivered);
    let refused = st
        .head
        .as_ref()
        .filter(|h| !(200..300).contains(&h.status))
        .map(|h| http_status_refusal(h.status));
    if let Some(prefix) = refused {
        drop(st);
        let st = sh.wait_until(|_| false);
        let text = String::from_utf8_lossy(&st.body).into_owned();
        return (String::new(), Some(Err(format!("{}: {}", prefix, text.chars().take(500).collect::<String>()))));
    }
    let piece = http_call_take_new(&mut st);
    (piece, st.outcome.clone())
}
