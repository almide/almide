// The HTTP client core (#1715) — ONE definition of the String, status and
// bytes clients, shared verbatim between the splice template
// (runtime/rs/src/http.rs `include!`s this file; the embed resolver inlines
// it) and the embedded host (almide-wasm-run links it). Headers travel as
// `&[(String, String)]` — the AlmideMap-facing wrappers in http.rs convert.
//
// EVERY error text here is a cross-lane observable (C-328): the timeout
// wording names ALMIDE_HTTP_TIMEOUT_SECS (#1561), the tolerant read keeps a
// syntactically complete response on close-without-close_notify (#1592),
// and chunked completeness is judged by the same size-walk the decoder
// performs. Change a string here and every lane changes together — that is
// the point.

// Splice discipline: this text is hoisted into ONE flat module next to
// http.rs's remainder, and the assembler dedups only EXACT `use` lines —
// so the TLS types are written fully qualified (no rustls/Arc imports to
// collide or strand a cfg attribute), and the io/net imports here are the
// COMPLEMENT of http.rs's (which keeps BufRead/BufReader/TcpListener).
use std::io::Read as _;
use std::io::Write as _;

// URL, request head, proxies, dial limits and TLS trust: one include, so
// this file stays under the 1000-line limit.
include!("http_route_core.rs");

// The error classes and their one renderer (ADR-0023 §4.2).
include!("http_error_core.rs");

// What a TLS handshake offers, and the hybrid key exchange group that leads
// the offer (replaceable-cryptography row 6).
include!("http_kx_core.rs");

/// The client read timeout: `default_secs` unless `ALMIDE_HTTP_TIMEOUT_SECS`
/// overrides it; `0` means NO timeout (block until the server answers). A
/// local-LLM endpoint routinely needs 30-120 s before the first byte (#1561).
pub fn client_read_timeout(default_secs: u64) -> Option<std::time::Duration> {
    match std::env::var("ALMIDE_HTTP_TIMEOUT_SECS").ok().and_then(|v| v.trim().parse::<u64>().ok())
    {
        Some(0) => None,
        Some(s) => Some(std::time::Duration::from_secs(s)),
        None => Some(std::time::Duration::from_secs(default_secs)),
    }
}

/// Read a full `Connection: close` HTTP response, tolerating a peer that
/// closes without TLS close_notify (#1592). A read error after a
/// SYNTACTICALLY COMPLETE response keeps the data; before completeness it
/// still propagates — a truncated body is never silently returned. More than
/// `max` bytes is an error naming the cap (#2825), and so is a response
/// whose final head is not whole within `HTTP_MAX_HEAD_BYTES` (C-408, #4137 —
/// the call-handle client's cap, now on this path too: the protocol class).
/// Errors are `url`'s classified texts. Whether a response that ENDED is whole
/// is the caller's question (`http_parse_response`), because it depends on
/// the request method. The read stops as soon as a body framed by its length
/// or by chunks is whole, as every other client does: a server that keeps
/// the connection open after answering, `Connection: close` or not, is not
/// waited on until the read times out. Only a body framed by the close is
/// read to the close.
pub fn read_response_tolerant(stream: &mut impl std::io::Read, url: &str, max: Option<usize>, head_request: bool) -> Result<std::vec::Vec<u8>, String> {
    let mut response = std::vec::Vec::new();
    let mut buf = [0u8; 8192];
    let mut framed: Option<(usize, HttpBodyLength)> = None;
    let mut chunks_at = 0usize;
    loop {
        match http_read_retrying(stream, &mut buf) {
            Ok(0) => break,
            Ok(n) => {
                response.extend_from_slice(&buf[..n]);
                if let Some(max) = max.filter(|m| response.len() > *m) {
                    return Err(http_too_large_text(url, max));
                }
                if framed.is_none() {
                    // The cap is on the head itself: one whose blank line
                    // arrives in the read that crosses the cap is past it too.
                    match http_final_head(&response) {
                        Some((_, end)) if end > HTTP_MAX_HEAD_BYTES => {
                            return Err(http_error_text(HttpErrorClass::Protocol, url));
                        }
                        Some((start, end)) => {
                            let fields = http_head_fields(&String::from_utf8_lossy(&response[start..end]));
                            let length = http_body_length(head_request, http_status_of(&response[start..end]), &fields)
                                .map_err(|_| http_error_text(HttpErrorClass::Protocol, url))?;
                            framed = Some((end + 4, length));
                        }
                        None if response.len() > HTTP_MAX_HEAD_BYTES => {
                            return Err(http_error_text(HttpErrorClass::Protocol, url));
                        }
                        None => {}
                    }
                }
                let whole = match framed {
                    Some((_, HttpBodyLength::Empty)) => true,
                    Some((body, HttpBodyLength::Length(len))) => response.len() - body >= len,
                    Some((body, HttpBodyLength::Chunked)) => chunked_scan(&response[body..], &mut chunks_at),
                    Some((_, HttpBodyLength::UntilClose)) | None => false,
                };
                if whole {
                    break;
                }
            }
            Err(e) => {
                if response_is_complete(&response, head_request) {
                    break;
                }
                return Err(http_io_error_text(url, &e));
            }
        }
    }
    Ok(response)
}

/// One `read`, retried while the kernel interrupts it: an `Interrupted` read
/// moved no bytes and says nothing about the response. Every client read runs
/// under a socket timeout, and on Linux a blocking `recv` on a socket with
/// SO_RCVTIMEO fails with EINTR whenever a signal reaches the reading thread,
/// SA_RESTART or not (signal(7)) — the SIGCHLD of a process the program spawns
/// while a call is in flight is one. Taken as the end of the exchange, it
/// turned a whole response into `malformed or incomplete response`.
pub fn http_read_retrying<R: std::io::Read + ?Sized>(r: &mut R, buf: &mut [u8]) -> std::io::Result<usize> {
    loop {
        match r.read(buf) {
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            other => return other,
        }
    }
}

/// The status code of a head's status line (0 when it has none).
fn http_status_of(head: &[u8]) -> i64 {
    let end = head.windows(2).position(|w| w == b"\r\n").unwrap_or(head.len());
    String::from_utf8_lossy(&head[..end]).split_whitespace().nth(1).and_then(|s| s.parse().ok()).unwrap_or(0)
}

/// Is this status an interim (1xx) answer the final one follows? `101
/// Switching Protocols` is final — the connection is no longer HTTP after it.
fn http_is_interim(status: i64) -> bool {
    (100..200).contains(&status) && status != 101
}

/// The FINAL response head in `resp`, skipping any complete 1xx interim
/// heads before it (`100 Continue`, `103 Early Hints` — RFC 9110 §15.2, what
/// curl, Go and Python do; #2824): `(start, end)` with `end` at its blank
/// line. `None` while no final head is whole.
pub fn http_final_head(resp: &[u8]) -> Option<(usize, usize)> {
    let mut start = 0;
    loop {
        let end = start + resp[start..].windows(4).position(|w| w == b"\r\n\r\n")?;
        if http_is_interim(http_status_of(&resp[start..end])) {
            start = end + 4;
            continue;
        }
        return Some((start, end));
    }
}

/// The field lines of a head (after its status line): wire order, repeats
/// kept, names in their wire spelling.
fn http_head_fields(head: &str) -> std::vec::Vec<(String, String)> {
    head.lines()
        .skip(1)
        .filter_map(|line| {
            let (k, v) = line.split_once(':')?;
            Some((k.trim().to_string(), v.trim().to_string()))
        })
        .collect()
}

/// How the body of an answer is framed (RFC 9112 §6.3), decided in one place
/// for every client shape. No body: the answer to a HEAD, a 1xx, a 204 and a
/// 304, whatever their framing fields say. Then `Transfer-Encoding`, which
/// must be exactly `chunked` (a coding this client cannot undo is refused,
/// never handed over as if it were the body) and wins over any
/// `Content-Length`. Then `Content-Length`: digits only, and several values,
/// in one field or many, only when they agree. With neither, the body runs to
/// the close. These are the rules Go's net/http applies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HttpBodyLength {
    Empty,
    Length(usize),
    Chunked,
    UntilClose,
}

pub fn http_body_length(head_request: bool, status: i64, fields: &[(String, String)]) -> Result<HttpBodyLength, String> {
    if head_request || (100..200).contains(&status) || status == 204 || status == 304 {
        return Ok(HttpBodyLength::Empty);
    }
    let named = |name: &'static str| {
        fields
            .iter()
            .filter(move |(k, _)| k.eq_ignore_ascii_case(name))
            .flat_map(|(_, v)| v.split(','))
            .map(|v| v.trim_matches([' ', '\t']))
    };
    let codings: std::vec::Vec<&str> = named("transfer-encoding").filter(|c| !c.is_empty()).collect();
    if !codings.is_empty() {
        return match codings.as_slice() {
            [only] if only.eq_ignore_ascii_case("chunked") => Ok(HttpBodyLength::Chunked),
            _ => Err(format!("unsupported Transfer-Encoding {:?}", codings.join(", "))),
        };
    }
    let mut length = None;
    for value in named("content-length") {
        if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
            return Err(format!("malformed Content-Length {:?}", value));
        }
        let n = value.parse::<usize>().map_err(|_| format!("Content-Length {} is too large", value))?;
        if length.is_some_and(|m| m != n) {
            return Err("conflicting Content-Length values".to_string());
        }
        length = Some(n);
    }
    Ok(length.map_or(HttpBodyLength::UntilClose, HttpBodyLength::Length))
}

/// Is this response whole by ITS OWN framing? Chunked completeness is judged
/// by the same size-walk the decoder performs, never a substring probe. A
/// framing that cannot be read is never whole.
pub fn response_is_complete(resp: &[u8], head_request: bool) -> bool {
    let Some((start, idx)) = http_final_head(resp) else {
        return false;
    };
    let fields = http_head_fields(&String::from_utf8_lossy(&resp[start..idx]));
    let body = &resp[idx + 4..];
    match http_body_length(head_request, http_status_of(&resp[start..idx]), &fields) {
        Ok(HttpBodyLength::Empty | HttpBodyLength::UntilClose) => true,
        Ok(HttpBodyLength::Length(n)) => body.len() >= n,
        Ok(HttpBodyLength::Chunked) => chunked_body_terminated(body),
        Err(_) => false,
    }
}

/// The size of a chunk from its size line (RFC 9112 §7.1): the hex digits
/// before any `;` chunk extension, which is ignored (#2824). Anything else is
/// an error — never a silent 0 that would end the body early.
pub fn http_chunk_size(line: &[u8]) -> Result<usize, String> {
    let text = String::from_utf8_lossy(line);
    let size = text.split(';').next().unwrap_or("").trim_matches([' ', '\t']);
    if size.is_empty() || !size.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!("malformed chunked body: bad chunk-size line {:?}", text));
    }
    usize::from_str_radix(size, 16).map_err(|_| format!("malformed chunked body: chunk size {:?} is too large", size))
}

/// `chunked_body_terminated` for a body still arriving: `at` keeps the start
/// of the first chunk not yet whole between calls, so each byte is walked
/// once however many reads the body takes.
fn chunked_scan(body: &[u8], at: &mut usize) -> bool {
    loop {
        let Some(line_end) = body[*at..].windows(2).position(|w| w == b"\r\n").map(|i| *at + i) else {
            return false;
        };
        let Ok(size) = http_chunk_size(&body[*at..line_end]) else {
            return false;
        };
        if size == 0 {
            return true;
        }
        match (line_end + 2).checked_add(size).and_then(|e| e.checked_add(2)) {
            Some(next) if next <= body.len() => *at = next,
            _ => return false,
        }
    }
}

/// Walk the chunk sizes exactly as `decode_chunked_bytes` does and report
/// whether the terminal 0-chunk was reached.
pub fn chunked_body_terminated(body: &[u8]) -> bool {
    let mut pos = 0usize;
    loop {
        let Some(line_end) = body[pos..].windows(2).position(|w| w == b"\r\n") else {
            return false;
        };
        let Ok(size) = http_chunk_size(&body[pos..pos + line_end]) else {
            return false;
        };
        if size == 0 {
            return true;
        }
        pos = match (pos + line_end + 2).checked_add(size) {
            Some(p) if p <= body.len() => p,
            _ => return false,
        };
        if body[pos..].starts_with(b"\r\n") {
            pos += 2;
        }
    }
}

/// Chunked transfer-decoding. It runs on BYTES, before any text decoding:
/// chunk sizes count bytes, and a multibyte character may straddle two
/// chunks (#2536), so lossily decoding the framed body first would change
/// its length under the size walk. A malformed size line is an error, and
/// so is a body that ends before its terminating 0-chunk — a size line cut
/// short, a chunk shorter than its size, a chunk without its CRLF (C-408,
/// #4137: these used to return what had arrived as a whole body).
pub fn decode_chunked_bytes(body: &[u8]) -> Result<std::vec::Vec<u8>, String> {
    let incomplete = || "incomplete chunked body".to_string();
    let mut result = std::vec::Vec::new();
    let mut pos = 0usize;
    loop {
        let line_end = match body[pos..].windows(2).position(|w| w == b"\r\n") {
            Some(i) => pos + i,
            None => return Err(incomplete()),
        };
        let size = http_chunk_size(&body[pos..line_end])?;
        if size == 0 {
            return Ok(result);
        }
        let data_start = line_end + 2;
        // Both additions are checked: a size line near usize::MAX makes
        // `data_end + 2` overflow, which used to panic (or wrap to an
        // inverted slice) on a server-chosen chunk size instead of erring.
        let data_end = data_start.checked_add(size);
        match data_end.and_then(|e| Some((e, e.checked_add(2)?))) {
            Some((data_end, crlf_end)) if crlf_end <= body.len() && &body[data_end..crlf_end] == b"\r\n" => {
                result.extend_from_slice(&body[data_start..data_end]);
                pos = crlf_end;
            }
            _ => return Err(incomplete()),
        }
    }
}

/// Start TLS on `stream` and finish the handshake here, so a certificate or
/// handshake failure is reported as the TLS error it is (#2820), in the tls
/// class's one text for `url`.
#[cfg(not(target_arch = "wasm32"))]
pub fn make_tls_stream(
    host: &str,
    url: &str,
    mut stream: std::net::TcpStream,
) -> Result<rustls::StreamOwned<rustls::ClientConnection, std::net::TcpStream>, String> {
    let config = http_tls_config()?;
    let server_name = rustls::pki_types::ServerName::try_from(host.to_string())
        .map_err(|_| http_error_text(HttpErrorClass::Tls, url))?;
    let mut conn = rustls::ClientConnection::new(config, server_name)
        .map_err(|_| http_error_text(HttpErrorClass::Tls, url))?;
    // An interrupted handshake read (see `http_read_retrying`) is retried.
    while conn.is_handshaking() {
        match conn.complete_io(&mut stream) {
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            r => r.map_err(|e| http_tls_error(url, &e))?,
        };
    }
    Ok(rustls::StreamOwned::new(conn, stream))
}

/// A parsed text response: `(status_code, headers, body)`. The header list
/// is EVERY field line in wire order — names keep their wire spelling, and a
/// repeated field (`Set-Cookie`) keeps every occurrence (#1791); the
/// accessors do the case-insensitive matching.
pub type HttpTextResponse = (i64, std::vec::Vec<(String, String)>, String);

/// A parsed response with its body still bytes: `(status_code, headers,
/// transfer-decoded body)`.
pub type HttpRawResponse = (i64, std::vec::Vec<(String, String)>, std::vec::Vec<u8>);

/// Split a response that ended into status, fields and the transfer-decoded
/// body bytes, past any 1xx interim heads, or refuse it as incomplete (C-408,
/// #4137): no whole head (the head-only reply used to come back as its own
/// body with status 0), a chunked body without its 0-chunk, or fewer body
/// bytes than Content-Length. A body past Content-Length is cut at it. A HEAD
/// request, a 1xx, a 204 and a 304 have no body, whatever their framing says
/// (`http_body_length`); with neither framing field the body runs to the
/// close. The framing is
/// removed on BYTES; only a text caller then decodes the body (#2536). The
/// head is ASCII by protocol, so reading it lossily is harmless.
pub fn http_parse_response(response: &[u8], head_request: bool) -> Result<HttpRawResponse, String> {
    let Some((start, idx)) = http_final_head(response) else {
        return Err("incomplete response head".to_string());
    };
    let head = String::from_utf8_lossy(&response[start..idx]);
    let code = http_status_of(&response[start..idx]);
    let fields = http_head_fields(&head);
    let body = &response[idx + 4..];
    let body = match http_body_length(head_request, code, &fields)? {
        HttpBodyLength::Empty => std::vec::Vec::new(),
        HttpBodyLength::Chunked => decode_chunked_bytes(body)?,
        HttpBodyLength::Length(n) if body.len() < n => return Err("incomplete response body".to_string()),
        HttpBodyLength::Length(n) => body[..n].to_vec(),
        HttpBodyLength::UntilClose => body.to_vec(),
    };
    Ok((code, fields, body))
}

/// Write the prepared request and read the whole response.
pub fn http_exchange_raw(stream: &mut (impl std::io::Read + std::io::Write), url: &str, request: &[u8], head_request: bool) -> Result<std::vec::Vec<u8>, String> {
    stream.write_all(request).map_err(|e| http_io_error_text(url, &e))?;
    read_response_tolerant(stream, url, client_max_response_bytes(), head_request)
}

/// The one buffered client every shape projects: prepare (URL, method,
/// headers — refused before any dial), open (proxy, timeouts), TLS, exchange,
/// parse.
fn http_request_raw(
    method: &str,
    url: &str,
    body: &[u8],
    headers: &[(String, String)],
) -> Result<HttpRawResponse, String> {
    let u = http_prepare(method, url, headers)?;
    let (stream, route) = http_client_open(&u, 30)?;
    let request = http_request_bytes(method, &u, &route, body, headers);
    let head_request = method.eq_ignore_ascii_case("HEAD");
    let response = if u.https {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let mut tls = make_tls_stream(&u.host, url, stream)?;
            http_exchange_raw(&mut tls, url, &request, head_request)?
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = stream;
            return Err("HTTPS is not supported on WASM target".to_string());
        }
    } else {
        let mut stream = stream;
        http_exchange_raw(&mut stream, url, &request, head_request)?
    };
    // A framing the decoder cannot walk, or a response that ended before its
    // framing did, is the protocol class — the call-handle client's text.
    http_parse_response(&response, head_request).map_err(|_| http_error_text(HttpErrorClass::Protocol, url))
}

/// The full-response client (#1791): `(status_code, headers, body)` for ANY
/// complete response — a 404 or a 3xx is `Ok`, with its `location` in the
/// header list. Redirects are NEVER followed: the 3xx and its `Location` are
/// the answer, so the final URL is always the URL the caller passed. `Err`
/// is a refused request (URL, method, header) or a transport failure
/// (connection / proxy / TLS / timeout / size cap / framing). The header list
/// is [`http_response_fields`]' form (C-455).
pub fn request_response(
    method: &str,
    url: &str,
    body: &str,
    headers: &[(String, String)],
) -> Result<HttpTextResponse, String> {
    request_response_bytes(method, url, body, headers).map(|(c, h, b)| (c, h, String::from_utf8_lossy(&b).into_owned()))
}

/// `request_response` with both bodies bytes: the request body goes out
/// exactly as given (`http.send` of a `set_body_bytes` request, #4744), and
/// the response body comes back undecoded — the embedded lane's wasi:http
/// transport (ADR-0023 step 7) hands it to the component, whose shim decodes
/// it exactly where the native caller would.
pub fn request_response_bytes(
    method: &str,
    url: &str,
    body: impl AsRef<[u8]>,
    headers: &[(String, String)],
) -> Result<HttpRawResponse, String> {
    http_request_raw(method, url, body.as_ref(), headers).map(|(c, h, b)| (c, http_response_fields(h), b))
}

/// A fetched response's header list as every lane hands it to a program
/// (C-455, almide/almide#4766): each name in ASCII lowercase, wire order and
/// repeats kept, values as sent, and the fields the client manages
/// (`HTTP_FORBIDDEN_HEADERS`, C-370) left out — the form a stock wasi:http
/// host's `fields` hand a guest.
pub fn http_response_fields(mut h: std::vec::Vec<(String, String)>) -> std::vec::Vec<(String, String)> {
    h.retain(|(k, _)| !HTTP_FORBIDDEN_HEADERS.iter().any(|f| f.eq_ignore_ascii_case(k)));
    h.iter_mut().for_each(|(k, _)| k.make_ascii_lowercase());
    h
}

/// The String client: `Ok(body)` for any complete response, `Err` for
/// transport failures (connection / TLS / timeout) — the body projection of
/// `request_response`.
pub fn request(
    method: &str,
    url: &str,
    body: &str,
    headers: &[(String, String)],
) -> Result<String, String> {
    request_response(method, url, body, headers).map(|(_, _, b)| b)
}

/// The status-preserving client: `(status_code, body)` for ANY complete
/// response — a 404 is `Ok((404, body))`, not an `Err` — the status
/// projection of `request_response`.
pub fn request_status(
    method: &str,
    url: &str,
    body: &str,
    headers: &[(String, String)],
) -> Result<(i64, String), String> {
    request_response(method, url, body, headers).map(|(c, _, b)| (c, b))
}

// The call-handle core (#2631 / #2633) rides the same include chain: inlined
// into http.rs's flat module at embed time, compiled into this module for the
// embedded host.
include!("http_call_core.rs");
