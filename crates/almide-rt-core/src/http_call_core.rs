/// The length of an incomplete UTF-8 sequence at the END of `b` (0..=3):
/// the bytes from the last lead byte on, when that lead byte announces more
/// bytes than follow it. Splitting just before a lead byte never changes
/// what `from_utf8_lossy` produces, so holding these back and decoding them
/// with the next read gives the same text as decoding the whole body.
pub fn http_stream_incomplete_utf8_tail(b: &[u8]) -> usize {
    for back in 1..=b.len().min(4) {
        let byte = b[b.len() - back];
        if byte & 0xC0 == 0x80 {
            continue;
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
    line: std::sync::Arc<HttpLine>,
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
        self.line.close();
        self.cv.notify_all();
    }

    fn cancel_at(&self, until: std::time::Instant) {
        let mut st = self.lock();
        while st.outcome.is_none() {
            if almide_rt_wait_over() || self.past_deadline() {
                break;
            }
            let next = self.deadline.map_or(until, |d| d.min(until));
            let left = next.saturating_duration_since(std::time::Instant::now());
            let look = almide_rt_wait_left().map_or(left, |l| l.min(left));
            st = self.cv.wait_timeout(st, look).unwrap_or_else(|p| p.into_inner()).0;
        }
        let over = st.outcome.is_none() && !self.past_deadline();
        drop(st);
        if over {
            self.cancel();
        }
    }

    fn past_deadline(&self) -> bool {
        self.deadline.is_some_and(|d| std::time::Instant::now() >= d)
    }

    fn check_deadline(&self) {
        if self.past_deadline() {
            self.finish(Err(http_call_total_msg(self.total_ms)));
        }
    }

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
            let mut at = 0;
            let done = http_call_decode_chunks(remaining, awaiting_size, raw, &mut at, out);
            raw.drain(..at);
            done
        }
    }
}

fn http_call_decode_chunks(
    remaining: &mut usize,
    awaiting_size: &mut bool,
    raw: &[u8],
    at: &mut usize,
    out: &mut std::vec::Vec<u8>,
) -> Result<bool, String> {
    loop {
        if !*awaiting_size && *remaining == 0 {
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

fn http_call_parse_head(raw: &mut std::vec::Vec<u8>, head_request: bool) -> Result<Option<(AlmideHttpCallHead, HttpCallFraming)>, String> {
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
    let framing = match http_body_length(head_request, status, &headers)? {
        HttpBodyLength::Empty => HttpCallFraming::Length(0),
        HttpBodyLength::Length(n) => HttpCallFraming::Length(n),
        HttpBodyLength::Chunked => HttpCallFraming::Chunked { remaining: 0, awaiting_size: true },
        HttpBodyLength::UntilClose => HttpCallFraming::UntilClose,
    };
    Ok(Some((AlmideHttpCallHead { status, headers }, framing)))
}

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
) -> Result<(), String> {
    let u = http_prepare(method, url, headers)?;
    let (stream, route) = http_open_route(&u, &mut |host, port| {
        let left = || http_call_step_timeout(sh, false).unwrap_or(Some(std::time::Duration::from_millis(1)));
        let s = http_dial(host, port, &u.except, &left).map_err(|e| {
            if sh.past_deadline() { http_call_total_msg(sh.total_ms) } else { http_dial_error_text(&u.url, &e) }
        })?;
        let t = http_call_step_timeout(sh, false)?;
        s.set_read_timeout(t).ok();
        s.set_write_timeout(t).ok();
        Ok(s)
    })
    .map_err(|e| if sh.past_deadline() { http_call_total_msg(sh.total_ms) } else { e })?;
    let request = http_request_bytes(method, &u, &route, body, headers);
    let head_request = method.eq_ignore_ascii_case("HEAD");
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
            stream.set_read_timeout(http_call_step_timeout(sh, true)?).ok();
            let mut tls = make_tls_stream(&u.host, url, stream)
                .map_err(|e| if sh.past_deadline() { http_call_total_msg(sh.total_ms) } else { e })?;
            http_call_pump(sh, url, &mut tls, &request, head_request)
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = (stream, request);
            Err("HTTPS is not supported on WASM target".to_string())
        }
    } else {
        let mut s = stream;
        http_call_pump(sh, url, &mut s, &request, head_request)
    }
}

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
    head_request: bool,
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
                if e.kind() == std::io::ErrorKind::UnexpectedEof && matches!(framing, Some(HttpCallFraming::UntilClose)) {
                    return Ok(());
                }
                return Err(http_call_io_error(sh, url, &e));
            }
        };
        if n == 0 {
            return match framing {
                Some(HttpCallFraming::UntilClose) => Ok(()),
                _ => Err(http_error_text(HttpErrorClass::Protocol, url)),
            };
        }
        raw.extend_from_slice(&buf[..n]);
        if framing.is_none() {
            let Some((head, f)) = http_call_parse_head(&mut raw, head_request).map_err(malformed)? else {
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
    http_call_spawn_with(method, url, body.as_ref(), headers, (total_ms, idle_ms), false)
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
    http_call_spawn_with(method, url, body.as_ref(), headers, (0, idle_ms), true)
}

pub fn http_call_spawn_plain(
    method: &str,
    url: &str,
    body: &str,
    headers: std::vec::Vec<(String, String)>,
) -> std::sync::Arc<AlmideHttpCallShared> {
    let shared = std::sync::Arc::new(AlmideHttpCallShared {
        state: std::sync::Mutex::new(AlmideHttpCallState {
            head: None,
            body: std::vec::Vec::new(),
            delivered: 0,
            outcome: None,
            socket: None,
        }),
        cv: std::sync::Condvar::new(),
        deadline: None,
        total_ms: 0,
        idle_ms: 0,
        classic: true,
        line: std::sync::Arc::default(),
    });
    let worker = shared.clone();
    let (method, url, body) = (method.to_string(), url.to_string(), body.to_string());
    let ask = std::sync::Arc::new(move || {
        let outcome = request_response(&method, &url, &body, &headers).map(|(status, headers, text)| {
            let mut st = worker.lock();
            st.head = Some(AlmideHttpCallHead { status, headers });
            st.body = text.into_bytes();
        });
        worker.finish(outcome);
    });
    let (theirs, line) = (ask.clone(), shared.line.clone());
    if std::thread::Builder::new().name("almide-http-call".to_string()).spawn(move || {
        HTTP_LINE.with(|l| *l.borrow_mut() = Some(line));
        theirs()
    }).is_err() {
        ask();
    }
    shared
}

fn http_call_spawn_with(
    method: &str,
    url: &str,
    body: &[u8],
    headers: std::vec::Vec<(String, String)>,
    (total_ms, idle_ms): (i64, i64),
    classic: bool,
) -> Result<std::sync::Arc<AlmideHttpCallShared>, String> {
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
        line: std::sync::Arc::default(),
    });
    let worker = shared.clone();
    let (method, url, body) = (method.to_string(), url.to_string(), body.to_vec());
    std::thread::Builder::new()
        .name("almide-http-call".to_string())
        .spawn(move || {
            let outcome = http_call_run(&worker, &method, &url, &body, &headers);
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
    if let Some(until) = almide_rt_wait_until() {
        sh.cancel_at(until);
    }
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
