use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use almide_rt_core::http_server_core as server;

const TOKEN: &str = "Authorization: Bearer sesame\r\n";
const LIMITS: server::HttpServerLimits =
    server::HttpServerLimits { handler_reads_body: true, keep_alive_ms: 10_000, max_body_bytes: 100_000, body_timeout_ms: 400, ..server::HTTP_SERVER_DEFAULT_LIMITS };

fn answer(mut conn: server::HttpServerConn, (_, target, body, headers): server::HttpServerRequest) {
    assert!(body.is_empty() || !conn.has_unread_body(), "a body beside an unread one");
    if !headers.iter().any(|(k, _)| k == "Authorization") {
        let _ = server::http_server_write(conn, 401, &[], "token");
        return;
    }
    match conn.receive() {
        None => drop(server::http_server_write(conn, 200, &[], format!("whole {}", body.len()))),
        Some(Err(_)) => drop(server::http_server_refuse(conn)),
        Some(Ok(body)) => {
            let again = conn.receive().expect("a second receive is answered").expect_err("the body is given once");
            assert_eq!(again, server::HTTP_SERVER_RECEIVED_TWICE);
            let said = if target == "/size" { body.len().to_string().into_bytes() } else { body };
            let _ = server::http_server_write(conn, 200, &[], said);
        }
    }
}

fn servers(limits: server::HttpServerLimits) -> [(&'static str, u16); 2] {
    fn start(desk: &Arc<server::HttpServerDesk>) -> bool {
        let Some(seat) = desk.seat() else { return false };
        let desk = desk.clone();
        thread::spawn(move || desk.serve(&seat, &|| start(&desk), &mut answer));
        true
    }
    let (desk, pool) = (server::http_server_bind(0).expect("bind"), server::http_server_bind(0).expect("bind"));
    let ports = [desk.local_addr().expect("address").port(), pool.local_addr().expect("address").port()];
    let desk = Arc::new(server::HttpServerDesk::new(desk, limits));
    start(&desk);
    thread::spawn(move || desk.watch(&|| true));
    thread::spawn(move || {
        let pool = server::http_server_pool(pool, limits);
        while let Some((conn, req)) = pool.next() {
            answer(conn, req);
        }
    });
    [("desk", ports[0]), ("pool", ports[1])]
}

fn connect(port: u16) -> TcpStream {
    let s = TcpStream::connect(("127.0.0.1", port)).expect("connect");
    s.set_read_timeout(Some(Duration::from_secs(8))).expect("a read timeout");
    s
}

fn read_one(s: &mut TcpStream) -> (u16, String, bool) {
    let (mut head, mut byte) = (Vec::new(), [0u8; 1]);
    while !head.ends_with(b"\r\n\r\n") {
        s.read_exact(&mut byte).expect("a whole head");
        head.push(byte[0]);
    }
    let head = String::from_utf8(head).expect("an ASCII head");
    let len = head.split("\r\n").find_map(|l| l.strip_prefix("Content-Length: ")).map_or(0, |n| n.parse().expect("a length"));
    let mut body = vec![0u8; len];
    s.read_exact(&mut body).expect("a whole body");
    (head[9..12].parse().expect("a status"), String::from_utf8(body).expect("text"), head.contains("Connection: close"))
}

fn post(target: &str, headers: &str, body: &str) -> String {
    format!("POST {target} HTTP/1.1\r\nHost: t\r\n{headers}Content-Length: {}\r\n\r\n{body}", body.len())
}

fn ask(port: u16, raw: &str) -> (u16, String, bool) {
    let mut s = connect(port);
    s.write_all(raw.as_bytes()).expect("write");
    read_one(&mut s)
}

#[test]
fn a_head_refused_by_the_handler_is_answered_before_its_body_arrives() {
    for (name, port) in servers(server::HttpServerLimits { body_timeout_ms: 30_000, ..LIMITS }) {
        let started = Instant::now();
        assert_eq!(ask(port, "POST / HTTP/1.1\r\nHost: t\r\nContent-Length: 10\r\n\r\nx"), (401, "token".into(), true), "{name}");
        assert_eq!(ask(port, "POST / HTTP/1.1\r\nHost: t\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nab"), (401, "token".into(), true), "{name}");
        assert_eq!(ask(port, "POST / HTTP/1.1\r\nHost: t\r\nContent-Length: 999999\r\n\r\n"), (401, "token".into(), true), "{name}: 401 comes before 413");
        assert!(started.elapsed() < Duration::from_secs(3), "{name}: the answers waited for bodies ({:?})", started.elapsed());
    }
}

#[test]
fn callers_that_never_finish_their_body_do_not_keep_a_caller_with_the_token_out() {
    for (name, port) in servers(server::HttpServerLimits { max_in_flight: 8, body_timeout_ms: 30_000, ..LIMITS }) {
        let held: Vec<TcpStream> = (0..40)
            .map(|_| {
                let mut s = connect(port);
                s.write_all(b"POST / HTTP/1.1\r\nHost: t\r\nContent-Length: 10\r\n\r\nx").expect("write");
                s
            })
            .collect();
        let started = Instant::now();
        assert_eq!(ask(port, &post("/", TOKEN, "hi")).0, 200, "{name}");
        assert!(started.elapsed() < Duration::from_secs(5), "{name}: answered after {:?}", started.elapsed());
        drop(held);
    }
}

#[test]
fn a_received_body_is_the_one_sent_and_keeps_the_connection() {
    for (name, port) in servers(LIMITS) {
        let mut s = connect(port);
        for (raw, said) in [
            (post("/", TOKEN, "hello"), "hello".to_string()),
            (post("/size", TOKEN, &"x".repeat(100_000)), "100000".to_string()),
            (format!("POST / HTTP/1.1\r\nHost: t\r\n{TOKEN}Transfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n2\r\nde\r\n0\r\n\r\n"), "abcde".to_string()),
            (post("/", TOKEN, ""), "whole 0".to_string()),
            (format!("GET / HTTP/1.1\r\nHost: t\r\n{TOKEN}\r\n"), "whole 0".to_string()),
        ] {
            s.write_all(raw.as_bytes()).expect("write");
            assert_eq!(read_one(&mut s), (200, said, false), "{name}");
        }
        let head = post("/", TOKEN, "hello");
        let (first, rest) = head.split_at(head.len() - 3);
        s.write_all(first.as_bytes()).expect("write");
        thread::sleep(Duration::from_millis(150));
        s.write_all(rest.as_bytes()).expect("write");
        assert_eq!(read_one(&mut s), (200, "hello".into(), false), "{name}: a body in two pieces");
        s.write_all(post("/", TOKEN, "hello").repeat(2).as_bytes()).expect("write");
        assert_eq!(read_one(&mut s), (200, "hello".into(), true), "{name}: bytes of a further request close the connection");
    }
}

#[test]
fn a_body_that_cannot_be_received_is_the_servers_own_refusal() {
    for (name, port) in servers(LIMITS) {
        let long = format!("POST / HTTP/1.1\r\nHost: t\r\n{TOKEN}Content-Length: 100001\r\n\r\n");
        assert_eq!(ask(port, &long), (413, "Content Too Large".into(), true), "{name}");
        let chunked = format!("POST / HTTP/1.1\r\nHost: t\r\n{TOKEN}Transfer-Encoding: chunked\r\n\r\nzz\r\n");
        assert_eq!(ask(port, &chunked).0, 400, "{name}");
        let started = Instant::now();
        let late = format!("POST / HTTP/1.1\r\nHost: t\r\n{TOKEN}Content-Length: 9\r\n\r\nx");
        assert_eq!(ask(port, &late), (408, "Request Timeout".into(), true), "{name}");
        let took = started.elapsed();
        assert!(took >= Duration::from_millis(400) && took < Duration::from_secs(4), "{name}: 408 after {took:?}");
    }
}

#[test]
fn a_body_read_before_the_handler_is_408_at_body_timeout_ms() {
    for (name, port) in servers(server::HttpServerLimits { handler_reads_body: false, ..LIMITS }) {
        let started = Instant::now();
        assert_eq!(ask(port, "POST / HTTP/1.1\r\nHost: t\r\nContent-Length: 9\r\n\r\nx").0, 408, "{name}");
        assert!(started.elapsed() < Duration::from_secs(4), "{name}: {:?}", started.elapsed());
        assert_eq!(ask(port, &post("/", TOKEN, "hi")), (200, "whole 2".into(), false), "{name}");
    }
}
