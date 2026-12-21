use crate::host_serve::{self, ServeState, OP_SERVE_BIND, OP_SERVE_NEXT, OP_SERVE_REPLY};
use crate::http_call_host::{by_id, open, HttpCalls};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

fn cell(s: &str) -> String {
    format!("{}\n{}", s.chars().count(), s)
}

fn start_frame(method: &str, body: &str, total: &str, idle: &str, headers: &[(&str, &str)]) -> Vec<u8> {
    let mut f = [method, body, total, idle].iter().map(|s| cell(s)).collect::<String>();
    for (k, v) in headers {
        f.push_str(&cell(k));
        f.push_str(&cell(v));
    }
    f.into_bytes()
}

fn status(ret: i64) -> i64 {
    ret >> 32
}

fn len(ret: i64) -> usize {
    (ret & 0xFFFF_FFFF) as usize
}

fn text(r: (i64, Vec<u8>)) -> (i64, String) {
    assert_eq!(len(r.0), r.1.len(), "the len half matches the payload");
    (status(r.0), String::from_utf8(r.1).expect("the payload is UTF-8"))
}

fn unframe(mut b: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    while !b.is_empty() {
        let n = u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize;
        out.push(String::from_utf8(b[4..4 + n].to_vec()).expect("a frame holds UTF-8"));
        b = &b[4 + n..];
    }
    out
}

fn loopback() -> (TcpListener, String) {
    let l = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    let url = format!("http://127.0.0.1:{}/", l.local_addr().expect("a bound listener has an address").port());
    (l, url)
}

fn accept(l: &TcpListener) -> TcpStream {
    l.accept().expect("the client connects").0
}

fn skip_head(s: &TcpStream) {
    let mut r = BufReader::new(s.try_clone().expect("clone the peer stream"));
    loop {
        let mut line = String::new();
        if r.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
            break;
        }
    }
}

fn join<T>(h: thread::JoinHandle<T>) -> T {
    h.join().expect("the peer thread finished")
}

fn peer(pieces: Vec<&'static [u8]>) -> (String, thread::JoinHandle<()>) {
    let (l, url) = loopback();
    let h = thread::spawn(move || {
        let mut s = accept(&l);
        skip_head(&s);
        for p in pieces {
            let _ = s.write_all(p);
            let _ = s.flush();
            thread::sleep(Duration::from_millis(30));
        }
    });
    (url, h)
}

#[test]
fn a_malformed_start_frame_is_answered_as_an_error() {
    let calls = Mutex::new(HttpCalls::default());
    let url = "http://127.0.0.1:1/";
    for (frame, want) in [
        (b"GET".to_vec(), "malformed http call frame (missing length)"),
        (b"x\nGET".to_vec(), "malformed http call frame (bad length)"),
        (b"9\nGET".to_vec(), "malformed http call frame (short cell)"),
        (start_frame("GET", "", "soon", "0", &[]), "malformed http call frame (bad limit)"),
        (start_frame("GET", "", "0", "never", &[]), "malformed http call frame (bad limit)"),
        ([start_frame("GET", "", "0", "0", &[]), cell("k").into_bytes()].concat(), "malformed http call frame (missing length)"),
    ] {
        assert_eq!(text(open(&calls, url, &frame)), (1, want.to_string()));
    }
    let (st, m) = text(open(&calls, url, &start_frame("GET", "", "-1", "0", &[])));
    assert_eq!(st, 1);
    assert!(m.starts_with("invalid limits:"), "{m}");
}

#[test]
fn unknown_ids_and_ops_are_errors_and_drop_is_idempotent() {
    let calls = Mutex::new(HttpCalls::default());
    assert_eq!(text(by_id(&calls, 54, 7)), (1, "unknown http call 7".to_string()));
    assert_eq!(by_id(&calls, 59, 7), (0, Vec::new()), "dropping an unknown id is a no-op");
    let (url, h) = peer(vec![b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok"]);
    let (ret, _) = open(&calls, &url, &start_frame("GET", "", "0", "0", &[]));
    assert_eq!(status(ret), 0);
    let id = len(ret) as u32;
    assert_eq!(text(by_id(&calls, 99, id)), (1, "unknown http call op 99".to_string()));
    let _ = by_id(&calls, 55, id);
    assert_eq!(by_id(&calls, 59, id), (0, Vec::new()));
    assert_eq!(status(by_id(&calls, 54, id).0), 1, "gone after drop");
    join(h);
}

#[test]
fn a_call_answers_state_wait_read_and_step() {
    let calls = Mutex::new(HttpCalls::default());
    let (url, h) = peer(vec![b"HTTP/1.1 200 OK\r\nX-A: 1\r\nX-A: 2\r\nContent-Length: 5\r\n\r\nh\xC3\xA9", b"ll"]);
    let frame = start_frame("POST", "payload", "5000", "0", &[("X-Req", "é")]);
    let (ret, _) = open(&calls, &url, &frame);
    assert_eq!(status(ret), 0);
    let id = len(ret) as u32;
    let (st, payload) = by_id(&calls, 55, id);
    assert_eq!(status(st), 0);
    let items = unframe(&payload);
    assert_eq!(items[..2], ["200".to_string(), "héll".to_string()]);
    assert_eq!(items[2..].iter().filter(|s| *s == "x-a").count(), 2);
    assert_eq!(text(by_id(&calls, 54, id)), (0, "1".to_string()));
    assert_eq!(text(by_id(&calls, 56, id)), (0, "héll".to_string()));
    assert_eq!(text(by_id(&calls, 58, id)), (0, "o0\n".to_string()));
    assert_eq!(text(by_id(&calls, 57, id)), (0, String::new()));
    join(h);
}

#[test]
fn a_running_call_steps_c_then_ends_x_on_cancel() {
    let calls = Mutex::new(HttpCalls::default());
    let (l, url) = loopback();
    let (tx, rx) = std::sync::mpsc::channel::<()>();
    let h = thread::spawn(move || {
        let mut s = accept(&l);
        skip_head(&s);
        let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 50\r\n\r\npart");
        let _ = rx.recv_timeout(Duration::from_secs(10));
    });
    let (ret, _) = open(&calls, &url, &start_frame("GET", "", "0", "0", &[]));
    let id = len(ret) as u32;
    assert_eq!(text(by_id(&calls, 58, id)), (0, "c4\npart".to_string()));
    assert_eq!(text(by_id(&calls, 54, id)), (0, "0".to_string()));
    let _ = by_id(&calls, 57, id);
    assert_eq!(text(by_id(&calls, 58, id)), (0, "x0\nrequest cancelled".to_string()));
    assert_eq!(text(by_id(&calls, 55, id)), (1, "request cancelled".to_string()));
    let _ = tx.send(());
    join(h);
}

#[test]
fn a_live_call_is_cancelled_when_the_table_drops() {
    let calls = Mutex::new(HttpCalls::default());
    let (l, url) = loopback();
    let h = thread::spawn(move || {
        let mut s = accept(&l);
        let mut buf = Vec::new();
        let _ = s.read_to_end(&mut buf);
    });
    let (ret, _) = open(&calls, &url, &start_frame("GET", "", "0", "0", &[]));
    assert_eq!(status(ret), 0);
    thread::sleep(Duration::from_millis(50));
    drop(calls);
    join(h);
}

fn frames(items: &[String]) -> Vec<u8> {
    let mut b = Vec::new();
    for s in items {
        b.extend_from_slice(&(s.len() as u32).to_le_bytes());
        b.extend_from_slice(s.as_bytes());
    }
    b
}

type Cells = (String, String, Vec<(String, String)>);

fn parse_cells(a: &str) -> Result<Cells, String> {
    let mut parts: Vec<String> = Vec::new();
    let mut rest = a;
    while !rest.is_empty() {
        let nl = rest.find('\n').ok_or("bad cells")?;
        let n: usize = rest[..nl].parse().map_err(|_| "bad cells")?;
        let tail = &rest[nl + 1..];
        let end = tail.char_indices().nth(n).map(|(i, _)| i).unwrap_or(tail.len());
        parts.push(tail[..end].to_string());
        rest = &tail[end..];
    }
    if parts.len() < 2 {
        return Err("bad cells".to_string());
    }
    let pairs = parts[2..].chunks(2).map(|c| (c[0].clone(), c.get(1).cloned().unwrap_or_default())).collect();
    Ok((parts[0].clone(), parts[1].clone(), pairs))
}

fn serve(st: &Mutex<ServeState>, op: i32, a: &str) -> (i64, Vec<u8>) {
    serve_with_body(st, op, a, &[])
}

fn serve_with_body(st: &Mutex<ServeState>, op: i32, a: &str, body: &[u8]) -> (i64, Vec<u8>) {
    host_serve::dispatch(st, None, op, a, body, frames, parse_cells)
}

#[test]
fn serve_ops_refuse_out_of_order_calls_and_a_bad_port() {
    let st = Mutex::new(ServeState::default());
    assert_eq!(text(serve(&st, OP_SERVE_NEXT, "")), (1, "http.serve: no listener bound".to_string()));
    assert_eq!(text(serve(&st, OP_SERVE_REPLY, "")), (1, "http.serve: no request pending".to_string()));
    let (s, m) = text(serve(&st, OP_SERVE_BIND, "99999"));
    assert_eq!(s, 1);
    assert!(m.starts_with("bind failed: "), "{m}");
}

fn bound(a: &str) -> (i64, usize, u64, usize, &str) {
    let (port, limits, host) = host_serve::bind_operand(a);
    (port, limits.max_in_flight, limits.request_timeout_ms, limits.max_body_bytes, host)
}

#[test]
fn the_bind_operand_is_a_port_alone_or_a_port_six_limits_and_a_host() {
    let default = (64, 30_000, 1 << 20, "0.0.0.0");
    for (a, port) in [("8080", 8080), (" 8080 ", 8080), ("8080\n", 8080), ("", 0), ("x", 0), ("99999", 99999)] {
        assert_eq!(bound(a), (port, default.0, default.1, default.2, default.3), "{a:?}");
    }
    assert_eq!(bound("8080 2 500 16 300 true 0 127.0.0.1"), (8080, 2, 500, 16, "127.0.0.1"));
    assert_eq!(bound("8080 0 -5 -1 -1 false -1 ::1"), (8080, 1, 1, 0, "::1"));
    assert_eq!(bound("8080 2 500 16 300 false 0 a b "), (8080, 2, 500, 16, "a b "));
    assert_eq!(bound("8080 2 500 16 300 false 0 "), (8080, 2, 500, 16, ""));
    for a in ["8080 2 500", "8080 2 x 16 300 false 0 127.0.0.1", " 8080 2 500 16 300 false 0 127.0.0.1"] {
        assert_eq!(bound(a), (0, default.0, default.1, default.2, default.3), "{a:?}");
    }
}

#[test]
fn the_bind_operand_carries_the_bodys_limits_and_the_stops() {
    let own = |a: &str| {
        let (_, limits, _) = host_serve::bind_operand(a);
        (limits.body_timeout_ms, limits.handler_reads_body, limits.stop_timeout_ms)
    };
    assert_eq!(own("8080 2 500 16 300 true 0 127.0.0.1"), (300, true, 0));
    assert_eq!(own("8080 2 500 16 -1 false -7 ::1"), (1, false, 0));
    assert_eq!(own("8080"), (30_000, false, 30_000));
}

#[test]
fn the_keep_operand_is_for_the_next_bind_alone() {
    let st = Mutex::new(ServeState::default());
    assert_eq!(text(serve(&st, OP_SERVE_BIND, "keep 5000")), (0, String::new()));
    assert_eq!(text(serve(&st, OP_SERVE_NEXT, "")), (1, "http.serve: no listener bound".to_string()));
    assert_eq!(st.lock().expect("state").keep_alive_ms, 5000);
    assert_eq!(text(serve(&st, OP_SERVE_BIND, "99999")).0, 1);
    assert_eq!(st.lock().expect("state").keep_alive_ms, 0);
}

fn put_then_get(port: u16) -> std::io::Result<Vec<u8>> {
    let mut s = TcpStream::connect(("127.0.0.1", port))?;
    s.write_all(b"PUT /x HTTP/1.1\r\nHost: a\r\nX-K: v\r\nContent-Length: 2\r\n\r\nhi")?;
    let mut resp = Vec::new();
    s.read_to_end(&mut resp)?;
    let mut s2 = TcpStream::connect(("127.0.0.1", port))?;
    s2.write_all(b"GET / HTTP/1.1\r\nHost: a\r\n\r\n")?;
    Ok(resp)
}

#[test]
fn serve_ops_bind_take_a_request_and_reply() {
    let port = loopback().0.local_addr().expect("a bound listener has an address").port();
    let st = Mutex::new(ServeState::default());
    assert_eq!(serve(&st, OP_SERVE_BIND, &format!(" {port} ")), (0, Vec::new()));
    let client = thread::spawn(move || put_then_get(port).expect("the client exchange"));
    let (ret, payload) = serve(&st, OP_SERVE_NEXT, "");
    assert_eq!(status(ret), 0);
    assert_eq!(unframe(&payload), ["PUT", "/x", "hi", "Host", "a", "X-K", "v", "Content-Length", "2"]);
    let reply = [cell("201"), cell(""), cell("X-R"), cell("1")].concat();
    assert_eq!(serve_with_body(&st, OP_SERVE_REPLY, &reply, b"m\xffde"), (0, Vec::new()));
    assert_eq!(join(client), b"HTTP/1.1 201 Created\r\nX-R: 1\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\nContent-Length: 4\r\n\r\nm\xffde");
    let (ret, _) = serve(&st, OP_SERVE_NEXT, "");
    assert_eq!(status(ret), 0);
    assert_eq!(text(serve(&st, OP_SERVE_REPLY, "nonsense")), (1, "bad cells".to_string()));
}
