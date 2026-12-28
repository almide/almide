/// A request URL as the wire needs it.
#[derive(Debug, Clone, PartialEq)]
pub struct AlmideHttpUrl {
    pub https: bool,
    /// The host to dial and to name in TLS: a lowercased (punycoded) name,
    /// or an IP literal WITHOUT brackets.
    pub host: String,
    pub port: u16,
    /// The `Host` header: the host (an IPv6 literal bracketed) plus `:port`
    /// when the port is not the scheme's default.
    pub authority: String,
    /// The origin-form request target: the path (at least `/`) and the
    /// query, percent-encoded, without the fragment.
    pub target: String,
    /// The percent-decoded `user` and `password` of the userinfo, if any.
    pub userinfo: Option<(std::vec::Vec<u8>, std::vec::Vec<u8>)>,
    /// The URL as the program passed it: the operand every error names.
    pub url: String,
    pub except: std::vec::Vec<String>,
}

impl AlmideHttpUrl {
    /// `host:port` with the port always present (CONNECT's authority-form).
    pub fn host_port(&self) -> String {
        if self.host.contains(':') {
            format!("[{}]:{}", self.host, self.port)
        } else {
            format!("{}:{}", self.host, self.port)
        }
    }
}

fn http_url_error(url: &str, why: &str) -> String {
    format!("{}{}: {}", HTTP_ERR_URL_HEAD, http_quote_url(url), why)
}

/// Parse an http / https URL (#2821). `Err` names the URL and the problem.
///
/// Where a browser could read the URL as pointing somewhere else, the rules
/// are url.parse's (ALS-T27, C-402, #4116): the text is cleaned as the
/// WHATWG URL parser cleans it (leading and trailing C0 control or space
/// stripped, tab / LF / CR removed); a backslash or another control
/// character is refused — `http://allowed.example\@127.0.0.1/` would
/// otherwise dial 127.0.0.1 where a WHATWG validator reads allowed.example;
/// a numeric host that is not four canonical decimal labels (`127.1`,
/// `0x7f.0.0.1`, `2130706433`) is refused, where the resolver would quietly
/// dial its canonical form; and `.` / `..` path segments, `%2e` spellings
/// included, are removed before the target is sent.
pub fn http_parse_url(url: &str) -> Result<AlmideHttpUrl, String> {
    let (url, except) = match url.rsplit_once('\u{1e}') {
        Some((url, listed)) => (url, listed.split('\u{1f}').filter(|e| !e.is_empty()).map(str::to_string).collect()),
        None => (url, std::vec::Vec::new()),
    };
    let bad = |why: String| http_url_error(url, &why);
    let cleaned = http_url_clean(url).map_err(bad)?;
    let (https, rest) = http_url_scheme(&cleaned).map_err(bad)?;
    let default_port: u16 = if https { 443 } else { 80 };
    let auth_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, tail) = rest.split_at(auth_end);
    let (userinfo, hostport) = match authority.rfind('@') {
        Some(i) => (Some(&authority[..i]), &authority[i + 1..]),
        None => (None, authority),
    };
    let (host, port_text) = http_url_host(hostport).map_err(bad)?;
    let port = http_url_port(port_text, default_port).map_err(bad)?;
    let bracketed = if host.contains(':') { format!("[{}]", host) } else { host.clone() };
    let authority = if port == default_port { bracketed } else { format!("{}:{}", bracketed, port) };
    let userinfo = userinfo.filter(|u| !u.is_empty()).map(|u| {
        let (user, pass) = u.split_once(':').unwrap_or((u, ""));
        (http_percent_decode_bytes(user), http_percent_decode_bytes(pass))
    });
    let target = http_url_target(tail);
    Ok(AlmideHttpUrl { https, host, port, authority, target, userinfo, url: url.to_string(), except })
}

fn http_url_clean(url: &str) -> Result<String, String> {
    let kept: String = url
        .trim_matches(|c: char| (c as u32) <= 0x20)
        .chars()
        .filter(|c| !matches!(c, '\t' | '\n' | '\r'))
        .collect();
    if kept.chars().any(|c| (c as u32) < 0x20 || c as u32 == 0x7f) {
        return Err("a control character is not allowed in a URL".to_string());
    }
    if kept.contains('\\') {
        return Err("a backslash is not allowed in a URL".to_string());
    }
    Ok(kept)
}

fn http_url_ipv4_ok(host: &str) -> bool {
    let mut labels: std::vec::Vec<&str> = host.split('.').collect();
    if labels.len() > 1 && labels.last() == Some(&"") {
        labels.pop();
    }
    let last = labels.last().copied().unwrap_or("");
    let digits = |l: &str| !l.is_empty() && l.bytes().all(|b| b.is_ascii_digit());
    let numeric = digits(last)
        || ((last.starts_with("0x") || last.starts_with("0X")) && last[2..].bytes().all(|b| b.is_ascii_hexdigit()));
    if !numeric {
        return true;
    }
    let all: std::vec::Vec<&str> = host.split('.').collect();
    all.len() == 4
        && all.iter().all(|l| digits(l) && l.len() <= 3 && (l.len() == 1 || !l.starts_with('0')) && l.parse::<u16>().is_ok_and(|n| n <= 255))
}

fn http_url_remove_dots(path: &str) -> String {
    let Some(body) = path.strip_prefix('/') else {
        return path.to_string();
    };
    let segs: std::vec::Vec<&str> = body.split('/').collect();
    let mut out: std::vec::Vec<&str> = std::vec::Vec::new();
    for (i, seg) in segs.iter().enumerate() {
        let last = i + 1 == segs.len();
        let kind = match seg.to_ascii_lowercase().as_str() {
            "." | "%2e" => 1,
            ".." | ".%2e" | "%2e." | "%2e%2e" => 2,
            _ => 0,
        };
        match kind {
            2 => {
                out.pop();
                if last {
                    out.push("");
                }
            }
            1 => {
                if last {
                    out.push("");
                }
            }
            _ => out.push(seg),
        }
    }
    format!("/{}", out.join("/"))
}

fn http_url_scheme(url: &str) -> Result<(bool, &str), String> {
    let is_scheme = |s: &str| {
        s.as_bytes().first().is_some_and(|b| b.is_ascii_alphabetic())
            && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'-' || b == b'.')
    };
    let (scheme, rest) = match url.find(':') {
        Some(i) if is_scheme(&url[..i]) && url[i + 1..].starts_with("//") => {
            (url[..i].to_ascii_lowercase(), &url[i + 3..])
        }
        Some(i) if url[..i].eq_ignore_ascii_case("http") || url[..i].eq_ignore_ascii_case("https") => {
            let [head, tail] = HTTP_ERR_URL_SLASHES;
            return Err(format!("{}{}{}", head, almide_rt_errtext_escape(&url[..i]), tail));
        }
        _ => return Err(HTTP_ERR_URL_NO_SCHEME.to_string()),
    };
    match scheme.as_str() {
        "http" => Ok((false, rest)),
        "https" => Ok((true, rest)),
        other => {
            let [head, tail] = HTTP_ERR_URL_SCHEME;
            Err(format!("{}{}{}", head, almide_rt_errtext_escape(other), tail))
        }
    }
}

fn http_url_host(hostport: &str) -> Result<(String, Option<&str>), String> {
    let Some(v6) = hostport.strip_prefix('[') else {
        return match hostport.split_once(':') {
            Some((_, p)) if p.contains(':') => {
                Err("an IPv6 address must be written in brackets, e.g. http://[::1]:8080/".to_string())
            }
            Some((h, p)) => Ok((http_numeric_host_checked(http_normalize_host(h)?)?, Some(p))),
            None => Ok((http_numeric_host_checked(http_normalize_host(hostport)?)?, None)),
        };
    };
    let close = v6.find(']').ok_or_else(|| "unterminated IPv6 address (missing \"]\")".to_string())?;
    let addr: std::net::Ipv6Addr =
        v6[..close].parse().map_err(|_| format!("invalid IPv6 address {}", http_quote(&v6[..close])))?;
    let after = &v6[close + 1..];
    let port = match after.strip_prefix(':') {
        Some(p) => Some(p),
        None if after.is_empty() => None,
        None => return Err(format!("unexpected {} after the IPv6 address", http_quote(after))),
    };
    Ok((addr.to_string(), port))
}

fn http_numeric_host_checked(host: String) -> Result<String, String> {
    if http_url_ipv4_ok(&host) {
        Ok(host)
    } else {
        Err(format!("non-canonical IPv4 host {} (write it as four decimal numbers)", http_quote(&host)))
    }
}

fn http_url_port(port_text: Option<&str>, default_port: u16) -> Result<u16, String> {
    match port_text {
        None | Some("") => Ok(default_port),
        Some(p) => match p.parse::<u16>() {
            Ok(n) if n > 0 && p.bytes().all(|b| b.is_ascii_digit()) => Ok(n),
            _ => {
                let [head, tail] = HTTP_ERR_URL_PORT;
                Err(format!("{}{}{}", head, http_quote(p), tail))
            }
        },
    }
}

fn http_url_target(tail: &str) -> String {
    let tail = tail.split('#').next().unwrap_or("");
    let (path, query) = match tail.split_once('?') {
        Some((p, q)) => (p, Some(q)),
        None => (tail, None),
    };
    let mut target = if path.is_empty() { "/".to_string() } else { http_percent_encode(&http_url_remove_dots(path), false) };
    if let Some(q) = query {
        target.push('?');
        target.push_str(&http_percent_encode(q, true));
    }
    target
}

fn http_normalize_host(host: &str) -> Result<String, String> {
    if host.is_empty() {
        return Err("empty host".to_string());
    }
    let labels: std::vec::Vec<&str> = host.split('.').collect();
    let mut out: std::vec::Vec<String> = std::vec::Vec::with_capacity(labels.len());
    for (i, label) in labels.iter().enumerate() {
        if label.is_empty() {
            if i + 1 == labels.len() && i > 0 {
                out.push(String::new());
                continue;
            }
            return Err(format!("empty label in host {}", http_quote(host)));
        }
        let lower: std::vec::Vec<char> = label.chars().flat_map(char::to_lowercase).collect();
        if let Some(c) = lower.iter().find(|c| c.is_ascii() && !(c.is_ascii_alphanumeric() || **c == '-' || **c == '_')) {
            return Err(format!("invalid character {} in host {}", http_quote(&c.to_string()), http_quote(host)));
        }
        if lower.iter().all(char::is_ascii) {
            out.push(lower.into_iter().collect());
        } else {
            let encoded = http_punycode(&lower).ok_or_else(|| format!("host {} cannot be punycoded", http_quote(host)))?;
            out.push(format!("xn--{}", encoded));
        }
    }
    Ok(out.join("."))
}

fn http_punycode(input: &[char]) -> Option<String> {
    const BASE: u32 = 36;
    const TMIN: u32 = 1;
    const TMAX: u32 = 26;
    fn digit(d: u32) -> char {
        if d < 26 { (b'a' + d as u8) as char } else { (b'0' + (d - 26) as u8) as char }
    }
    fn adapt(delta: u32, points: u32, first: bool) -> u32 {
        let mut delta = if first { delta / 700 } else { delta / 2 };
        delta += delta / points;
        let mut k = 0;
        while delta > ((BASE - TMIN) * TMAX) / 2 {
            delta /= BASE - TMIN;
            k += BASE;
        }
        k + (BASE - TMIN + 1) * delta / (delta + 38)
    }
    let mut out: String = input.iter().filter(|c| c.is_ascii()).collect();
    let basic = out.len() as u32;
    if basic > 0 {
        out.push('-');
    }
    let (mut n, mut delta, mut bias, mut handled) = (128u32, 0u32, 72u32, basic);
    while (handled as usize) < input.len() {
        let m = input.iter().map(|&c| c as u32).filter(|&c| c >= n).min()?;
        delta = delta.checked_add((m - n).checked_mul(handled + 1)?)?;
        n = m;
        for &c in input {
            let c = c as u32;
            if c < n {
                delta = delta.checked_add(1)?;
            }
            if c == n {
                let mut q = delta;
                let mut k = BASE;
                loop {
                    let t = if k <= bias { TMIN } else if k >= bias + TMAX { TMAX } else { k - bias };
                    if q < t {
                        break;
                    }
                    out.push(digit(t + (q - t) % (BASE - t)));
                    q = (q - t) / (BASE - t);
                    k += BASE;
                }
                out.push(digit(q));
                bias = adapt(delta, handled + 1, handled == basic);
                delta = 0;
                handled += 1;
            }
        }
        delta = delta.checked_add(1)?;
        n += 1;
    }
    Some(out)
}

fn http_percent_encode(s: &str, query: bool) -> String {
    let mut out = String::with_capacity(s.len());
    for &b in s.as_bytes() {
        let encode = b <= b' '
            || b >= 0x7f
            || matches!(b, b'"' | b'<' | b'>')
            || (!query && matches!(b, b'`' | b'{' | b'}'))
            || (query && b == b'\'');
        if encode {
            out.push_str(&format!("%{:02X}", b));
        } else {
            out.push(b as char);
        }
    }
    out
}

fn http_percent_decode_bytes(s: &str) -> std::vec::Vec<u8> {
    let b = s.as_bytes();
    let hex = |c: u8| (c as char).to_digit(16);
    let mut out = std::vec::Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if let (b'%', Some(h), Some(l)) =
            (b[i], b.get(i + 1).and_then(|&c| hex(c)), b.get(i + 2).and_then(|&c| hex(c)))
        {
            out.push((h * 16 + l) as u8);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    out
}

/// Standard base64 with padding (RFC 4648) — the Basic credential encoding.
/// The base64 alphabet (RFC 4648 §4) the Basic credentials are written in;
/// the p3 shim lays the same table out as data (wasi_p3_http_err.rs).
pub const HTTP_BASE64_ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
/// The field a URL's userinfo is sent in, unless the caller sent one (any case).
pub const HTTP_AUTHORIZATION: &str = "Authorization";
/// The head of its value: `Basic <base64 of user:password>` (RFC 7617).
pub const HTTP_BASIC_SCHEME: &str = "Basic ";

fn http_base64(input: &[u8]) -> String {
    const T: &[u8; 64] = HTTP_BASE64_ALPHABET;
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let n = chunk.iter().enumerate().fold(0u32, |acc, (i, &b)| acc | (b as u32) << (16 - 8 * i));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(T[((n >> (18 - 6 * i)) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

fn http_basic_credentials(user: &[u8], pass: &[u8]) -> String {
    let mut cred = user.to_vec();
    cred.push(b':');
    cred.extend_from_slice(pass);
    format!("{}{}", HTTP_BASIC_SCHEME, http_base64(&cred))
}

fn http_is_tchar(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b)
}

/// Refuse a method or header that would let the caller's text split the
/// request, or a header the client manages (C-370): per header, the name,
/// then the value, then the name against `HTTP_FORBIDDEN_HEADERS` — the
/// order the p3 shim checks in, so the first refusal is the same text.
pub fn http_check_request(method: &str, headers: &[(String, String)]) -> Result<(), String> {
    if method.is_empty() || !method.bytes().all(http_is_tchar) {
        return Err(format!(
            "invalid HTTP method {}: a method is a token (RFC 9110) — no spaces, controls or line breaks",
            http_quote(method)
        ));
    }
    for (k, v) in headers {
        let refuse = |(head, tail): (&str, &str)| format!("{}{}{}", head, http_quote(k), tail);
        if k.is_empty() || !k.bytes().all(http_is_tchar) {
            return Err(refuse(HTTP_ERR_HEADER_NAME));
        }
        if v.bytes().any(|b| (b < 0x20 && b != b'\t') || b == 0x7f) {
            return Err(refuse(HTTP_ERR_HEADER_VALUE));
        }
        if HTTP_FORBIDDEN_HEADERS.iter().any(|f| f.eq_ignore_ascii_case(k)) {
            return Err(refuse(HTTP_ERR_HEADER_FORBIDDEN));
        }
    }
    Ok(())
}

/// Everything a request needs before it is dialled: the URL, parsed, and the
/// method and headers, checked. `http.start` answers the same `Err` here,
/// synchronously.
pub fn http_prepare(method: &str, url: &str, headers: &[(String, String)]) -> Result<AlmideHttpUrl, String> {
    let u = http_parse_url(url)?;
    http_check_request(method, headers)?;
    Ok(u)
}

/// How the request reaches the origin once the connection is open: the
/// request-target to write (origin-form, or absolute-form through an HTTP
/// forward proxy) and the `Proxy-Authorization` that proxy wants.
#[derive(Debug, Clone)]
pub struct AlmideHttpRoute {
    pub target: String,
    pub proxy_auth: Option<String>,
}

/// The request head + body: `Host` (with the port when it is not the
/// default), `Connection: close`, `Authorization: Basic` from the URL's
/// userinfo unless the caller sent an `Authorization`, the proxy's
/// credentials, a `Content-Length` whenever a body rides along (plus a
/// default JSON `Content-Type` unless the caller named one) and a
/// `Content-Length: 0` on an empty POST, PUT or PATCH (RFC 9110 §8.6: a
/// server may refuse one without it with 411, as Google's do), then the
/// caller's headers in map order, less a `Content-Length` (the client frames
/// the body, `HTTP_FRAMING_HEADERS`). A caller's `Host` replaces ours, as in
/// curl. ONE writer for every client shape, so the wire request cannot drift
/// between them. The headers must have passed `http_check_request`. The body
/// is BYTES and goes out exactly as given (#4744): a `set_body_bytes` upload
/// that is not UTF-8 is not re-encoded on the way to the wire.
pub fn http_request_bytes(
    method: &str,
    u: &AlmideHttpUrl,
    route: &AlmideHttpRoute,
    body: &[u8],
    headers: &[(String, String)],
) -> std::vec::Vec<u8> {
    let has = |name: &str| headers.iter().any(|(k, _)| k.eq_ignore_ascii_case(name));
    let mut req = format!("{} {} HTTP/1.1\r\n", method, route.target);
    if !has("host") {
        req.push_str(&format!("Host: {}\r\n", u.authority));
    }
    req.push_str("Connection: close\r\n");
    if let (Some((user, pass)), false) = (&u.userinfo, has(HTTP_AUTHORIZATION)) {
        req.push_str(&format!("{}: {}\r\n", HTTP_AUTHORIZATION, http_basic_credentials(user, pass)));
    }
    if let (Some(auth), false) = (&route.proxy_auth, has("proxy-authorization")) {
        req.push_str(&format!("Proxy-Authorization: {}\r\n", auth));
    }
    if !body.is_empty() {
        req.push_str(&format!("Content-Length: {}\r\n", body.len()));
        if !has("content-type") {
            req.push_str("Content-Type: application/json\r\n");
        }
    } else if ["POST", "PUT", "PATCH"].iter().any(|m| method.eq_ignore_ascii_case(m)) {
        req.push_str("Content-Length: 0\r\n");
    }
    for (k, v) in headers.iter().filter(|(k, _)| !http_is_framing_header(k)) {
        req.push_str(&format!("{}: {}\r\n", k, v));
    }
    req.push_str("\r\n");
    let mut wire = req.into_bytes();
    wire.extend_from_slice(body);
    wire
}

include!("http_proxy_core.rs");

/// The largest response head (status line + fields) any path accepts.
pub const HTTP_MAX_HEAD_BYTES: usize = 1 << 20;

/// The response size cap: 1 GiB unless ALMIDE_HTTP_MAX_RESPONSE_BYTES
/// overrides it; `0` means no cap.
pub fn client_max_response_bytes() -> Option<usize> {
    match std::env::var("ALMIDE_HTTP_MAX_RESPONSE_BYTES").ok().and_then(|v| v.trim().parse::<usize>().ok()) {
        Some(0) => None,
        Some(n) => Some(n),
        None => Some(1 << 30),
    }
}

#[allow(dead_code)]
fn http_head_too_large(url: &str) -> String {
    http_error_text(HttpErrorClass::Protocol, url)
}

fn http_dial_same_place(ip: std::net::IpAddr) -> std::net::IpAddr {
    match ip {
        std::net::IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(std::net::IpAddr::V6(v6), std::net::IpAddr::V4),
        v4 => v4,
    }
}

fn http_dial_excepted(addr: &std::net::SocketAddr, except: &[String]) -> Option<String> {
    let ip = http_dial_same_place(addr.ip());
    except.iter().find_map(|entry| {
        let (host, port) = match entry.strip_prefix('[').and_then(|rest| rest.split_once(']')) {
            Some((host, tail)) => (host, tail.strip_prefix(':')),
            None => match entry.rsplit_once(':') {
                Some((host, port)) if !host.contains(':') && !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) => (host, Some(port)),
                _ => (entry.as_str(), None),
            },
        };
        let listed = http_dial_same_place(host.parse::<std::net::IpAddr>().ok()?);
        let same = listed == ip || (ip.is_unspecified() && listed.is_loopback());
        let port_same = port.is_none_or(|p| p.parse::<u16>().ok() == Some(addr.port()));
        (same && port_same).then(|| entry.clone())
    })
}

fn http_dial(
    host: &str,
    port: u16,
    except: &[String],
    timeout: &dyn Fn() -> Option<std::time::Duration>,
) -> Result<std::net::TcpStream, HttpDialError> {
    let addrs: std::vec::Vec<std::net::SocketAddr> =
        std::net::ToSocketAddrs::to_socket_addrs(&(host, port)).map_err(|_| HttpDialError::Resolve)?.collect();
    if let Some((ip, entry)) = addrs.iter().find_map(|a| http_dial_excepted(a, except).map(|entry| (a.ip(), entry))) {
        return Err(HttpDialError::Excepted(format!("it resolves to `{ip}`, and `{entry}` is excepted by [permissions.except] net")));
    }
    let mut last: Option<std::io::Error> = None;
    for addr in addrs {
        let dialed = match timeout() {
            Some(t) => std::net::TcpStream::connect_timeout(&addr, t),
            None => std::net::TcpStream::connect(addr),
        };
        match dialed {
            Ok(s) => return Ok(s),
            Err(e) => last = Some(e),
        }
    }
    Err(last.map(HttpDialError::Connect).unwrap_or(HttpDialError::Resolve))
}

fn http_client_open(u: &AlmideHttpUrl, read_default_secs: u64) -> Result<(std::net::TcpStream, AlmideHttpRoute), String> {
    let connect_timeout = client_read_timeout(30);
    let io_timeout = client_read_timeout(read_default_secs);
    http_open_route(u, &mut |host, port| {
        let s = http_dial(host, port, &u.except, &|| connect_timeout).map_err(|e| http_dial_error_text(&u.url, &e))?;
        s.set_read_timeout(io_timeout).ok();
        s.set_write_timeout(io_timeout).ok();
        HTTP_LINE.with(|l| l.borrow().iter().for_each(|l| l.connected(&s)));
        Ok(s)
    })
}

#[cfg(not(target_arch = "wasm32"))]
fn http_tls_config() -> Result<std::sync::Arc<rustls::ClientConfig>, String> {
    static CONFIG: std::sync::OnceLock<Result<std::sync::Arc<rustls::ClientConfig>, String>> = std::sync::OnceLock::new();
    CONFIG
        .get_or_init(|| {
            let mut roots = rustls::RootCertStore::empty();
            roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
            let native = rustls_native_certs::load_native_certs();
            let named = ["SSL_CERT_FILE", "SSL_CERT_DIR"].into_iter().filter(|v| std::env::var_os(v).is_some()).collect::<std::vec::Vec<_>>();
            if !named.is_empty() && native.certs.is_empty() {
                let why = native.errors.first().map(|e| e.to_string()).unwrap_or_else(|| "no certificates found".to_string());
                return Err(format!("TLS error: could not load the CA certificates {} names: {}", named.join(" / "), why));
            }
            roots.add_parsable_certificates(native.certs);
            https_client_config(roots)
                .map(std::sync::Arc::new)
                .map_err(|e| format!("TLS error: the client configuration was refused: {e}"))
        })
        .clone()
}

#[cfg(not(target_arch = "wasm32"))]
fn http_tls_error(url: &str, e: &std::io::Error) -> String {
    if e.get_ref().is_none_or(|i| i.downcast_ref::<rustls::Error>().is_none())
        && matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut)
    {
        return http_error_text(HttpErrorClass::Timeout, url);
    }
    http_error_text(HttpErrorClass::Tls, url)
}
