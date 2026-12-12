// http extern — Rust native HTTP client/server (platform layer)
// Uses std::net::TcpStream for client and TcpListener for server.
// HTTPS via rustls (pure-Rust TLS).
// A streamed body is read through the call handle (start / poll / read_new).

// HashMap already imported by prelude
// Read/Write/TcpStream come from the inlined client core (#1715); the
// server core (#2650) writes its std paths fully qualified, so this file
// imports nothing of its own.

// ── HTTP response/request types ──
// The user-facing `HttpRequest` / `HttpResponse` nominals are RUNTIME-BACKED
// (stdlib_info::RUNTIME_BACKED_TYPES): the emitter spells them under the
// reserved `Almide*` names below (#1821), so a user's own `type HttpRequest`
// never meets a runtime item of the same spelling in the flat-spliced module.
// No bare alias may exist here — it collided (E0428) with exactly that user
// type whenever http.rs was inlined.

#[derive(Clone, Debug, PartialEq)]
pub struct AlmideHttpResponse {
    pub status: i64,
    pub body: String,
    pub headers: AlmideList<(String, String)>,
    /// The fetched body's bytes when they are not valid UTF-8, so `body` holds
    /// their lossy decoding and `body_bytes` answers these. `None` whenever
    /// `body` IS the body: a built response, or a fetched UTF-8 one.
    pub body_raw: Option<AlmideList<u8>>,
}

// A record may hold any of the http types, and a record's repr calls each field's
// (#2647). The body is shown; the headers are counted, not listed.
impl AlmideRepr for AlmideHttpResponse {
    fn almide_repr(&self) -> String {
        format!("HttpResponse {{ status: {}, body: {}, headers: {} }}", self.status.almide_repr(), self.body.almide_repr(), self.headers.len())
    }
}

impl AlmideHttpResponse {
    pub fn new(status: i64, body: String) -> Self {
        Self { status, body, headers: almide_list![("Content-Type".into(), "text/plain".into())], body_raw: None }
    }
    pub fn json(status: i64, body: String) -> Self {
        Self { status, body, headers: almide_list![("Content-Type".into(), "application/json".into())], body_raw: None }
    }
    /// EXACTLY the caller's headers — no seeded `Content-Type` (#1352). Entries
    /// are upserted in map order, so the list carries at most one entry per
    /// case-insensitive field name. Delegates to the same helper the
    /// `almide_rt_http___with_headers` intrinsic uses, so the struct API and the
    /// intrinsic cannot drift apart again — they used to disagree, this one
    /// REPLACING the header list while the intrinsic seeded-then-upserted.
    pub fn with_headers(status: i64, body: String, headers: &[(String, String)]) -> Self {
        Self::from_headers(status, body, headers)
    }
    /// `upsert_header` per entry, through an index of the lowercased names
    /// already stored: the per-entry scan made building n headers O(n²).
    fn from_headers(status: i64, body: String, headers: &[(String, String)]) -> Self {
        let mut list: AlmideList<(String, String)> = AlmideList::with_capacity(headers.len());
        let mut at: std::collections::HashMap<String, usize> = std::collections::HashMap::with_capacity(headers.len());
        for (k, v) in headers.iter() {
            match at.entry(k.to_ascii_lowercase()) {
                std::collections::hash_map::Entry::Occupied(e) => list[*e.get()].1 = v.to_string(),
                std::collections::hash_map::Entry::Vacant(e) => {
                    e.insert(list.len());
                    list.push((k.to_string(), v.to_string()));
                }
            }
        }
        Self { status, body, headers: list, body_raw: None }
    }
    /// A fetched response: the body text is the lossy decoding of `raw`,
    /// which is kept only when that decoding lost bytes.
    fn fetched(status: i64, headers: impl Into<AlmideList<(String, String)>>, raw: impl Into<AlmideList<u8>>) -> Self {
        // The transport hands back host vectors; the response holds Almide lists (ADR-0037).
        let (headers, raw): (AlmideList<(String, String)>, AlmideList<u8>) = (headers.into(), raw.into());
        match String::from_utf8(raw.into()) {
            Ok(body) => Self { status, body, headers, body_raw: None },
            Err(e) => {
                let raw = AlmideList::from(e.into_bytes());
                Self { status, body: String::from_utf8_lossy(&raw).into_owned(), headers, body_raw: Some(raw) }
            }
        }
    }
}

/// Case-insensitive header upsert — RFC 9110 §5.1: field names are
/// case-insensitive, and ASCII-only (a field name is a `token`), which is
/// exactly `eq_ignore_ascii_case`. Replaces the first matching field's VALUE
/// IN PLACE (the name keeps the spelling it was first stored under, and the
/// entry does not move), and appends when the field is absent. Shared by
/// `set_header` and `with_headers` so a response never carries two entries for
/// one field name and set-then-get always round-trips: before #1352
/// `set_header` matched case-SENSITIVELY, so setting `content-type` on a
/// response holding `Content-Type` appended a SECOND entry that the
/// case-insensitive `get_header` then shadowed — the write vanished.
fn upsert_header(headers: &mut AlmideList<(String, String)>, key: &str, value: &str) {
    for slot in headers.iter_mut() {
        if slot.0.eq_ignore_ascii_case(key) {
            slot.1 = value.to_string();
            return;
        }
    }
    headers.push((key.to_string(), value.to_string()));
}

// ── Response builders ──

pub fn almide_http_redirect(url: &str, code: i64) -> AlmideHttpResponse {
    AlmideHttpResponse { status: code, body: String::new(), headers: almide_list![("Location".into(), url.to_string())], body_raw: None }
}

pub fn almide_rt_http_not_found(body: &str) -> AlmideHttpResponse {
    AlmideHttpResponse::new(404, body.to_string())
}

// `http.response` and `http.redirect` are Almide (ADR-0032): a response's
// Content-Type is its body's type, written through `__with_headers`.

pub fn almide_rt_http_json(status: i64, body: &str) -> AlmideHttpResponse {
    AlmideHttpResponse::json(status, body.to_string())
}

/// A `Body`'s bytes (#4311): the text `body` answers is their lossy decoding,
/// and the bytes themselves are kept in `body_raw` when that decoding lost
/// any — the fetched response's rule (`AlmideHttpResponse::fetched`), so
/// `body_bytes` and `http.serve` answer them exactly.
fn body_from_bytes(body: &[u8]) -> (String, Option<AlmideList<u8>>) {
    match std::str::from_utf8(body) {
        Ok(text) => (text.to_string(), None),
        Err(_) => (String::from_utf8_lossy(body).into_owned(), Some(AlmideList::from(body))),
    }
}

pub fn almide_rt_http___with_headers(status: i64, body: &AlmideList<u8>, flat: &[AlmideString]) -> AlmideHttpResponse {
    let (text, raw) = body_from_bytes(body);
    let mut resp = AlmideHttpResponse::from_headers(status, text, &header_pairs(flat));
    resp.body_raw = raw;
    resp
}

/// `http.__http_response_flat`: the pairs as given, each name written once by its
/// caller (`response`, `redirect`), so it is `__with_headers` without a merge
/// to do.
pub fn almide_rt_http___http_response_flat(status: i64, body: &AlmideList<u8>, flat: &[AlmideString]) -> AlmideHttpResponse {
    almide_rt_http___with_headers(status, body, flat)
}

/// `http.__http_response_ascii_lower`: a header name ASCII-lowercased, as
/// the owned-header check compares it (RFC 9110 §5.1).
pub fn almide_rt_http___http_response_ascii_lower(s: &str) -> AlmideString {
    s.to_ascii_lowercase().into_almide()
}

pub fn almide_http_set_status(mut resp: AlmideHttpResponse, code: i64) -> AlmideHttpResponse {
    resp.status = code; resp
}

pub fn almide_http_get_body(resp: &AlmideHttpResponse) -> AlmideString { let __almide_v: String = (|| {
    resp.body.clone()
})(); __almide_v.into_almide() }

/// `http.body_bytes` on a response: the bytes the server sent, never the
/// lossy text `body` answers.
pub fn almide_http_get_body_bytes(resp: &AlmideHttpResponse) -> AlmideList<u8> {
    resp.body_raw.clone().unwrap_or_else(|| AlmideList::from(resp.body.as_bytes()))
}

pub fn almide_http_set_header(mut resp: AlmideHttpResponse, key: &str, value: &str) -> AlmideHttpResponse {
    upsert_header(&mut resp.headers, key, value);
    resp
}

pub fn almide_http_get_header(resp: &AlmideHttpResponse, key: &str) -> Option<AlmideString> { let __almide_v: Option<String> = (|| {
    resp.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v.clone())
})(); __almide_v.into_almide() }

/// The status code of a response — the read twin of `almide_http_set_status`
/// (#1791; the Almide surface had no status GETTER before the response family).
pub fn almide_http_status_code(resp: &AlmideHttpResponse) -> i64 {
    resp.status
}

/// EVERY value of one field, in wire order — the accessor that keeps a
/// repeated field (`Set-Cookie`) whole where `get_header` answers the first.
pub fn almide_http_header_values(resp: &AlmideHttpResponse, key: &str) -> AlmideList<AlmideString> { let __almide_v: AlmideList<String> = (|| {
    resp.headers.iter().filter(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v.clone()).collect()
})(); __almide_v.into_almide() }

/// Every header as flat `[k1, v1, k2, v2, …]`, wire spelling and order,
/// a repeated field kept (R-http-09) — the Almide side pairs it up.
pub fn almide_http_headers_flat(resp: &AlmideHttpResponse) -> AlmideList<AlmideString> { let __almide_v: AlmideList<String> = (|| {
    flat_pairs(&resp.headers)
})(); __almide_v.into_almide() }

fn flat_pairs(headers: &[(String, String)]) -> AlmideList<String> {
    headers.iter().flat_map(|(k, v)| [k.clone(), v.clone()]).collect()
}

/// `http.set_body` on a response; also the router's HEAD answer (the GET
/// route's status and headers, no body).
pub fn almide_http_set_body(mut resp: AlmideHttpResponse, body: &str) -> AlmideHttpResponse {
    resp.body = body.to_string();
    resp.body_raw = None;
    resp
}

/// `with_body` / `set_body` / `set_body_bytes` on a response: a `Body`'s bytes, kept exactly (#4311).
pub fn almide_http_set_body_bytes(mut resp: AlmideHttpResponse, body: &AlmideList<u8>) -> AlmideHttpResponse {
    (resp.body, resp.body_raw) = body_from_bytes(body);
    resp
}

pub fn almide_http_set_cookie(mut resp: AlmideHttpResponse, name: &str, value: &str) -> AlmideHttpResponse {
    resp.headers.push(("Set-Cookie".into(), format!("{}={}", name, value)));
    resp
}

// ── Request accessors ──

// `PartialEq` (#3755): a request is a plain value — `==`, a Set element and
// a Map key compare it by content, as the wasm leg's representation does.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AlmideHttpRequest {
    // The request's text fields are shared strings (#4767): building a request
    // around a body or reading one back counts a reference, as on wasm, where
    // a copy of every String argument made `new_request` O(n) on native only.
    pub method: AlmideString,
    pub path: AlmideString,
    pub body: AlmideString,
    pub headers: AlmideList<(String, String)>,
    /// Path parameters bound by `http.router` (#2588): `{id}` in the route
    /// pattern → `("id", "42")`. Empty for a request the listener parsed.
    pub params: AlmideList<(String, String)>,
    /// The body's bytes when `set_body_bytes` was given, or `http.serve`
    /// received (#5230), bytes that are not valid UTF-8, so `body` holds their lossy decoding while `body_bytes`
    /// and `http.send` / `http.start` carry these exactly (#4744) — the
    /// response's `body_raw` rule. `None` whenever `body` IS the body.
    pub body_raw: Option<AlmideList<u8>>,
}

/// `http.new_request` (#2588): a request built in code, so a handler or a
/// router can be exercised without a socket. `target` is the request-target
/// as it appears on the wire — path plus any `?query`.
pub fn almide_rt_http___new_request(method: AlmideString, target: AlmideString, body: AlmideString, flat: &[AlmideString]) -> AlmideHttpRequest {
    AlmideHttpRequest {
        method,
        path: target,
        body,
        headers: header_pairs(flat),
        params: AlmideList::new(),
        body_raw: None,
    }
}

pub fn almide_http_param(req: &AlmideHttpRequest, name: &str) -> Option<AlmideString> { let __almide_v: Option<String> = (|| {
    req.params.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone())
})(); __almide_v.into_almide() }

/// Router plumbing: bind path parameters, given flat `[k1, v1, k2, v2, …]`
/// pairs (the shape the wasm rep stores them in). New bindings go IN FRONT of
/// the ones an enclosing `mount` bound, so `param` finds the innermost first
/// and `{org}` of `mount("/orgs/{org}", sub)` stays visible inside `sub`.
pub fn almide_http_req_with_params(mut req: AlmideHttpRequest, flat: &[AlmideString]) -> AlmideHttpRequest {
    let mut params: AlmideList<(String, String)> =
        flat.chunks(2).filter(|c| c.len() == 2).map(|c| (c[0].to_string(), c[1].to_string())).collect();
    params.append(&mut req.params);
    req.params = params;
    req
}

/// Router plumbing for `http.mount`: the sub-app sees the target with the
/// mount prefix stripped.
pub fn almide_http_req_with_path(mut req: AlmideHttpRequest, target: &str) -> AlmideHttpRequest {
    req.path = target.into();
    req
}

// ADR-0013 stage 2: the request and response keep their own `String`s and
// cross the runtime boundary unchanged.
// Ordinary impl items keep these runtime identities visible to the native
// dependency index as well as to the full runtime prelude.
impl AlmideIntoStr for AlmideHttpResponse {
    type Out = Self;
    fn into_almide(self) -> Self { self }
}
impl AlmideIntoStr for AlmideHttpRequest {
    type Out = Self;
    fn into_almide(self) -> Self { self }
}

impl AlmideRepr for AlmideHttpRequest {
    fn almide_repr(&self) -> String {
        format!("HttpRequest {{ method: {}, path: {}, body: {}, headers: {} }}", self.method.as_str().to_string().almide_repr(), self.path.as_str().to_string().almide_repr(), self.body.as_str().to_string().almide_repr(), self.headers.len())
    }
}

// `http.__http_request_repr` / `__http_response_repr` (#4204): the declared
// reprs are these impls; the wasm legs' self-hosted twins print the same text.
pub fn almide_http_req_repr(req: &AlmideHttpRequest) -> AlmideString { req.almide_repr().into_almide() }
pub fn almide_http_resp_repr(resp: &AlmideHttpResponse) -> AlmideString { resp.almide_repr().into_almide() }

// `http.__http_request_eq` / `__http_response_eq` / `__http_call_eq` (#4749):
// the declared equalities are the structs' own `PartialEq`, the `==` the other
// render emits; the certified native render calls them for a `==` over one.
pub fn almide_http_req_eq(a: &AlmideHttpRequest, b: &AlmideHttpRequest) -> bool { a == b }
pub fn almide_http_resp_eq(a: &AlmideHttpResponse, b: &AlmideHttpResponse) -> bool { a == b }

pub fn almide_http_req_method(req: &AlmideHttpRequest) -> AlmideString { req.method.clone() }
pub fn almide_http_req_path(req: &AlmideHttpRequest) -> AlmideString { req.path.clone() }
pub fn almide_http_req_body(req: &AlmideHttpRequest) -> AlmideString { req.body.clone() }

pub fn almide_http_req_header(req: &AlmideHttpRequest, key: &str) -> Option<AlmideString> { let __almide_v: Option<String> = (|| {
    req.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v.clone())
})(); __almide_v.into_almide() }

/// The request twins of the response's header readers and writers (R-http-12):
/// the same case-insensitive rules over the request's header list.
pub fn almide_http_req_header_values(req: &AlmideHttpRequest, key: &str) -> AlmideList<AlmideString> { let __almide_v: AlmideList<String> = (|| {
    req.headers.iter().filter(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v.clone()).collect()
})(); __almide_v.into_almide() }

pub fn almide_http_req_headers_flat(req: &AlmideHttpRequest) -> AlmideList<AlmideString> { let __almide_v: AlmideList<String> = (|| {
    flat_pairs(&req.headers)
})(); __almide_v.into_almide() }

pub fn almide_http_req_set_header(mut req: AlmideHttpRequest, key: &str, value: &str) -> AlmideHttpRequest {
    upsert_header(&mut req.headers, key, value);
    req
}

pub fn almide_http_req_set_body(mut req: AlmideHttpRequest, body: &str) -> AlmideHttpRequest {
    req.body = body.into();
    req.body_raw = None;
    req
}

/// `http.set_body_bytes` on a request (#4744): the bytes are the body. Valid
/// UTF-8 is held as the text itself; anything else keeps its exact bytes in
/// `body_raw` beside the lossy text `body` answers — the fetched response's
/// rule (`AlmideHttpResponse::fetched`).
pub fn almide_http_req_set_body_bytes(mut req: AlmideHttpRequest, body: &AlmideList<u8>) -> AlmideHttpRequest {
    match std::str::from_utf8(body) {
        Ok(text) => {
            req.body = text.into();
            req.body_raw = None;
        }
        Err(_) => {
            req.body = String::from_utf8_lossy(body).into_owned().into();
            req.body_raw = Some(body.clone());
        }
    }
    req
}

/// `http.body_bytes` on a request: the bytes `set_body_bytes` was given,
/// never the lossy text `body` answers.
pub fn almide_http_req_body_bytes(req: &AlmideHttpRequest) -> AlmideList<u8> {
    req.body_raw.clone().unwrap_or_else(|| AlmideList::from(req.body.as_bytes()))
}

pub fn almide_http_get(url: &str) -> Result<AlmideString, AlmideString> {
    almide_http_request("GET", url, "", &[])
}

// ── HTTP Client ──
//
// The client core (parse/timeout/framing/TLS/exchange, all three result
// shapes) lives in crates/almide-rt-core/src/http_client_core.rs and is
// inlined here at embed time (#1715) — the SAME text the embedded host
// links, so the C-328 equality holds by shared code. The wrappers below
// only adapt the flat Almide header list to the core's pair slice.
include!("../../../crates/almide-rt-core/src/http_client_core.rs");

/// Headers cross from Almide flat (`[k1, v1, k2, v2, …]`, R-http-09) and into
/// the shared core as a plain pair slice; an odd trailing name is dropped.
fn header_pairs(flat: &[AlmideString]) -> AlmideList<(String, String)> {
    flat.chunks(2).filter(|c| c.len() == 2).map(|c| (c[0].to_string(), c[1].to_string())).collect()
}

pub fn almide_http_request(method: &str, url: &str, body: &str, headers: &[AlmideString]) -> Result<AlmideString, AlmideString> { let __almide_v: Result<String, String> = (|| {
    request(method, url, body, &header_pairs(headers))
})(); __almide_v.into_almide() }

// ── Full-response client (#1791) ──
//
// The twin of every verb-shaped String client, answering the WHOLE response
// as an `AlmideHttpResponse` — status, every header line in wire order
// (repeats kept), body — for ANY complete response; `Err` is transport-only.
// Redirects are never followed, so a 3xx arrives with its `Location`. The
// String and status clients above are projections of `request_response` in
// the shared core, so the three shapes cannot drift apart.

pub fn almide_http_get_response(url: &str) -> Result<AlmideHttpResponse, AlmideString> {
    almide_http_request_response("GET", url, &AlmideList::new(), &[])
}

/// `http.send`: the request body is its bytes (`http.body_bytes`), sent
/// exactly as given (#4744).
pub fn almide_http_request_response(method: &str, url: &str, body: &AlmideList<u8>, headers: &[AlmideString]) -> Result<AlmideHttpResponse, AlmideString> { let __almide_r: Result<AlmideHttpResponse, String> = (|| {
    request_response_bytes(method, url, body, &header_pairs(headers))
        .map(|(status, headers, raw)| AlmideHttpResponse::fetched(status, headers, raw))
})(); __almide_r.map_err(Into::into) }

// ── Call handle (#2631) ──
//
// The in-flight call itself — the worker thread, the limits, cancel, the
// UTF-8-safe `read_new` split and the streaming step — is the shared core
// crates/almide-rt-core/src/http_call_core.rs (inlined above with the client
// core), the SAME text the embedded wasm host serves `--target wasm` with
// (#2633). What stays here is the native handle's ownership: copies of an
// `HttpCall` share one call, and dropping the last copy cancels it.

/// The owner of a call: its drop (the last copy of the handle going away)
/// cancels the call.
pub struct AlmideHttpCallOwner {
    shared: std::sync::Arc<AlmideHttpCallShared>,
}

impl Drop for AlmideHttpCallOwner {
    fn drop(&mut self) {
        self.shared.cancel();
    }
}

/// The Almide `HttpCall`. Copies share one call.
#[derive(Clone)]
pub struct AlmideHttpCall {
    inner: std::sync::Arc<AlmideHttpCallOwner>,
}

impl std::fmt::Debug for AlmideHttpCall {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("HttpCall")
    }
}

// A call in flight has no value to show: it is the handle, as Debug says.
impl AlmideRepr for AlmideHttpCall {
    fn almide_repr(&self) -> String { "HttpCall".to_string() }
}

// `http.__http_call_repr` (#4204): a call in flight shows only its type name.
pub fn almide_http_call_repr(c: &AlmideHttpCall) -> AlmideString { c.almide_repr().into_almide() }
pub fn almide_http_call_eq(a: &AlmideHttpCall, b: &AlmideHttpCall) -> bool { a == b }

impl PartialEq for AlmideHttpCall {
    fn eq(&self, other: &Self) -> bool {
        std::sync::Arc::ptr_eq(&self.inner, &other.inner)
    }
}

impl AlmideHttpCall {
    fn shared(&self) -> &AlmideHttpCallShared {
        &self.inner.shared
    }
}

fn http_call_response(r: Result<HttpCallResponse, String>) -> Result<AlmideHttpResponse, String> {
    r.map(|(status, headers, raw)| AlmideHttpResponse::fetched(status, headers, raw))
}

pub fn almide_http_call_start(
    method: &str,
    url: &str,
    body: &[u8],
    headers: &[AlmideString],
    total_ms: i64,
    idle_ms: i64,
) -> Result<AlmideHttpCall, String> {
    let shared = http_call_spawn(method, url, body, header_pairs(headers).into(), total_ms, idle_ms)?;
    Ok(AlmideHttpCall { inner: std::sync::Arc::new(AlmideHttpCallOwner { shared }) })
}

/// `http.start` — the private `__call_start` its Almide wrapper calls with
/// the limits record spread into two Ints (the sibling-call mangling names it).
/// The body is the request's bytes, sent exactly as given (#4744).
pub fn almide_rt_http___call_start(
    method: &str,
    url: &str,
    body: &AlmideList<u8>,
    headers: &[AlmideString],
    total_ms: i64,
    idle_ms: i64,
) -> Result<AlmideHttpCall, AlmideString> { let __almide_r: Result<AlmideHttpCall, String> = (|| { almide_http_call_start(method, url, body, headers, total_ms, idle_ms) })(); __almide_r.map_err(Into::into) }

/// `http.start_to` (#5134): `http.start` to the given IP addresses, in
/// order, with no name lookup and no proxy; the URL's host stays the TLS
/// server name and `Host`.
pub fn almide_rt_http___start_call_to(
    method: &str,
    url: &str,
    body: &AlmideList<u8>,
    headers: &[AlmideString],
    total_ms: i64,
    idle_ms: i64,
    addresses: &[AlmideString],
) -> Result<AlmideHttpCall, AlmideString> {
    let __almide_r: Result<AlmideHttpCall, String> = (|| {
        let shared = http_call_spawn_to(method, url, body, header_pairs(headers).into(), (total_ms, idle_ms), addresses)?;
        Ok(AlmideHttpCall { inner: std::sync::Arc::new(AlmideHttpCallOwner { shared }) })
    })();
    __almide_r.map_err(Into::into)
}

/// Never blocks: `None` while the call runs, the result once it ended.
pub fn almide_http_call_poll(c: &AlmideHttpCall) -> Option<Result<AlmideHttpResponse, AlmideString>> { let __almide_v: Option<Result<AlmideHttpResponse, String>> = (|| {
    http_call_poll(c.shared()).map(http_call_response)
})(); __almide_v.into_almide() }

/// Block until the call ends (bounded by its limits) and answer it: ANY
/// complete response is `Ok`, as with `request_response`.
pub fn almide_http_call_wait(c: &AlmideHttpCall) -> Result<AlmideHttpResponse, AlmideString> { let __almide_r: Result<AlmideHttpResponse, String> = (|| {
    http_call_response(http_call_wait(c.shared()))
})(); __almide_r.map_err(Into::into) }

/// The body text received since the previous `read_new`; never blocks. A
/// multibyte character split across reads is held back until it is whole.
pub fn almide_http_call_read_new(c: &AlmideHttpCall) -> AlmideString { let __almide_v: String = (|| {
    http_call_read_new(c.shared())
})(); __almide_v.into_almide() }

pub fn almide_http_call_cancel(c: &AlmideHttpCall) {
    c.shared().cancel();
}


// ── HTTP Server ──
//
// The server core (bind / accept + parse / the response bytes) lives in
// crates/almide-rt-core/src/http_server_core.rs and is inlined here at embed
// time (#2650) — the SAME text the embedded wasm host links for the guest's
// serve ops, so C-367's byte-identity holds by shared code.
include!("../../../crates/almide-rt-core/src/http_poll_sys.rs");
include!("../../../crates/almide-rt-core/src/http_server_core.rs");

/// What `http.serve` runs a request through, as the generated program holds
/// it. It is an `Rc`, so each thread that runs handlers builds its own.
pub type AlmideHttpApp = std::rc::Rc<dyn Fn(AlmideHttpRequest) -> Result<AlmideHttpResponse, AlmideString>>;

/// Builds the served app again (ADR-0020 §5.5): a worker calls it once, on
/// its own thread, for an instance of its own. It crosses threads; the app it
/// answers does not.
type AlmideHttpAppFactory = std::sync::Arc<dyn Fn() -> Result<AlmideHttpApp, AlmideString> + Send + Sync>;

// The app factories of the serve calls this thread is making, innermost
// last. The compiler writes the registrations at the call sites (the stdlib
// declares the slot, `@instance_factory`), and a serve entry reads its own on
// the same thread, so two servers started from two threads never see each
// other's.
//
// `Here` is the factory of the serve call about to run: the served
// expression sits at that call. `Offered` is the factory of an app handed to
// a fn that may serve it through its own parameter (`serve_on(8080, app)`);
// the entry holds that app, so while the entry lives no other app can have
// its address, and a serve call finds the factory by the very app it was
// handed and by nothing else.
enum AlmideHttpAppEntry {
    Here(Option<AlmideHttpAppFactory>),
    Offered(AlmideHttpApp, AlmideHttpAppFactory),
}

thread_local! {
    static ALMIDE_HTTP_APP_ENTRIES: std::cell::RefCell<std::vec::Vec<AlmideHttpAppEntry>> = const { std::cell::RefCell::new(std::vec::Vec::new()) };
}

/// The factory of the serve call running now, taken: the innermost entry when
/// it is this call's own. A call that registered none finds none.
fn almide_http_app_factory_take() -> Option<AlmideHttpAppFactory> {
    ALMIDE_HTTP_APP_ENTRIES.with(|all| match all.borrow_mut().last_mut() {
        Some(AlmideHttpAppEntry::Here(factory)) => factory.take(),
        _ => None,
    })
}

/// Held by a call site across its call. Dropping it forgets every entry the
/// call's arguments registered, so a factory the call never took (an argument
/// propagated an err first, the fn it was offered to did not serve) reaches
/// no later serve call.
pub struct AlmideHttpAppFactoryScope {
    depth: usize,
}

impl Drop for AlmideHttpAppFactoryScope {
    fn drop(&mut self) {
        // The entries hold apps, whose drops may run arbitrary destructors:
        // they leave the table first.
        let gone = ALMIDE_HTTP_APP_ENTRIES.try_with(|all| {
            let mut all = all.borrow_mut();
            let at = self.depth.min(all.len());
            all.split_off(at)
        });
        drop(gone);
    }
}

/// The scope of one call: what its arguments register is forgotten when it
/// returns.
pub fn almide_http_app_factory_mark() -> AlmideHttpAppFactoryScope {
    AlmideHttpAppFactoryScope { depth: ALMIDE_HTTP_APP_ENTRIES.with(|all| all.borrow().len()) }
}

fn almide_http_app_factory_enter(entry: AlmideHttpAppEntry) {
    ALMIDE_HTTP_APP_ENTRIES.with(|all| all.borrow_mut().push(entry));
}

/// `@instance_factory`, the certified render's form: the scope of the serve
/// call that follows, with `build` its factory. `build` evaluates the served
/// expression; that reads top-level items only (the app is instance-closed,
/// E095), so it holds nothing of the calling thread.
pub fn almide_http_app_factory_scope(build: impl Fn() -> Result<AlmideHttpApp, AlmideString> + Send + Sync + 'static) -> AlmideHttpAppFactoryScope {
    let scope = almide_http_app_factory_mark();
    almide_http_app_factory_enter(AlmideHttpAppEntry::Here(Some(std::sync::Arc::new(build))));
    scope
}

/// `@instance_factory`, a served expression at a serve call: `app` is its
/// value on this thread and `build` evaluates it again on a worker's.
pub fn almide_http_app_here(app: AlmideHttpApp, build: impl Fn() -> Result<AlmideHttpApp, AlmideString> + Send + Sync + 'static) -> AlmideHttpApp {
    almide_http_app_factory_enter(AlmideHttpAppEntry::Here(Some(std::sync::Arc::new(build))));
    app
}

/// `@instance_factory`, a served expression handed to a fn that serves its
/// parameter: the factory waits under the app itself.
pub fn almide_http_app_offered(app: AlmideHttpApp, build: impl Fn() -> Result<AlmideHttpApp, AlmideString> + Send + Sync + 'static) -> AlmideHttpApp {
    almide_http_app_factory_enter(AlmideHttpAppEntry::Offered(app.clone(), std::sync::Arc::new(build)));
    app
}

/// An app as a call site spells it: held, or lent by the enclosing fn.
pub trait AlmideHttpAppView {
    fn almide_http_app(&self) -> &AlmideHttpApp;
}

impl AlmideHttpAppView for AlmideHttpApp {
    fn almide_http_app(&self) -> &AlmideHttpApp {
        self
    }
}

impl<T: AlmideHttpAppView + ?Sized> AlmideHttpAppView for &T {
    fn almide_http_app(&self) -> &AlmideHttpApp {
        (**self).almide_http_app()
    }
}

/// `@instance_factory`, a serve call whose app is a variable of the enclosing
/// fn (its parameter, E095): the factory offered with that very app becomes
/// this call's, and with none offered this call has none.
pub fn almide_http_app_selected(app: impl AlmideHttpAppView) -> AlmideHttpApp {
    let app = app.almide_http_app().clone();
    let factory = ALMIDE_HTTP_APP_ENTRIES.with(|all| {
        all.borrow().iter().rev().find_map(|entry| match entry {
            AlmideHttpAppEntry::Offered(offered, factory) if std::rc::Rc::ptr_eq(offered, &app) => Some(factory.clone()),
            _ => None,
        })
    });
    almide_http_app_factory_enter(AlmideHttpAppEntry::Here(factory));
    app
}

pub fn almide_http_serve(port: i64, handler: std::rc::Rc<dyn Fn(AlmideHttpRequest) -> Result<AlmideHttpResponse, AlmideString>>) {
    almide_http_serve_on(HTTP_SERVER_DEFAULT_HOST, port, HTTP_SERVER_DEFAULT_LIMITS, &*handler)
}

/// `http.serve_with_limits` (ADR-0020 §5.7, C-475): the limits record arrives
/// as its fields.
pub fn almide_http_serve_with(
    port: i64,
    handler: std::rc::Rc<dyn Fn(AlmideHttpRequest) -> Result<AlmideHttpResponse, AlmideString>>,
    max_in_flight: i64,
    request_timeout_ms: i64,
    max_body_bytes: i64,
    host: &str,
) {
    almide_http_serve_on(host, port, HttpServerLimits::of(max_in_flight, request_timeout_ms, max_body_bytes), &*handler)
}

/// `http.serve_keep_alive` (#5139, C-475): `http.serve_with_limits`, its
/// connections kept `keep_alive_ms` for a next request.
pub fn almide_http_serve_keep_alive(
    port: i64,
    handler: std::rc::Rc<dyn Fn(AlmideHttpRequest) -> Result<AlmideHttpResponse, AlmideString>>,
    max_in_flight: i64,
    request_timeout_ms: i64,
    max_body_bytes: i64,
    host: &str,
    keep_alive_ms: i64,
) {
    almide_http_serve_on(host, port, HttpServerLimits::of(max_in_flight, request_timeout_ms, max_body_bytes).keeping(keep_alive_ms), &*handler)
}

fn almide_http_serve_on(
    host: &str,
    port: i64,
    limits: HttpServerLimits,
    handler: &dyn Fn(AlmideHttpRequest) -> Result<AlmideHttpResponse, AlmideString>,
) {
    // Taken before anything can fail, so it is this call's or nobody's.
    let factory = almide_http_app_factory_take();
    // `http.serve` is typed never-err (`-> Unit`), so a caller's `!` is a
    // no-op (#1049) and a returned Err only surfaced when the call happened
    // to be a fn's tail — elsewhere the server silently never started. A
    // bind failure ABORTS instead, the same line and exit code in every
    // position and on the embedded wasm lane (C-367).
    let listener = match http_server_bind_on(host, port) {
        Ok(l) => l,
        Err(m) => {
            almide_abort(m);
        }
    };
    // Shutdown (ADR-0020 §5.6, #2692): a signal ends the serving below; the
    // requests in flight are answered first, for at most the request timeout.
    let signals = almide_http_signals::almide_http_signals_arm();
    let watch = http_server_watch(&listener, limits.request_timeout_ms, Box::new(almide_http_signals::almide_http_force_stop));
    match factory {
        // ADR-0020 §5.5 (#2665, C-474): the handler runs for the requests in
        // flight at once, each worker thread with an app of its own. The
        // worker that accepted a connection does all of it (#5139), so a slow
        // client holds that one only.
        Some(factory) => almide_http_serve_workers(HttpServerDesk::new(listener, limits).parked(), &*factory),
        // A call that came with no factory (the serve fn held as a value):
        // the one app the caller built runs here, one request at a time.
        // Connections are accepted, read and written by the pool's own
        // threads (`max_in_flight` in flight, a 10 s request-head deadline,
        // #4021), so a slow client holds one of them and never the handler.
        None => {
            let pool = http_server_pool(listener, limits);
            while let Some((conn, req)) = pool.next() {
                almide_http_answer(conn, req, handler);
            }
            // The responses handed to the pool are written before `serve`
            // returns (the listener closed when the accept thread stopped).
            drop(pool);
        }
    }
    drop(watch);
    almide_http_signals::almide_http_signals_disarm(signals);
    // A second signal that raced the last response: the forced stop.
    if http_server_forced() {
        almide_stdout_flush();
        std::process::exit(1);
    }
    // The drained stop: stdout reaches its file/pipe now — one buffer for the
    // process, so every worker's lines — and `http.serve` returns, so main's
    // statements after it run and main's code is the exit code.
    almide_stdout_flush();
}

/// Run `handler` for one request and send its answer.
///
/// A handler err is a fixed 500 body naming the request's id, and the error
/// itself goes to stderr under it (C-409, #4150). A runtime abort inside the
/// handler is contained to its request (#4203): ALMIDE_CONTAIN, a flag of
/// this thread, makes the abort unwind instead of exiting, and the same fixed
/// 500 answers it, so one request reaching an out-of-bounds index or a
/// division by zero does not end the server.
fn almide_http_answer(
    conn: HttpServerConn,
    (method, path, body, headers): HttpServerRequest,
    handler: &dyn Fn(AlmideHttpRequest) -> Result<AlmideHttpResponse, AlmideString>,
) {
    let (body, raw) = http_server_body_text(body);
    let body_raw = raw.map(|b| AlmideList::from(b.as_slice()));
    let (method, path, body): (AlmideString, AlmideString, AlmideString) = (method.into(), path.into(), body.into());
    // The id reads every byte of the request, so only a failure takes it.
    let asked = (method.clone(), path.clone(), body.clone());
    let id = || http_server_request_id(&asked.0, &asked.1, &asked.2);
    let req = AlmideHttpRequest { method, path, body, headers: headers.into(), params: AlmideList::new(), body_raw };
    almide_request_hooks(0);
    almide_containment(true);
    let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| handler(req)));
    almide_containment(false);
    // #4203: an abort closes the handles the handler opened and left open.
    almide_request_hooks(if ran.is_err() { 2 } else { 1 });
    let resp = match ran {
        Ok(Ok(r)) => r,
        Ok(Err(e)) => {
            let id = id();
            eprintln!("{}", http_server_handler_error_line(&id, &e));
            AlmideHttpResponse::new(500, http_server_handler_error_body(&id))
        }
        Err(payload) => {
            let text = payload
                .downcast_ref::<AlmideContained>()
                .map(|c| c.0.clone())
                .or_else(|| payload.downcast_ref::<&str>().map(|s| s.to_string()))
                .or_else(|| payload.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "panic".to_string());
            let id = id();
            eprintln!("{}", http_server_handler_abort_line(&id, &text));
            AlmideHttpResponse::new(500, http_server_handler_error_body(&id))
        }
    };
    // A bytes body is sent as its bytes, never its lossy text (#4311).
    let _ = http_server_write(conn, resp.status, &resp.headers, resp.body_raw.as_deref().unwrap_or(resp.body.as_bytes()));
}

// ── Handlers on worker threads (ADR-0020 §5.5, #2665, C-474) ──
//
// A worker serves one connection after another, whole: it accepts, reads the
// request, runs the handler and writes the answer (`HttpServerDesk`, #5139). A
// worker is started when the last one accepting got a connection, up to
// `max_in_flight`. Each worker builds its own app with the call's factory,
// once, on its own thread — the app is instance-closed and reaches no `var`
// (E095, E008), so how many there are is not observable. What handlers share
// is the kv store (process-wide, `update` atomic) and stdout (one buffer
// behind a lock, a print call's bytes contiguous). The random stream is seeded
// per thread (random.rs), so no two workers share one.
//
// While computing work has every core (`almide_cores_taken_lately`: guests of
// `wasmhost.invoke`), more workers are more threads that wait for a core: a
// request read or an answer ready then waits for its thread, not for the work,
// and at 32 requests at a time the slowest took twice as long. So there are
// `almide_http_feeders` workers then: one over that ends with its connection,
// and none is added unless nobody accepts (`unattended`), as when every worker
// has a slow client or a long run. At any other time nothing changes.

/// The workers that keep every core busy with computing work: half as many
/// again as there are cores.
fn almide_http_feeders() -> usize {
    static CORES: std::sync::LazyLock<usize> = std::sync::LazyLock::new(|| std::thread::available_parallelism().map_or(4, |n| n.get()));
    *CORES + CORES.div_ceil(2)
}

type AlmideHttpFactory = dyn Fn() -> Result<AlmideHttpApp, AlmideString> + Send + Sync;

/// What the workers of one serve call share.
struct AlmideHttpWork<'a> {
    desk: HttpServerDesk,
    factory: &'a AlmideHttpFactory,
    /// Workers started and not ended.
    working: std::sync::atomic::AtomicUsize,
}

fn almide_http_serve_workers(desk: HttpServerDesk, factory: &AlmideHttpFactory) {
    let work = AlmideHttpWork { desk, factory, working: std::sync::atomic::AtomicUsize::new(0) };
    std::thread::scope(|scope| {
        // Stopping: each worker answers the request it has, then ends; the
        // scope waits for them (the watcher bounds the wait, ADR-0020 §5.6).
        if almide_http_start_worker(scope, &work) {
            work.desk.watch(&|| {
                if work.desk.unattended() {
                    almide_http_start_worker(scope, &work);
                }
                work.working.load(std::sync::atomic::Ordering::SeqCst) > 0
            });
        } else if let Some(seat) = work.desk.seat() {
            // The OS gave no thread: requests are answered here, one by one.
            almide_http_run_seat(&work, &seat, &|| false);
        }
    });
}

/// Start one more worker, if `max_in_flight` and the OS allow it.
fn almide_http_start_worker<'s>(scope: &'s std::thread::Scope<'s, '_>, work: &'s AlmideHttpWork<'_>) -> bool {
    let Some(seat) = work.desk.seat() else { return false };
    let seat = std::sync::Arc::new(seat);
    let own = seat.clone();
    work.working.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let run = move || {
        // The render's worker-thread setup (the stack-overflow handler).
        almide_host_worker_enter();
        almide_http_run_seat(work, &own, &|| {
            (work.desk.seated() < almide_http_feeders() || !almide_cores_taken_lately()) && almide_http_start_worker(scope, work)
        });
        work.working.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    };
    if almide_host_worker_thread().name("almide-serve-worker".into()).spawn_scoped(scope, run).is_ok() {
        return true;
    }
    work.working.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    work.desk.leave(&seat);
    false
}

/// Serve connections from `seat` until the server is stopping.
fn almide_http_run_seat(work: &AlmideHttpWork<'_>, seat: &HttpServerSeat, grow: &dyn Fn() -> bool) {
    let mut app: Option<AlmideHttpApp> = None;
    let over = || almide_cores_taken_lately() && work.desk.step_down(seat, almide_http_feeders());
    work.desk.serve_until(seat, grow, &over, &mut |conn, req| almide_http_run_job(conn, req, &mut app, work.factory));
}

/// One request on this thread: build this thread's app if it has none, then
/// run it. An app that does not build here answers the request as a handler
/// err does, and the next request tries again.
fn almide_http_run_job(conn: HttpServerConn, req: HttpServerRequest, app: &mut Option<AlmideHttpApp>, factory: &AlmideHttpFactory) {
    if app.is_none() {
        match factory() {
            Ok(built) => *app = Some(built),
            Err(e) => return almide_http_answer(conn, req, &|_: AlmideHttpRequest| -> Result<AlmideHttpResponse, AlmideString> { Err(e.clone()) }),
        }
    }
    if let Some(run) = app.as_ref() {
        almide_http_answer(conn, req, &**run);
    }
}

// ── Shutdown signals (native; the shared part is in http_server_core) ──
//
// stdout is ONE buffer for the process (the prelude's ALMIDE_STDOUT_BUF, a
// lock; std's own line-buffered stdout in the verified render), so any thread
// can flush what every worker printed. The forced stop is therefore the
// watcher's own act: it flushes and `_exit(1)`s. It never waits for the
// buffer — a print in progress holds it — and returns instead, to be called
// again on the watcher's next tick. A second signal after `http.serve`
// returned (no watcher runs then) is acted on by the handler itself, the same
// way: flush if the buffer is free, exit 1.
//
// Windows has no SIGTERM: Ctrl-C and Ctrl-Break start the drain, and the
// console handler runs on a thread of its own.

// Keep all platform branches together; consumers carry this module whole.
mod almide_http_signals {
    use super::*;
// The C calls (signal / _exit, and SetConsoleCtrlHandler on Windows) are
// sys.rs's `almide_rt_sys_ffi`.

/// Count the signal; from the second on, stop by force. `signal(2)`'s handler
/// runs on whichever thread the kernel picks, and the buffer is the
/// process's, so there is no thread to hand it to.
#[cfg(unix)]
extern "C" fn almide_http_on_signal(_sig: i32) {
    if http_server_signal() >= 2 {
        almide_http_force_stop();
    }
}

/// The forced stop: flush stdout and exit 1, or return when a print in
/// progress holds the buffer.
pub fn almide_http_force_stop() {
    if almide_stdout_try_flush() {
        #[cfg(unix)]
        almide_rt_sys_ffi::exit_now(1);
        #[cfg(not(unix))]
        std::process::exit(1);
    }
}

/// Install the handler for SIGTERM and SIGINT; answers the dispositions to
/// restore. A signal the process was started with IGNORED (SIGINT under a
/// non-interactive shell's `&`, a `nohup`) stays ignored.
#[cfg(unix)]
pub fn almide_http_signals_arm() -> [(i32, almide_rt_sys_ffi::Disposition); 2] {
    use almide_rt_sys_ffi as ffi;
    let handler = ffi::Disposition::handler(almide_http_on_signal);
    [ffi::SIGTERM, ffi::SIGINT].map(|sig| {
        let prev = ffi::set_signal(sig, handler);
        if prev == ffi::Disposition::IGNORE {
            ffi::set_signal(sig, ffi::Disposition::IGNORE);
        }
        (sig, prev)
    })
}

/// After `http.serve` returned, a signal still ends the run as a forced
/// stop (flush, exit 1) while main goes on — the handler stays. A serve that
/// ran on another thread (a `fan` arm) gives the signals back what they did
/// before it: the program around it did not ask for a server's stop.
#[cfg(unix)]
pub fn almide_http_signals_disarm(prev: [(i32, almide_rt_sys_ffi::Disposition); 2]) {
    if std::thread::current().name() == Some("main") {
        return;
    }
    for (sig, disposition) in prev {
        almide_rt_sys_ffi::set_signal(sig, disposition);
    }
}

// CTRL_C_EVENT = 0, CTRL_BREAK_EVENT = 1.
#[cfg(windows)]
extern "system" fn almide_http_on_ctrl(event: u32) -> i32 {
    match event {
        0 | 1 => {
            http_server_signal();
            1
        }
        _ => 0,
    }
}

#[cfg(windows)]
pub fn almide_http_signals_arm() {
    almide_rt_sys_ffi::set_console_ctrl_handler(almide_http_on_ctrl, true);
}

#[cfg(windows)]
pub fn almide_http_signals_disarm(_: ()) {
    almide_rt_sys_ffi::set_console_ctrl_handler(almide_http_on_ctrl, false);
}

#[cfg(not(any(unix, windows)))]
pub fn almide_http_signals_arm() {}

#[cfg(not(any(unix, windows)))]
pub fn almide_http_signals_disarm(_: ()) {}

}

// The listener has the declaration's Unit return: bind failures abort and
// a drained shutdown returns normally. The handler retains its Result carrier;
// its Err is reported as a 500 by the common listener loop.
pub fn almide_rt_http_serve(
    port: i64,
    handler: std::rc::Rc<dyn Fn(AlmideHttpRequest) -> Result<AlmideHttpResponse, AlmideString>>,
) {
    almide_http_serve(port, handler)
}

/// `http.__serve_with`: what `http.serve_with_limits` is lowered to, its
/// `ServeLimits` passed as the record's fields in declaration order.
pub fn almide_rt_http___serve_with(
    port: i64,
    handler: std::rc::Rc<dyn Fn(AlmideHttpRequest) -> Result<AlmideHttpResponse, AlmideString>>,
    max_in_flight: i64,
    request_timeout_ms: i64,
    max_body_bytes: i64,
    host: &str,
) {
    almide_http_serve_with(port, handler, max_in_flight, request_timeout_ms, max_body_bytes, host)
}

/// `http.__serve_keep_alive`: what `http.serve_keep_alive` is lowered to, its
/// `ServeLimits` passed as `__serve_with`'s are.
pub fn almide_rt_http___serve_keep_alive(
    port: i64,
    handler: std::rc::Rc<dyn Fn(AlmideHttpRequest) -> Result<AlmideHttpResponse, AlmideString>>,
    max_in_flight: i64,
    request_timeout_ms: i64,
    max_body_bytes: i64,
    host: &str,
    keep_alive_ms: i64,
) {
    almide_http_serve_keep_alive(port, handler, max_in_flight, request_timeout_ms, max_body_bytes, host, keep_alive_ms)
}
