//! Connections kept for another request (#5139, C-475): `keep_alive_ms` of the
//! shared server core. Each case runs on every way a server takes its
//! connections — the desk with a thread for each connection (Windows), the
//! parked desk (native `http.serve_with_limits` on Linux and macOS: idle
//! connections wait in the kernel, #5139) and the pool (the embedded wasm
//! lane, and a native serve fn called as a value) — so they answer alike. The shutdown case needs a signal, which is process-wide: it
//! is in tests/http_serve_keep_alive_test.rs, with the two lanes whole.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use almide_rt_core::http_server_core as server;

const KEEP: server::HttpServerLimits = server::HttpServerLimits { keep_alive_ms: 10_000, ..server::HTTP_SERVER_DEFAULT_LIMITS };

/// `/nap` takes half a second, `/none` is a 204, `/split` a refused response;
/// any other answer is the request's target and body. `ran` counts the
/// handler's runs.
fn answer(conn: server::HttpServerConn, (_, target, body, _): server::HttpServerRequest, ran: &AtomicUsize) {
    ran.fetch_add(1, Ordering::SeqCst);
    if target == "/nap" {
        thread::sleep(Duration::from_millis(500));
    }
    let evil = [("X-A".to_string(), "a\r\nb".to_string())];
    let _ = match target.as_str() {
        "/none" => server::http_server_write(conn, 204, &[], ""),
        "/split" => server::http_server_write(conn, 200, &evil, "x"),
        _ => server::http_server_write(conn, 200, &[], [target.as_bytes(), &body].concat()),
    };
}

struct Server {
    name: &'static str,
    port: u16,
    ran: Arc<AtomicUsize>,
}

/// One server of each kind. They are left running: stopping one takes the
/// process's signal count.
fn servers(limits: server::HttpServerLimits) -> [Server; 3] {
    fn start(desk: &Arc<server::HttpServerDesk>, ran: &Arc<AtomicUsize>) -> bool {
        let Some(seat) = desk.seat() else { return false };
        let (desk, ran) = (desk.clone(), ran.clone());
        thread::spawn(move || desk.serve(&seat, &|| start(&desk, &ran), &mut |conn, req| answer(conn, req, &ran)));
        true
    }
    let bind = || server::http_server_bind(0).expect("bind");
    let port = |l: &TcpListener| l.local_addr().expect("address").port();
    let (desk, parked, pool) = (bind(), bind(), bind());
    let on_desk = Server { name: "desk", port: port(&desk), ran: Arc::default() };
    let on_parked = Server { name: "parked", port: port(&parked), ran: Arc::default() };
    let on_pool = Server { name: "pool", port: port(&pool), ran: Arc::default() };
    for (desk, ran) in [(server::HttpServerDesk::new(desk, limits), &on_desk.ran), (server::HttpServerDesk::new(parked, limits).parked(), &on_parked.ran)] {
        let desk = Arc::new(desk);
        start(&desk, ran);
        thread::spawn(move || desk.watch(&|| true));
    }
    let ran = on_pool.ran.clone();
    thread::spawn(move || {
        let pool = server::http_server_pool(pool, limits);
        while let Some((conn, req)) = pool.next() {
            answer(conn, req, &ran);
        }
    });
    [on_desk, on_parked, on_pool]
}

fn connect(port: u16) -> TcpStream {
    let s = TcpStream::connect(("127.0.0.1", port)).expect("connect");
    s.set_read_timeout(Some(Duration::from_secs(8))).expect("a read timeout");
    s
}

/// One response off the connection: its head, then as many bytes as its
/// `Content-Length` says. `None`: the connection closed before a first byte.
fn read_one(s: &mut TcpStream) -> Option<String> {
    read_one_raw(s).map(|raw| String::from_utf8(raw).expect("a UTF-8 response"))
}

fn read_one_raw(s: &mut TcpStream) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut byte = [0u8; 1];
    while !out.ends_with(b"\r\n\r\n") {
        match s.read(&mut byte) {
            Ok(1) => out.push(byte[0]),
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => panic!("no answer and no close in 8 s"),
            _ if out.is_empty() => return None,
            end => panic!("{end:?} inside a head: {:?}", String::from_utf8_lossy(&out)),
        }
    }
    let head = String::from_utf8(out.clone()).expect("an ASCII head");
    let len = head.split("\r\n").find_map(|l| l.strip_prefix("Content-Length: ")).map_or(0, |n| n.parse().expect("a length"));
    let mut body = vec![0u8; len];
    s.read_exact(&mut body).expect("the whole body");
    out.extend(body);
    Some(out)
}

fn ask(s: &mut TcpStream, raw: &str) -> String {
    s.write_all(raw.as_bytes()).expect("send");
    read_one(s).expect("an answer")
}

fn get(target: &str) -> String {
    format!("GET {target} HTTP/1.1\r\nHost: a\r\n\r\n")
}

fn ok(body: &str, close: bool) -> String {
    let connection = if close { "Connection: close\r\n" } else { "" };
    format!("HTTP/1.1 200 OK\r\nX-Content-Type-Options: nosniff\r\n{connection}Content-Length: {}\r\n\r\n{body}", body.len())
}

#[test]
fn without_keep_alive_ms_every_answer_closes_its_connection() {
    for s in servers(server::HTTP_SERVER_DEFAULT_LIMITS) {
        let mut c = connect(s.port);
        let asked = "GET /a HTTP/1.1\r\nHost: a\r\nConnection: keep-alive\r\n\r\n";
        assert_eq!(ask(&mut c, asked), ok("/a", true), "{}", s.name);
        assert_eq!(read_one(&mut c), None, "{}", s.name);
    }
}

#[test]
fn a_connection_answers_one_request_after_another_until_the_client_says_close() {
    for s in servers(KEEP) {
        let mut c = connect(s.port);
        assert_eq!(ask(&mut c, &get("/a")), ok("/a", false), "{}", s.name);
        assert_eq!(ask(&mut c, "POST /b HTTP/1.1\r\nHost: a\r\nContent-Length: 2\r\n\r\nhi"), ok("/bhi", false), "{}", s.name);
        assert_eq!(ask(&mut c, "POST /c HTTP/1.1\r\nHost: a\r\nTransfer-Encoding: chunked\r\n\r\n2\r\nyo\r\n0\r\n\r\n"), ok("/cyo", false), "{}", s.name);
        // `close` among other options, in any case.
        assert_eq!(ask(&mut c, "GET /d HTTP/1.1\r\nHost: a\r\nConnection: x, Close\r\n\r\n"), ok("/d", true), "{}", s.name);
        assert_eq!(read_one(&mut c), None, "{}", s.name);
    }
}

/// A body is the bytes that arrived, on a kept connection's later requests as
/// on its first, by its length and in chunks, and in pieces (#5230).
#[test]
fn a_body_that_is_not_utf_8_arrives_byte_for_byte_on_a_later_request() {
    let every: Vec<u8> = (0..=255).collect();
    let cut = vec![b'a', 0xF0, 0x9F, 0x98, b'b', b'\r', b'\n', 0xFF];
    for s in servers(KEEP) {
        let mut c = connect(s.port);
        assert_eq!(ask(&mut c, "POST /a HTTP/1.1\r\nHost: a\r\nContent-Length: 2\r\n\r\nhi"), ok("/ahi", false), "{}", s.name);
        for body in [&every, &cut] {
            let sized = [format!("POST /b HTTP/1.1\r\nHost: a\r\nContent-Length: {}\r\n\r\n", body.len()).as_bytes(), body].concat();
            let (first, rest) = body.split_at(3);
            let chunk = |part: &[u8]| [format!("{:x}\r\n", part.len()).as_bytes(), part, b"\r\n"].concat();
            let chunked = [b"POST /b HTTP/1.1\r\nHost: a\r\nTransfer-Encoding: chunked\r\n\r\n".to_vec(), chunk(first), chunk(rest), b"0\r\n\r\n".to_vec()].concat();
            let want = [format!("HTTP/1.1 200 OK\r\nX-Content-Type-Options: nosniff\r\nContent-Length: {}\r\n\r\n/b", body.len() + 2).as_bytes(), body].concat();
            for (raw, cut_at) in [(&sized, sized.len()), (&sized, sized.len() - 4), (&chunked, chunked.len())] {
                c.write_all(&raw[..cut_at]).expect("send");
                if cut_at < raw.len() {
                    thread::sleep(Duration::from_millis(100));
                    c.write_all(&raw[cut_at..]).expect("send");
                }
                assert_eq!(read_one_raw(&mut c).as_ref(), Some(&want), "{}", s.name);
            }
        }
    }
}

#[test]
fn answers_with_no_body_and_refused_answers_keep_the_connection() {
    for s in servers(KEEP) {
        let mut c = connect(s.port);
        c.write_all(b"HEAD /head HTTP/1.1\r\nHost: a\r\n\r\n").expect("send");
        // A HEAD's length is the body it does not send: read the head alone.
        let whole = ok("/head", false);
        let want = whole.strip_suffix("/head").expect("a body");
        let mut head = vec![0u8; want.len()];
        c.read_exact(&mut head).expect("the head");
        assert_eq!(String::from_utf8_lossy(&head), want, "{}", s.name);
        assert_eq!(ask(&mut c, &get("/none")), "HTTP/1.1 204 No Content\r\nX-Content-Type-Options: nosniff\r\n\r\n", "{}", s.name);
        assert!(ask(&mut c, &get("/split")).starts_with("HTTP/1.1 500 "), "{}", s.name);
        assert_eq!(ask(&mut c, &get("/after")), ok("/after", false), "{}", s.name);
    }
}

#[test]
fn an_http_1_0_request_closes_its_connection_even_when_it_asks_to_keep_it() {
    for s in servers(KEEP) {
        let mut c = connect(s.port);
        assert_eq!(ask(&mut c, "GET /old HTTP/1.0\r\nConnection: keep-alive\r\n\r\n"), ok("/old", true), "{}", s.name);
        assert_eq!(read_one(&mut c), None, "{}", s.name);
    }
}

#[test]
fn an_idle_connection_is_closed_after_keep_alive_ms_with_nothing_sent() {
    for s in servers(server::HttpServerLimits { keep_alive_ms: 300, ..KEEP }) {
        let mut c = connect(s.port);
        assert_eq!(ask(&mut c, &get("/a")), ok("/a", false), "{}", s.name);
        let answered = Instant::now();
        assert_eq!(read_one(&mut c), None, "{}", s.name);
        let idle = answered.elapsed();
        assert!(idle >= Duration::from_millis(250) && idle < Duration::from_secs(4), "{}: closed after {idle:?}", s.name);
    }
}

#[test]
fn a_later_requests_time_limits_count_from_its_first_byte() {
    let limits = server::HttpServerLimits { request_timeout_ms: 900, header_timeout_ms: 400, ..KEEP };
    for s in servers(limits) {
        let mut c = connect(s.port);
        assert_eq!(ask(&mut c, &get("/a")), ok("/a", false), "{}", s.name);
        // Idle past both limits: neither counts against the next request.
        thread::sleep(Duration::from_millis(1200));
        assert_eq!(ask(&mut c, &get("/b")), ok("/b", false), "{}", s.name);
        // A head that stops is 408, and a body that stops 503; each closes.
        c.write_all(b"GET /c HT").expect("send");
        let late = read_one(&mut c).expect("an answer");
        assert!(late.starts_with("HTTP/1.1 408 ") && late.contains("\r\nConnection: close\r\n"), "{}: {late:?}", s.name);
        assert_eq!(read_one(&mut c), None, "{}", s.name);
        let mut c = connect(s.port);
        assert_eq!(ask(&mut c, &get("/a")), ok("/a", false), "{}", s.name);
        let late = ask(&mut c, "POST /d HTTP/1.1\r\nHost: a\r\nContent-Length: 9\r\n\r\nabc");
        assert!(late.starts_with("HTTP/1.1 503 ") && late.contains("\r\nConnection: close\r\n"), "{}: {late:?}", s.name);
        assert_eq!(read_one(&mut c), None, "{}", s.name);
        assert_eq!(s.ran.load(Ordering::SeqCst), 3, "{}: a cut request reached the handler", s.name);
    }
}

/// A kept connection's reads wait under its idle time until a head turns out
/// to be incomplete. From then on the head's own limit holds, counted from its
/// first byte: neither a second piece nor a trickle starts it again. A request
/// that came in pieces leaves the idle time of the next wait as it was.
#[test]
fn a_head_in_two_pieces_on_a_kept_connection_keeps_every_limit() {
    const HEAD_MS: u64 = 1200;
    const IDLE_MS: u64 = 2500;
    let limits = server::HttpServerLimits { header_timeout_ms: HEAD_MS, keep_alive_ms: IDLE_MS, ..KEEP };
    for s in servers(limits) {
        let mut c = connect(s.port);
        assert_eq!(ask(&mut c, &get("/a")), ok("/a", false), "{}", s.name);
        // In two pieces, and a body in two more: answered, and kept.
        for piece in ["POST /b HT", "TP/1.1\r\nHost: a\r\nContent-Length: 4\r\n\r\n", "ab"] {
            c.write_all(piece.as_bytes()).expect("send");
            thread::sleep(Duration::from_millis(150));
        }
        assert_eq!(ask(&mut c, "cd"), ok("/babcd", false), "{}", s.name);
        // Whole again, after longer than the head may take.
        thread::sleep(Duration::from_millis(HEAD_MS + 300));
        assert_eq!(ask(&mut c, &get("/c")), ok("/c", false), "{}", s.name);

        // A head that trickles is late when its first byte is HEAD_MS old,
        // before the idle time would be and whatever came since.
        let began = Instant::now();
        let mut slow = c.try_clone().expect("the connection again");
        let trickle = thread::spawn(move || {
            for piece in ["GET ", "/d ", "HTTP/1.1\r\n", "Host", ": a", "\r\nX-A: ", "1", "2", "3", "4"] {
                if slow.write_all(piece.as_bytes()).is_err() {
                    return;
                }
                thread::sleep(Duration::from_millis(250));
            }
        });
        let late = read_one(&mut c).expect("an answer");
        let took = began.elapsed();
        assert!(late.starts_with("HTTP/1.1 408 ") && late.contains("\r\nConnection: close\r\n"), "{}: {late:?}", s.name);
        assert!(took >= Duration::from_millis(HEAD_MS - 50) && took < Duration::from_millis(IDLE_MS - 200), "{}: 408 after {took:?}", s.name);
        trickle.join().expect("the trickle");

        // The idle time holds after a request in pieces, and not what is left
        // of that request's 30 s for its body.
        let mut c = connect(s.port);
        assert_eq!(ask(&mut c, &get("/a")), ok("/a", false), "{}", s.name);
        c.write_all(b"POST /e HTTP/1.1\r\nHost: a\r\nContent-Length: 2\r\n\r\nh").expect("send");
        thread::sleep(Duration::from_millis(150));
        assert_eq!(ask(&mut c, "i"), ok("/ehi", false), "{}", s.name);
        let answered = Instant::now();
        assert_eq!(read_one(&mut c), None, "{}", s.name);
        let idle = answered.elapsed();
        assert!(idle >= Duration::from_millis(IDLE_MS - 50) && idle < Duration::from_millis(IDLE_MS + 2500), "{}: closed after {idle:?}", s.name);
        assert_eq!(s.ran.load(Ordering::SeqCst), 5, "{}: a cut request reached the handler", s.name);
    }
}

#[test]
fn a_handler_past_the_request_timeout_is_503_and_closes_a_kept_connection() {
    for s in servers(server::HttpServerLimits { request_timeout_ms: 150, ..KEEP }) {
        let mut c = connect(s.port);
        assert_eq!(ask(&mut c, &get("/a")), ok("/a", false), "{}", s.name);
        let late = ask(&mut c, &get("/nap"));
        assert!(late.starts_with("HTTP/1.1 503 ") && late.contains("\r\nConnection: close\r\n"), "{}: {late:?}", s.name);
        assert_eq!(read_one(&mut c), None, "{}", s.name);
    }
}

#[test]
fn a_refused_request_closes_a_kept_connection() {
    for s in servers(KEEP) {
        let mut c = connect(s.port);
        assert_eq!(ask(&mut c, &get("/a")), ok("/a", false), "{}", s.name);
        let refused = ask(&mut c, "GET /b HTTP/1.1\r\n\r\n");
        assert!(refused.starts_with("HTTP/1.1 400 ") && refused.contains("\r\nConnection: close\r\n"), "{}: {refused:?}", s.name);
        assert_eq!(read_one(&mut c), None, "{}", s.name);
    }
}

/// A request read together with the one before it is not run: that answer says
/// `close`, so the client knows to send it again. One that arrives while the
/// handler runs waits on the connection and is answered next.
#[test]
fn pipelined_requests_are_answered_in_order_or_the_connection_closes_before_them() {
    for s in servers(KEEP) {
        let mut c = connect(s.port);
        assert_eq!(ask(&mut c, &(get("/a") + &get("/b"))), ok("/a", true), "{}", s.name);
        assert_eq!(read_one(&mut c), None, "{}", s.name);
        assert_eq!(s.ran.load(Ordering::SeqCst), 1, "{}: the second request was run and not answered", s.name);

        let mut c = connect(s.port);
        c.write_all(get("/nap").as_bytes()).expect("send");
        thread::sleep(Duration::from_millis(200));
        c.write_all(get("/next").as_bytes()).expect("send");
        assert_eq!(read_one(&mut c).as_deref(), Some(ok("/nap", false).as_str()), "{}", s.name);
        assert_eq!(read_one(&mut c).as_deref(), Some(ok("/next", false).as_str()), "{}", s.name);
    }
}

/// Clients that keep their connection and say nothing hold up no new one, for
/// as many of them as come.
#[test]
fn idle_connections_give_their_place_to_a_new_client() {
    for s in servers(server::HttpServerLimits { max_in_flight: 3, keep_alive_ms: 60_000, ..KEEP }) {
        let mut idle = Vec::new();
        for i in 0..12 {
            let started = Instant::now();
            let mut c = connect(s.port);
            let answer = ask(&mut c, &get("/a"));
            assert!(answer.ends_with("\r\n\r\n/a"), "{}: {answer:?}", s.name);
            assert!(started.elapsed() < Duration::from_secs(4), "{}: client {i} waited {:?} behind idle ones", s.name, started.elapsed());
            idle.push(c);
        }
        // The first one was closed for the others, with nothing sent.
        assert_eq!(read_one(&mut idle[0]), None, "{}", s.name);
    }
}

#[test]
fn with_one_place_no_connection_is_kept() {
    for s in servers(server::HttpServerLimits { max_in_flight: 1, ..KEEP }) {
        for _ in 0..3 {
            let mut c = connect(s.port);
            assert_eq!(ask(&mut c, &get("/a")), ok("/a", true), "{}", s.name);
            assert_eq!(read_one(&mut c), None, "{}", s.name);
        }
    }
}

/// More clients than places, each sending its own bodies: every answer is the
/// sender's own, and a connection that closed under a request never ran it
/// twice for an answer it gave.
#[test]
fn many_clients_on_few_places_each_read_their_own_answers() {
    const CLIENTS: usize = 12;
    const REQUESTS: usize = 150;
    for s in servers(server::HttpServerLimits { max_in_flight: 4, ..KEEP }) {
        let (port, name) = (s.port, s.name);
        let clients: Vec<_> = (0..CLIENTS)
            .map(|id| {
                thread::spawn(move || {
                    let mut open: Option<TcpStream> = None;
                    let mut sent = 0;
                    while sent < REQUESTS {
                        let mut c = open.take().unwrap_or_else(|| connect(port));
                        let body = format!("[{id}:{sent}]");
                        let raw = format!("POST /{id} HTTP/1.1\r\nHost: a\r\nContent-Length: {}\r\n\r\n{body}", body.len());
                        // The server may close an idle connection as this is
                        // sent: no answer then, and it is sent again.
                        let Some(answer) = c.write_all(raw.as_bytes()).ok().and_then(|()| read_one(&mut c)) else { continue };
                        assert!(answer.ends_with(&format!("\r\n\r\n/{id}{body}")), "{name}: {answer:?}");
                        sent += 1;
                        if !answer.contains("\r\nConnection: close\r\n") {
                            open = Some(c);
                        }
                    }
                })
            })
            .collect();
        for c in clients {
            c.join().expect("a client");
        }
        assert_eq!(s.ran.load(Ordering::SeqCst), CLIENTS * REQUESTS, "{name}: a request whose connection closed unanswered was run");
    }
}

/// Requests one after another as fast as the client can send them, on one
/// connection, and on several at once: every answer comes on the connection
/// that asked. A parked connection can be ready before its arm returns, on
/// another worker (#5139); that worker must still serve it, not close it.
#[test]
fn a_kept_connection_answers_request_after_request_without_a_pause() {
    for s in servers(KEEP) {
        let clients: Vec<_> = (0..4)
            .map(|k| {
                let port = s.port;
                thread::spawn(move || {
                    let mut c = connect(port);
                    for i in 0..1500 {
                        let path = format!("/k{k}-{i}");
                        assert_eq!(ask(&mut c, &get(&path)), ok(&path, false), "request {i} of client {k}");
                    }
                })
            })
            .collect();
        for c in clients {
            c.join().unwrap_or_else(|_| panic!("{}: a client's connection was not kept", s.name));
        }
    }
}
