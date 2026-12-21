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
    fn fetched(status: i64, headers: impl Into<AlmideList<(String, String)>>, raw: impl Into<AlmideList<u8>>) -> Self {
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

fn upsert_header(headers: &mut AlmideList<(String, String)>, key: &str, value: &str) {
    for slot in headers.iter_mut() {
        if slot.0.eq_ignore_ascii_case(key) {
            slot.1 = value.to_string();
            return;
        }
    }
    headers.push((key.to_string(), value.to_string()));
}

pub fn almide_http_redirect(url: &str, code: i64) -> AlmideHttpResponse {
    AlmideHttpResponse { status: code, body: String::new(), headers: almide_list![("Location".into(), url.to_string())], body_raw: None }
}

pub fn almide_rt_http_not_found(body: &str) -> AlmideHttpResponse {
    AlmideHttpResponse::new(404, body.to_string())
}

pub fn almide_rt_http_json(status: i64, body: &str) -> AlmideHttpResponse {
    AlmideHttpResponse::json(status, body.to_string())
}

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

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AlmideHttpRequest {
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

pub fn almide_http_req_repr(req: &AlmideHttpRequest) -> AlmideString { req.almide_repr().into_almide() }
pub fn almide_http_resp_repr(resp: &AlmideHttpResponse) -> AlmideString { resp.almide_repr().into_almide() }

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

include!("../../../crates/almide-rt-core/src/http_client_core.rs");

fn header_pairs(flat: &[AlmideString]) -> AlmideList<(String, String)> {
    flat.chunks(2).filter(|c| c.len() == 2).map(|c| (c[0].to_string(), c[1].to_string())).collect()
}

pub fn almide_http_request(method: &str, url: &str, body: &str, headers: &[AlmideString]) -> Result<AlmideString, AlmideString> { let __almide_v: Result<String, String> = (|| {
    request(method, url, body, &header_pairs(headers))
})(); __almide_v.into_almide() }

pub fn almide_http_get_response(url: &str) -> Result<AlmideHttpResponse, AlmideString> {
    almide_http_request_response("GET", url, &AlmideList::new(), &[])
}

/// `http.send`: the request body is its bytes (`http.body_bytes`), sent
/// exactly as given (#4744).
pub fn almide_http_request_response(method: &str, url: &str, body: &AlmideList<u8>, headers: &[AlmideString]) -> Result<AlmideHttpResponse, AlmideString> { let __almide_r: Result<AlmideHttpResponse, String> = (|| {
    request_response_bytes(method, url, body, &header_pairs(headers))
        .map(|(status, headers, raw)| AlmideHttpResponse::fetched(status, headers, raw))
})(); __almide_r.map_err(Into::into) }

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

impl AlmideRepr for AlmideHttpCall {
    fn almide_repr(&self) -> String { "HttpCall".to_string() }
}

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

include!("../../../crates/almide-rt-core/src/http_server_core.rs");

/// What `http.serve` runs a request through, as the generated program holds
/// it. It is an `Rc`, so each thread that runs handlers builds its own.
pub type AlmideHttpApp = std::rc::Rc<dyn Fn(AlmideHttpRequest) -> Result<AlmideHttpResponse, AlmideString>>;

type AlmideHttpAppFactory = std::sync::Arc<dyn Fn() -> Result<AlmideHttpApp, AlmideString> + Send + Sync>;

enum AlmideHttpAppEntry {
    Here(Option<AlmideHttpAppFactory>),
    Offered(AlmideHttpApp, AlmideHttpAppFactory),
}

thread_local! {
    static ALMIDE_HTTP_APP_ENTRIES: std::cell::RefCell<std::vec::Vec<AlmideHttpAppEntry>> = const { std::cell::RefCell::new(std::vec::Vec::new()) };
}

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

fn almide_http_limits(max_in_flight: i64, request_timeout_ms: i64, max_body_bytes: i64, body_timeout_ms: i64, handler_reads_body: bool, stop_timeout_ms: i64) -> HttpServerLimits {
    HttpServerLimits::of(max_in_flight, request_timeout_ms, max_body_bytes).reading(body_timeout_ms, handler_reads_body, stop_timeout_ms)
}

fn almide_http_serve_on(
    host: &str,
    port: i64,
    limits: HttpServerLimits,
    handler: &dyn Fn(AlmideHttpRequest) -> Result<AlmideHttpResponse, AlmideString>,
) {
    let factory = almide_http_app_factory_take();
    let listener = match http_server_bind_on(host, port) {
        Ok(l) => l,
        Err(m) => {
            almide_abort(m);
        }
    };
    ALMIDE_HTTP_HANDLER_READS.store(limits.handler_reads_body, std::sync::atomic::Ordering::Relaxed);
    let signals = almide_http_signals::almide_http_signals_arm();
    let watch = http_server_watch(&listener, limits, factory.is_none(), Box::new(almide_http_signals::almide_http_end));
    match factory {
        Some(factory) => almide_http_serve_workers(HttpServerDesk::new(listener, limits), factory),
        None => {
            let pool = http_server_pool(listener, limits);
            while let Some((conn, req)) = pool.next() {
                almide_http_answer(conn, req, handler);
            }
            drop(pool);
        }
    }
    drop(watch);
    almide_http_signals::almide_http_signals_disarm(signals);
    if http_server_forced() {
        almide_stdout_flush();
        std::process::exit(1);
    }
    almide_stdout_flush();
}

thread_local! {
    static ALMIDE_HTTP_UNREAD: std::cell::RefCell<Option<HttpServerConn>> = const { std::cell::RefCell::new(None) };
}

static ALMIDE_HTTP_HANDLER_READS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// `http.receive`: `req` with its body, read now. A request that came whole
/// is itself.
pub fn almide_rt_http_receive(req: &AlmideHttpRequest) -> Result<AlmideHttpRequest, AlmideString> {
    let read = ALMIDE_HTTP_UNREAD.with(|held| held.borrow_mut().as_mut().and_then(HttpServerConn::receive));
    match read {
        None if ALMIDE_HTTP_HANDLER_READS.load(std::sync::atomic::Ordering::Relaxed) && req.body.is_empty() && http_server_announces_body(&req.headers) => {
            Err(HTTP_SERVER_RECEIVED_ELSEWHERE.into())
        }
        None => Ok(req.clone()),
        Some(Err(why)) => Err(why.into()),
        Some(Ok(body)) => {
            let (body, raw) = http_server_body_text(body);
            Ok(AlmideHttpRequest { body: body.into(), body_raw: raw.map(|b| AlmideList::from(b.as_slice())), ..req.clone() })
        }
    }
}

fn almide_http_answer(
    conn: HttpServerConn,
    (method, path, body, headers): HttpServerRequest,
    handler: &dyn Fn(AlmideHttpRequest) -> Result<AlmideHttpResponse, AlmideString>,
) {
    let (body, raw) = http_server_body_text(body);
    let body_raw = raw.map(|b| AlmideList::from(b.as_slice()));
    let (method, path, body): (AlmideString, AlmideString, AlmideString) = (method.into(), path.into(), body.into());
    let asked = (method.clone(), path.clone(), body.clone());
    let id = || http_server_request_id(&asked.0, &asked.1, &asked.2);
    let req = AlmideHttpRequest { method, path, body, headers: headers.into(), params: AlmideList::new(), body_raw };
    almide_request_hooks(0);
    almide_containment(true);
    let reads_body = conn.has_unread_body();
    let mut conn = Some(conn);
    if reads_body {
        ALMIDE_HTTP_UNREAD.with(|held| *held.borrow_mut() = conn.take());
    }
    let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| handler(req)));
    almide_containment(false);
    let Some(conn) = conn.or_else(|| ALMIDE_HTTP_UNREAD.with(|held| held.borrow_mut().take())) else { return };
    almide_request_hooks(if ran.is_err() { 2 } else { 1 });
    let resp = match ran {
        Ok(Ok(r)) => r,
        Ok(Err(_)) if conn.refused().is_some() => {
            let _ = http_server_refuse(conn);
            return;
        }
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
    let _ = http_server_write(conn, resp.status, &resp.headers, resp.body_raw.as_deref().unwrap_or(resp.body.as_bytes()));
}

struct AlmideHttpWork {
    desk: HttpServerDesk,
    factory: AlmideHttpAppFactory,
    working: std::sync::atomic::AtomicUsize,
}

fn almide_http_serve_workers(desk: HttpServerDesk, factory: AlmideHttpAppFactory) {
    let work = std::sync::Arc::new(AlmideHttpWork { desk, factory, working: std::sync::atomic::AtomicUsize::new(0) });
    if almide_http_start_worker(&work) {
        work.desk.watch(&|| {
            if work.desk.unattended() {
                almide_http_start_worker(&work);
            }
            work.working.load(std::sync::atomic::Ordering::SeqCst) > 0
        });
    } else if let Some(seat) = work.desk.seat() {
        almide_http_run_seat(&work, &seat, &|| false);
    }
}

fn almide_http_start_worker(work: &std::sync::Arc<AlmideHttpWork>) -> bool {
    let Some(seat) = work.desk.seat() else { return false };
    let seat = std::sync::Arc::new(seat);
    let own = seat.clone();
    work.working.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let shared = work.clone();
    let run = move || {
        almide_host_worker_enter();
        almide_http_run_seat(&shared, &own, &|| almide_http_start_worker(&shared));
        shared.working.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    };
    if almide_host_worker_thread().name("almide-serve-worker".into()).spawn(run).is_ok() {
        return true;
    }
    work.working.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    work.desk.leave(&seat);
    false
}

fn almide_http_run_seat(work: &AlmideHttpWork, seat: &HttpServerSeat, grow: &dyn Fn() -> bool) {
    let mut app: Option<AlmideHttpApp> = None;
    work.desk.serve(seat, grow, &mut |conn, req| almide_http_run_job(conn, req, &mut app, &work.factory));
}

fn almide_http_run_job(conn: HttpServerConn, req: HttpServerRequest, app: &mut Option<AlmideHttpApp>, factory: &AlmideHttpAppFactory) {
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

mod almide_http_signals {
    use super::*;

#[cfg(unix)]
extern "C" fn almide_http_on_signal(_sig: i32) {
    if http_server_signal() >= 2 {
        almide_http_end(1);
    }
}

/// The run ends inside `serve` (a forced stop is 1): flush stdout and exit
/// with `code`, or return when a print in progress holds the buffer.
pub fn almide_http_end(code: i32) {
    if almide_stdout_try_flush() {
        #[cfg(unix)]
        almide_rt_sys_ffi::exit_now(code);
        #[cfg(not(unix))]
        std::process::exit(code);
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
    body_timeout_ms: i64,
    handler_reads_body: bool,
    stop_timeout_ms: i64,
) {
    let limits = almide_http_limits(max_in_flight, request_timeout_ms, max_body_bytes, body_timeout_ms, handler_reads_body, stop_timeout_ms);
    almide_http_serve_on(host, port, limits, &*handler)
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
    body_timeout_ms: i64,
    handler_reads_body: bool,
    stop_timeout_ms: i64,
    keep_alive_ms: i64,
) {
    let limits = almide_http_limits(max_in_flight, request_timeout_ms, max_body_bytes, body_timeout_ms, handler_reads_body, stop_timeout_ms).keeping(keep_alive_ms);
    almide_http_serve_on(host, port, limits, &*handler)
}
