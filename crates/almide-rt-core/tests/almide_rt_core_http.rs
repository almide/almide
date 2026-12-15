use almide_rt_core::http_client_core as client;
use almide_rt_core::http_server_core as server;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

fn port_of(l: &TcpListener) -> u16 {
    l.local_addr().expect("a bound listener has an address").port()
}

fn join<T>(h: thread::JoinHandle<T>) -> T {
    h.join().expect("the peer thread finished")
}

fn wait_err(sh: &client::AlmideHttpCallShared) -> String {
    client::http_call_wait(sh).expect_err("the call fails")
}

fn text(bytes: Vec<u8>) -> String {
    String::from_utf8(bytes).expect("the response bytes are UTF-8")
}

fn peer(reply: impl FnOnce(TcpStream) + Send + 'static) -> (String, thread::JoinHandle<()>) {
    let l = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    let url = format!("http://127.0.0.1:{}/path?q=1", port_of(&l));
    let h = thread::spawn(move || {
        let (s, _) = l.accept().expect("accept");
        let mut r = BufReader::new(s.try_clone().expect("clone"));
        loop {
            let mut line = String::new();
            if r.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                break;
            }
        }
        reply(s);
    });
    (url, h)
}

fn pieces_peer(pieces: Vec<Vec<u8>>) -> (String, thread::JoinHandle<()>) {
    peer(move |mut s| {
        for p in pieces {
            let _ = s.write_all(&p);
            let _ = s.flush();
            thread::sleep(Duration::from_millis(30));
        }
    })
}

fn silent_peer() -> (String, mpsc::Sender<()>, thread::JoinHandle<()>) {
    let (tx, rx) = mpsc::channel::<()>();
    let (url, h) = peer(move |_s| {
        let _ = rx.recv_timeout(Duration::from_secs(10));
    });
    (url, tx, h)
}

fn start(url: &str, total_ms: i64, idle_ms: i64) -> std::sync::Arc<client::AlmideHttpCallShared> {
    let headers = vec![("X-Test".to_string(), "1".to_string())];
    client::http_call_spawn("GET", url, "", headers, total_ms, idle_ms).expect("call starts")
}

fn stream_all(sh: &client::AlmideHttpCallShared) -> (String, Result<(), String>) {
    let mut text = String::new();
    loop {
        let (piece, ended) = client::http_call_stream_step(sh);
        text.push_str(&piece);
        if let Some(o) = ended {
            return (text, o);
        }
    }
}

#[test]
fn utf8_tail_holds_back_only_an_unfinished_sequence() {
    assert_eq!(client::http_stream_incomplete_utf8_tail(b""), 0);
    assert_eq!(client::http_stream_incomplete_utf8_tail(b"abc"), 0);
    let e_acute = "é".as_bytes();
    let euro = "€".as_bytes();
    let clef = "𝄞".as_bytes();
    assert_eq!(client::http_stream_incomplete_utf8_tail(e_acute), 0);
    assert_eq!(client::http_stream_incomplete_utf8_tail(&e_acute[..1]), 1);
    assert_eq!(client::http_stream_incomplete_utf8_tail(euro), 0);
    assert_eq!(client::http_stream_incomplete_utf8_tail(&euro[..2]), 2);
    assert_eq!(client::http_stream_incomplete_utf8_tail(clef), 0);
    assert_eq!(client::http_stream_incomplete_utf8_tail(&clef[..3]), 3);
    assert_eq!(client::http_stream_incomplete_utf8_tail(&clef[..1]), 1);
    assert_eq!(client::http_stream_incomplete_utf8_tail(&[0x80, 0x80, 0x80, 0x80]), 0);
    assert_eq!(client::http_stream_incomplete_utf8_tail(&[b'a', 0xF8]), 0);
}

#[test]
fn start_refuses_negative_limits_before_any_thread() {
    let e = client::http_call_spawn("GET", "http://127.0.0.1:1/", "", vec![], -1, 0).err().expect("start refuses");
    assert_eq!(e, "invalid limits: total_ms and idle_ms must be >= 0 (0 = no limit), got total_ms -1 idle_ms 0");
    let e = client::http_call_spawn("GET", "http://127.0.0.1:1/", "", vec![], 0, -5).err().expect("start refuses");
    assert!(e.contains("got total_ms 0 idle_ms -5"), "{e}");
}

#[test]
fn a_refused_connection_is_a_connection_error() {
    let port = port_of(&TcpListener::bind("127.0.0.1:0").expect("bind loopback"));
    let want = format!("could not connect to \"http://127.0.0.1:{port}/\" (connection refused or unreachable)");
    let sh = start(&format!("http://127.0.0.1:{port}/"), 0, 0);
    let e = wait_err(&sh);
    assert_eq!(e, want);
    let sh = start(&format!("http://127.0.0.1:{port}/"), 5_000, 0);
    let e = wait_err(&sh);
    assert_eq!(e, want);
}

#[test]
fn a_content_length_response_is_answered_whole() {
    let (url, h) = pieces_peer(vec![
        b"HTTP/1.1 201 Created\r\nX-A: 1\r\nX-A: 2\r\nbad header line\r\nContent-Length: 11\r\n\r\nhello".to_vec(),
        b" world".to_vec(),
    ]);
    let sh = start(&url, 0, 0);
    let (status, headers, body) = client::http_call_wait(&sh).expect("answered");
    assert_eq!(status, 201);
    assert_eq!(body, b"hello world");
    let a: Vec<&str> = headers.iter().filter(|(k, _)| k == "x-a").map(|(_, v)| v.as_str()).collect();
    assert_eq!(a, ["1", "2"], "wire order, repeats kept, names lowercased (C-455)");
    assert!(matches!(client::http_call_poll(&sh), Some(Ok((201, _, _)))));
    assert_eq!(client::http_call_read_new(&sh), "hello world");
    assert_eq!(client::http_call_read_new(&sh), "");
    sh.cancel();
    assert!(client::http_call_wait(&sh).is_ok());
    join(h);
}

#[test]
fn a_chunked_response_decodes_across_split_reads() {
    let (url, h) = pieces_peer(vec![
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: Chunked\r\n\r\n5;ext=1\r\nhel".to_vec(),
        b"lo\r".to_vec(),
        b"\n6\r\n world\r\n".to_vec(),
        b"0\r\n\r\n".to_vec(),
    ]);
    let sh = start(&url, 0, 0);
    let (status, _, body) = client::http_call_wait(&sh).expect("answered");
    assert_eq!((status, body.as_slice()), (200, &b"hello world"[..]));
    join(h);
}

#[test]
fn a_chunk_size_line_split_mid_line_waits_for_the_rest() {
    let (url, h) = pieces_peer(vec![
        b"HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n\r\n".to_vec(),
        b"3".to_vec(),
        b"\r\nabc\r\n0\r\n\r\n".to_vec(),
    ]);
    let sh = start(&url, 0, 0);
    assert_eq!(client::http_call_wait(&sh).expect("answered").2, b"abc");
    join(h);
}

#[test]
fn the_buffered_client_refuses_an_incomplete_response_as_the_call_client_does() {
    let cases: [&[u8]; 5] = [
        b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\nabc",
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhel",
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n",
        b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n",
        b"just some text with no head",
    ];
    for raw in cases {
        let (url, h) = pieces_peer(vec![raw.to_vec()]);
        let got = client::request("GET", &url, "", &[]);
        join(h);
        assert_eq!(got, Err(format!("malformed or incomplete response from \"{url}\"")), "{:?}", String::from_utf8_lossy(raw));
        let (url, h) = pieces_peer(vec![raw.to_vec()]);
        let sh = start(&url, 0, 0);
        assert!(client::http_call_wait(&sh).is_err(), "the call client answered {:?}", String::from_utf8_lossy(raw));
        join(h);
    }
    for (raw, want) in [
        (&b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\nabcdef"[..], "abc"),
        (&b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n0\r\n\r\n"[..], "hello"),
        (&b"HTTP/1.1 200 OK\r\n\r\nuntil close"[..], "until close"),
        (&b"HTTP/1.1 204 No Content\r\nContent-Length: 9\r\n\r\n"[..], ""),
    ] {
        let (url, h) = pieces_peer(vec![raw.to_vec()]);
        assert_eq!(client::request("GET", &url, "", &[]).as_deref(), Ok(want));
        join(h);
    }
}

#[test]
fn a_malformed_request_line_or_host_is_400() {
    for head in [
        &b"GET  /x HTTP/1.1\r\nHost: a\r\n\r\n"[..],
        &b"GET /x HTTP/1.1 extra\r\nHost: a\r\n\r\n"[..],
        &b"GET\t/x HTTP/1.1\r\nHost: a\r\n\r\n"[..],
        &b"G(T /x HTTP/1.1\r\nHost: a\r\n\r\n"[..],
        &b"GET /x HTTP/9.9\r\nHost: a\r\n\r\n"[..],
        &b"GET /x\r\nHost: a\r\n\r\n"[..],
        &b"GET /a\x00b HTTP/1.1\r\nHost: a\r\n\r\n"[..],
        &b"OPTIONS * HTTP/1.1\r\nHost: a\r\n\r\n"[..],
        &b"CONNECT 127.0.0.1:22 HTTP/1.1\r\nHost: a\r\n\r\n"[..],
        &b"GET /x HTTP/1.1\r\n\r\n"[..],
        &b"GET /x HTTP/1.1\r\nHost: a\r\nHost: b\r\n\r\n"[..],
        &b"GET /x HTTP/1.1\r\nHost : a\r\n\r\n"[..],
        &b"GET /x HTTP/1.1\nHost: a\n\n"[..],
        &b"GET /x HTTP/1.1\r\nHost: a\rX: 1\r\n\r\n"[..],
    ] {
        let resp = exchange(head, false, server::HTTP_SERVER_DEFAULT_LIMITS, |_, r| panic!("the handler saw {r:?}"));
        assert_eq!(status_line(&resp), "HTTP/1.1 400 Bad Request", "{:?}", String::from_utf8_lossy(head));
    }
    for (head, want) in [
        (&b"GET http://evil.example/p?q=1 HTTP/1.1\r\nHost: a\r\n\r\n"[..], "/p?q=1"),
        (&b"GET HTTPS://evil.example HTTP/1.1\r\nHost: a\r\n\r\n"[..], "/"),
        (&b"GET http://evil.example?x HTTP/1.1\r\nHost: a\r\n\r\n"[..], "/?x"),
        (&b"GET /x HTTP/1.0\r\n\r\n"[..], "/x"),
    ] {
        let resp = exchange(head, false, server::HTTP_SERVER_DEFAULT_LIMITS, |conn, (_, path, _, _)| {
            server::http_server_write(conn, 200, &[], &path).expect("written")
        });
        assert!(resp.ends_with(&format!("\r\n\r\n{want}")), "{resp:?}");
    }
}

#[test]
fn the_response_always_carries_nosniff() {
    let plain = String::from_utf8(server::http_server_response_bytes(200, &[("X-A".into(), "1".into())], "x")).expect("utf8");
    assert_eq!(plain, "HTTP/1.1 200 OK\r\nX-A: 1\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\nContent-Length: 1\r\n\r\nx");
    for own in ["other", "", "nosniff"] {
        let out = String::from_utf8(server::http_server_response_bytes(
            200,
            &[("Content-Type".into(), "text/javascript".into()), ("x-content-type-options".into(), own.into())],
            "",
        ))
        .expect("utf8");
        assert_eq!(out, "HTTP/1.1 200 OK\r\nContent-Type: text/javascript\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\nContent-Length: 0\r\n\r\n", "{own:?}");
    }
}

#[test]
fn the_client_url_splitter_follows_url_parse_where_a_browser_could_disagree() {
    for bad in [
        "http://allowed.example\\@127.0.0.1:9/x",
        "http://a.example/x\u{1}y",
        "http://127.1/",
        "http://0x7f.0.0.1/",
        "http://2130706433/",
        "http://0177.0.0.1/",
        "http://256.0.0.1/",
        "http://1.2.3.4.5/",
    ] {
        assert!(client::http_parse_url(bad).is_err(), "{bad:?} was accepted");
    }
    let u = client::http_parse_url(" \thttp://Good.example/a/%2e%2e/b/./c?q=/../x\n").expect("parses");
    assert_eq!((u.host.as_str(), u.target.as_str()), ("good.example", "/b/c?q=/../x"));
    let u = client::http_parse_url("http://127.0.0.1:8/a/..").expect("parses");
    assert_eq!((u.host.as_str(), u.target.as_str()), ("127.0.0.1", "/"));
}

#[test]
fn the_buffered_client_caps_the_response_head() {
    let mut head = b"HTTP/1.1 200 OK\r\n".to_vec();
    while head.len() <= (1 << 20) + 64 {
        head.extend_from_slice(b"x: y\r\n");
    }
    head.extend_from_slice(b"Content-Length: 0\r\n\r\n");
    let (url, h) = pieces_peer(vec![head]);
    let got = client::request("GET", &url, "", &[]);
    join(h);
    assert_eq!(got, Err(format!("malformed or incomplete response from \"{url}\"")));
}

#[test]
fn a_body_framed_by_the_close_ends_with_the_close() {
    let (url, h) = pieces_peer(vec![b"HTTP/1.1 200 OK\r\n\r\nuntil".to_vec(), b" close".to_vec()]);
    let sh = start(&url, 0, 0);
    assert_eq!(client::http_call_wait(&sh).expect("answered").2, b"until close");
    join(h);
}

#[test]
fn a_close_before_the_head_is_an_error() {
    let (url, h) = pieces_peer(vec![b"HTTP/1.1 200 OK\r\nX-Partial".to_vec()]);
    let sh = start(&url, 0, 0);
    assert_eq!(wait_err(&sh), format!("malformed or incomplete response from \"{url}\""));
    join(h);
}

struct Interrupting {
    pieces: std::collections::VecDeque<Vec<u8>>,
    interrupt_next: bool,
}

impl Interrupting {
    fn new(pieces: &[&[u8]]) -> Self {
        Interrupting { pieces: pieces.iter().map(|p| p.to_vec()).collect(), interrupt_next: true }
    }
}

impl Read for Interrupting {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.interrupt_next && !self.pieces.is_empty() {
            self.interrupt_next = false;
            return Err(std::io::Error::from(std::io::ErrorKind::Interrupted));
        }
        self.interrupt_next = true;
        let Some(mut p) = self.pieces.pop_front() else { return Ok(0) };
        let n = p.len().min(buf.len());
        buf[..n].copy_from_slice(&p[..n]);
        if n < p.len() {
            self.pieces.push_front(p.split_off(n));
        }
        Ok(n)
    }
}

impl Write for Interrupting {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

const INTERRUPTED_PIECES: [&[u8]; 3] = [b"HTTP/1.1 404 Not Found\r\nContent-Le", b"ngth: 4\r\n\r\ns4", b"04"];

#[test]
fn an_interrupted_read_is_retried_by_the_buffered_client() {
    let url = "http://127.0.0.1:1/status/404";
    let got = client::read_response_tolerant(&mut Interrupting::new(&INTERRUPTED_PIECES), url, None, false).expect("answered");
    assert_eq!(got, INTERRUPTED_PIECES.concat());
    let raw = client::http_exchange_raw(&mut Interrupting::new(&INTERRUPTED_PIECES), url, b"GET / HTTP/1.1\r\nHost: a\r\n\r\n", false).expect("answered");
    assert_eq!(raw, INTERRUPTED_PIECES.concat());
}

struct EndsWithoutCloseNotify {
    head: Option<Vec<u8>>,
}

impl Read for EndsWithoutCloseNotify {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self.head.take() {
            Some(h) => {
                buf[..h.len()].copy_from_slice(&h);
                Ok(h.len())
            }
            None => Err(std::io::Error::from(std::io::ErrorKind::UnexpectedEof)),
        }
    }
}

const SIZED_HEAD: &[u8] = b"HTTP/1.1 404 Not Found\r\nContent-Type: application/json\r\nContent-Length: 81\r\n\r\n";

#[test]
fn a_head_answer_is_whole_at_its_head_when_the_peer_ends_without_close_notify() {
    let url = "https://127.0.0.1:1/v2/r/blobs/sha256:0";
    let got = client::read_response_tolerant(&mut EndsWithoutCloseNotify { head: Some(SIZED_HEAD.to_vec()) }, url, None, true).expect("answered");
    assert_eq!(got, SIZED_HEAD);
    let (status, _, body) = client::http_parse_response(&got, true).expect("parsed");
    assert_eq!((status, body), (404, vec![]));
    let get = client::read_response_tolerant(&mut EndsWithoutCloseNotify { head: Some(SIZED_HEAD.to_vec()) }, url, None, false);
    assert_eq!(get, Err(format!("malformed or incomplete response from \"{url}\"")));
    let no_content = b"HTTP/1.1 204 No Content\r\nContent-Length: 5\r\n\r\n".to_vec();
    assert!(client::read_response_tolerant(&mut EndsWithoutCloseNotify { head: Some(no_content) }, url, None, false).is_ok());
}

#[test]
fn the_call_client_ends_a_head_answer_at_its_head() {
    let (tx, rx) = mpsc::channel::<()>();
    let (url, h) = peer(move |mut s| {
        let _ = s.write_all(SIZED_HEAD);
        let _ = s.flush();
        let _ = rx.recv_timeout(Duration::from_secs(10));
    });
    let sh = client::http_call_spawn("HEAD", &url, "", vec![], 5000, 0).expect("call starts");
    let (status, _, body) = client::http_call_wait(&sh).expect("answered");
    assert_eq!((status, body), (404, vec![]));
    let _ = tx.send(());
    join(h);
}

#[cfg(target_os = "linux")]
const SIGNALLED_CALL_URL: &str = "ALMIDE_TEST_SIGNALLED_CALL_URL";

#[cfg(target_os = "linux")]
#[test]
fn a_signal_during_a_timed_read_does_not_end_the_call() {
    for _ in 0..20 {
        let (url, h) = peer(|mut s| {
            thread::sleep(Duration::from_millis(300));
            let _ = s.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 4\r\n\r\ns404");
        });
        let out = std::process::Command::new(std::env::current_exe().expect("the test binary"))
            .args(["--exact", "signalled_call_child", "--test-threads=1", "--nocapture"])
            .env(SIGNALLED_CALL_URL, &url)
            .output()
            .expect("the child runs");
        let text = String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{text}");
        assert!(text.contains("answered 404 s404"), "{text}");
        join(h);
    }
}

#[cfg(target_os = "linux")]
#[test]
fn signalled_call_child() {
    let Ok(url) = std::env::var(SIGNALLED_CALL_URL) else { return };
    let sh = start(&url, 0, 30_000);
    while client::http_call_poll(&sh).is_none() {
        let _ = std::process::Command::new("/no/such/command").current_dir(".").output();
    }
    let (status, _, body) = client::http_call_wait(&sh).expect("answered");
    println!("answered {status} {}", String::from_utf8_lossy(&body));
}

#[test]
fn the_stream_step_splits_only_between_characters() {
    let body = "añb€c";
    let bytes = body.as_bytes();
    let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", bytes.len());
    let mut first = head.into_bytes();
    first.extend_from_slice(&bytes[..2]);
    let (url, h) = pieces_peer(vec![first, bytes[2..5].to_vec(), bytes[5..].to_vec()]);
    let sh = start(&url, 0, 0);
    let (text, outcome) = stream_all(&sh);
    assert_eq!(text, body);
    assert_eq!(outcome, Ok(()));
    join(h);
}

#[test]
fn a_non_2xx_stream_is_refused_with_its_body_quoted() {
    let (url, h) = pieces_peer(vec![b"HTTP/1.1 404 Not Found\r\nContent-Length: 7\r\n\r\nmissing".to_vec()]);
    let sh = start(&url, 0, 0);
    let (text, outcome) = client::http_call_stream_step(&sh);
    assert_eq!(text, "");
    assert_eq!(outcome, Some(Err("HTTP 404: missing".to_string())));
    join(h);
}

#[test]
fn an_idle_peer_trips_idle_ms() {
    let (url, tx, h) = silent_peer();
    let sh = start(&url, 0, 150);
    assert_eq!(wait_err(&sh), "request timeout: idle_ms 150 exceeded");
    let _ = tx.send(());
    join(h);
}

#[test]
fn a_silent_peer_trips_total_ms() {
    let (url, tx, h) = silent_peer();
    let sh = start(&url, 200, 0);
    assert_eq!(wait_err(&sh), "request timeout: total_ms 200 exceeded");
    let _ = tx.send(());
    join(h);
    let (url, tx, h) = silent_peer();
    let sh = start(&url, 150, 5_000);
    assert_eq!(wait_err(&sh), "request timeout: total_ms 150 exceeded");
    let _ = tx.send(());
    join(h);
}

#[test]
fn the_wall_clock_is_checked_from_the_callers_side() {
    let (url, tx, h) = silent_peer();
    let sh = start(&url, 100, 0);
    thread::sleep(Duration::from_millis(250));
    assert_eq!(client::http_call_read_new(&sh), "");
    assert_eq!(client::http_call_poll(&sh), Some(Err("request timeout: total_ms 100 exceeded".to_string())));
    let _ = tx.send(());
    join(h);
}

#[test]
fn a_streaming_step_is_bounded_by_the_wall_clock() {
    let (url, tx, h) = silent_peer();
    let sh = start(&url, 150, 0);
    let (text, outcome) = stream_all(&sh);
    assert_eq!(text, "");
    assert_eq!(outcome, Err("request timeout: total_ms 150 exceeded".to_string()));
    let _ = tx.send(());
    join(h);
}

#[test]
fn cancel_ends_a_running_call_and_drops_unread_bytes() {
    let (tx, rx) = mpsc::channel::<()>();
    let (url, h) = peer(move |mut s| {
        let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\npartial");
        let _ = s.flush();
        let _ = rx.recv_timeout(Duration::from_secs(10));
    });
    let sh = start(&url, 0, 0);
    let mut seen = false;
    for _ in 0..200 {
        if client::http_call_poll(&sh).is_none() {
            thread::sleep(Duration::from_millis(10));
        }
        let (piece, ended) = client::http_call_stream_step(&sh);
        assert!(ended.is_none());
        if !piece.is_empty() {
            assert_eq!(piece, "partial");
            seen = true;
            break;
        }
    }
    assert!(seen, "the partial body arrived");
    assert!(client::http_call_poll(&sh).is_none(), "still running");
    sh.cancel();
    assert_eq!(wait_err(&sh), "request cancelled");
    assert_eq!(client::http_call_read_new(&sh), "");
    let _ = tx.send(());
    join(h);
}

#[test]
fn cancel_before_the_head_arrives() {
    let (url, tx, h) = silent_peer();
    let sh = start(&url, 0, 0);
    thread::sleep(Duration::from_millis(50));
    sh.cancel();
    assert_eq!(wait_err(&sh), "request cancelled");
    assert_eq!(client::http_call_poll(&sh), Some(Err("request cancelled".to_string())));
    let _ = tx.send(());
    join(h);
}

#[test]
fn the_response_bytes_carry_the_registered_reason_and_close_the_connection() {
    let table = [
        (200, "OK"),
        (201, "Created"),
        (301, "Moved Permanently"),
        (400, "Bad Request"),
        (404, "Not Found"),
        (413, "Content Too Large"),
        (418, "I'm a teapot"),
        (429, "Too Many Requests"),
        (500, "Internal Server Error"),
        (503, "Service Unavailable"),
        (599, ""),
    ];
    for (status, reason) in table {
        let out = text(server::http_server_response_bytes(status, &[], ""));
        assert_eq!(out, format!("HTTP/1.1 {status} {reason}\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\nContent-Length: 0\r\n\r\n"));
    }
    let headers = vec![
        ("Content-Type".to_string(), "text/plain".to_string()),
        ("connection".to_string(), "keep-alive".to_string()),
        ("X-B".to_string(), "2".to_string()),
    ];
    let out = text(server::http_server_response_bytes(200, &headers, "héllo"));
    assert_eq!(out, "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nX-B: 2\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\nContent-Length: 6\r\n\r\nhéllo");
}

#[test]
fn head_204_and_304_carry_no_body() {
    let head = text(server::http_server_response_bytes_for(true, 200, &[], "hello"));
    assert_eq!(head, "HTTP/1.1 200 OK\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\nContent-Length: 5\r\n\r\n");
    let no_content = text(server::http_server_response_bytes(204, &[], "x"));
    assert_eq!(no_content, "HTTP/1.1 204 No Content\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n");
    let not_modified = text(server::http_server_response_bytes(304, &[], "x"));
    assert_eq!(not_modified, "HTTP/1.1 304 Not Modified\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\nContent-Length: 1\r\n\r\n");
}

#[test]
fn a_header_that_would_split_the_response_is_named() {
    assert_eq!(server::http_server_bad_header("X-A", "1"), None);
    assert_eq!(server::http_server_bad_header("X-A", "a b\t\"c\""), None);
    assert!(server::http_server_bad_header("X-A", "1\r\nSet-Cookie: evil=1").is_some());
    assert!(server::http_server_bad_header("X-A", "1\nx").is_some());
    assert!(server::http_server_bad_header("X-A", "1\0").is_some());
    assert!(server::http_server_bad_header("X-A\r\nSet-Cookie", "1").is_some());
    assert!(server::http_server_bad_header("X A", "1").is_some());
    assert!(server::http_server_bad_header("", "1").is_some());
}

#[test]
fn a_bind_failure_names_itself() {
    let e = server::http_server_bind(99_999).expect_err("port 99999 is refused");
    assert!(e.starts_with("bind failed: "), "{e}");
}

fn connect_send(port: u16, raw: &[u8]) -> std::io::Result<TcpStream> {
    let mut s = TcpStream::connect(("127.0.0.1", port))?;
    s.write_all(raw)?;
    Ok(s)
}

fn fetch(port: u16, raw: &[u8]) -> std::io::Result<String> {
    let mut s = connect_send(port, raw)?;
    let mut out = String::new();
    s.read_to_string(&mut out)?;
    Ok(out)
}

fn exchange(
    raw: &'static [u8],
    half_close: bool,
    limits: server::HttpServerLimits,
    serve: impl FnOnce(server::HttpServerConn, server::HttpServerRequest),
) -> String {
    let listener = server::http_server_bind(0).expect("bind");
    let port = port_of(&listener);
    let client = thread::spawn(move || {
        let mut s = connect_send(port, raw).expect("the client reaches the server");
        if half_close {
            s.shutdown(std::net::Shutdown::Write).expect("half-close the request");
        }
        let mut resp = Vec::new();
        let _ = s.read_to_end(&mut resp);
        let second = fetch(port, b"GET /next HTTP/1.1\r\nHost: a\r\n\r\n").expect("the second request is answered");
        (String::from_utf8_lossy(&resp).into_owned(), second)
    });
    let (conn, req) = server::http_server_next_with(&listener, &limits).expect("no shutdown signal in this test");
    let mut out = String::new();
    if req.1 == "/next" {
        server::http_server_write(conn, 200, &[], "next").expect("written");
    } else {
        serve(conn, req);
        let (conn, req) = server::http_server_next_with(&listener, &limits).expect("second");
        assert_eq!(req.1, "/next");
        server::http_server_write(conn, 200, &[], "next").expect("written");
    }
    let (first, second) = join(client);
    assert!(second.ends_with("\r\n\r\nnext"), "the server stopped answering: {second:?}");
    out.push_str(&first);
    out
}

fn status_line(resp: &str) -> &str {
    resp.split("\r\n").next().unwrap_or_default()
}

#[test]
fn a_huge_content_length_is_413_without_allocating_it() {
    let resp = exchange(
        b"POST /x HTTP/1.1\r\nHost: a\r\nContent-Length: 99999999999\r\n\r\nabc",
        false,
        server::HTTP_SERVER_DEFAULT_LIMITS,
        |_, r| panic!("the handler saw {r:?}"),
    );
    assert_eq!(status_line(&resp), "HTTP/1.1 413 Content Too Large");
    let past_u64 = exchange(
        b"POST /x HTTP/1.1\r\nHost: a\r\nContent-Length: 999999999999999999999999\r\n\r\n",
        false,
        server::HTTP_SERVER_DEFAULT_LIMITS,
        |_, r| panic!("the handler saw {r:?}"),
    );
    assert_eq!(status_line(&past_u64), "HTTP/1.1 413 Content Too Large");
}

#[test]
fn a_short_body_is_400_and_a_stalled_one_is_503() {
    let cut = exchange(
        b"POST /x HTTP/1.1\r\nHost: a\r\nContent-Length: 10\r\n\r\nabc",
        true,
        server::HTTP_SERVER_DEFAULT_LIMITS,
        |_, r| panic!("the handler saw {r:?}"),
    );
    assert_eq!(status_line(&cut), "HTTP/1.1 400 Bad Request");
    let limits = server::HttpServerLimits { max_body_bytes: 1 << 20, request_timeout_ms: 300, ..server::HTTP_SERVER_DEFAULT_LIMITS };
    let stalled = exchange(b"POST /x HTTP/1.1\r\nHost: a\r\nContent-Length: 10\r\n\r\nabc", false, limits, |_, r| panic!("the handler saw {r:?}"));
    assert_eq!(status_line(&stalled), "HTTP/1.1 503 Service Unavailable");
}

#[test]
fn a_declared_body_that_never_arrives_is_given_no_room_for_its_length() {
    let limits = server::HttpServerLimits { max_body_bytes: usize::MAX, request_timeout_ms: 300, ..server::HTTP_SERVER_DEFAULT_LIMITS };
    let stalled = exchange(
        b"POST /x HTTP/1.1\r\nHost: a\r\nContent-Length: 4611686018427387904\r\n\r\n",
        false,
        limits,
        |_, r| panic!("the handler saw {r:?}"),
    );
    assert_eq!(status_line(&stalled), "HTTP/1.1 503 Service Unavailable");
    let big = exchange(BIG_BODY_REQUEST.as_slice(), false, limits, |conn, (_, _, body, _)| {
        server::http_server_write(conn, 200, &[], body.len().to_string()).expect("written")
    });
    assert!(big.ends_with("\r\n\r\n204800"), "{:?}", &big[..big.len().min(200)]);
}

static BIG_BODY_REQUEST: std::sync::LazyLock<Vec<u8>> = std::sync::LazyLock::new(|| {
    let mut raw = b"POST /big HTTP/1.1\r\nHost: a\r\nContent-Length: 204800\r\n\r\n".to_vec();
    raw.extend(std::iter::repeat_n(b'x', 204_800));
    raw
});

#[test]
fn a_body_past_the_readers_buffer_keeps_its_order_and_its_refusals() {
    let limits = server::HttpServerLimits { max_body_bytes: 1 << 20, request_timeout_ms: 300, ..server::HTTP_SERVER_DEFAULT_LIMITS };
    let sent: Vec<u8> = (0..300_000u32).map(|i| b'a' + (i % 23) as u8).collect();
    let mut whole = format!("POST /x HTTP/1.1\r\nHost: a\r\nContent-Length: {}\r\n\r\n", sent.len()).into_bytes();
    whole.extend_from_slice(&sent);
    let mut chunked = b"POST /x HTTP/1.1\r\nHost: a\r\nTransfer-Encoding: chunked\r\n\r\n".to_vec();
    for piece in sent.chunks(70_001) {
        chunked.extend_from_slice(format!("{:x}\r\n", piece.len()).as_bytes());
        chunked.extend_from_slice(piece);
        chunked.extend_from_slice(b"\r\n");
    }
    chunked.extend_from_slice(b"0\r\n\r\n");
    for raw in [&whole, &chunked] {
        let resp = exchange(raw.clone().leak(), false, limits, |conn, (_, _, body, _)| {
            let same = AsRef::<[u8]>::as_ref(&body) == sent;
            server::http_server_write(conn, 200, &[], if same { "same" } else { "not the same" }).expect("written")
        });
        assert!(resp.ends_with("\r\n\r\nsame"), "{resp:?}");
    }
    let cut = whole[..250_000].to_vec().leak();
    let refused = |half_close| exchange(cut, half_close, limits, |_, _| panic!("the handler saw a cut body"));
    assert_eq!(status_line(&refused(true)), "HTTP/1.1 400 Bad Request");
    assert_eq!(status_line(&refused(false)), "HTTP/1.1 503 Service Unavailable");
}

#[test]
fn a_response_after_the_request_timeout_is_503() {
    let limits = server::HttpServerLimits { max_body_bytes: 1 << 20, request_timeout_ms: 200, ..server::HTTP_SERVER_DEFAULT_LIMITS };
    let resp = exchange(b"GET /slow HTTP/1.1\r\nHost: a\r\n\r\n", false, limits, |conn, _| {
        thread::sleep(Duration::from_millis(400));
        server::http_server_write(conn, 200, &[], "late").expect("written");
    });
    assert_eq!(status_line(&resp), "HTTP/1.1 503 Service Unavailable");
    assert!(!resp.ends_with("late"), "{resp:?}");
}

#[test]
fn a_chunked_body_is_decoded_and_bounded() {
    let resp = exchange(
        b"POST /x HTTP/1.1\r\nHost: a\r\nTransfer-Encoding: chunked\r\n\r\n2;ext=1\r\nhe\r\n3\r\nllo\r\n0\r\nX-Trailer: t\r\n\r\n",
        false,
        server::HTTP_SERVER_DEFAULT_LIMITS,
        |conn, (method, _, body, _)| server::http_server_write(conn, 200, &[], format!("{method} {}", String::from_utf8_lossy(&body))).expect("written"),
    );
    assert!(resp.ends_with("\r\n\r\nPOST hello"), "{resp:?}");
    let limits = server::HttpServerLimits { max_body_bytes: 4, request_timeout_ms: 30_000, ..server::HTTP_SERVER_DEFAULT_LIMITS };
    let over = exchange(
        b"POST /x HTTP/1.1\r\nHost: a\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n3\r\ndef\r\n0\r\n\r\n",
        false,
        limits,
        |_, r| panic!("the handler saw {r:?}"),
    );
    assert_eq!(status_line(&over), "HTTP/1.1 413 Content Too Large");
    let gzip = exchange(
        b"POST /x HTTP/1.1\r\nHost: a\r\nTransfer-Encoding: gzip, chunked\r\n\r\n0\r\n\r\n",
        false,
        server::HTTP_SERVER_DEFAULT_LIMITS,
        |_, r| panic!("the handler saw {r:?}"),
    );
    assert_eq!(status_line(&gzip), "HTTP/1.1 501 Not Implemented");
    let both = exchange(
        b"POST /x HTTP/1.1\r\nHost: a\r\nContent-Length: 3\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n",
        false,
        server::HTTP_SERVER_DEFAULT_LIMITS,
        |_, r| panic!("the handler saw {r:?}"),
    );
    assert_eq!(status_line(&both), "HTTP/1.1 400 Bad Request");
}

#[test]
fn malformed_header_field_lines_are_400() {
    for head in [
        &b"POST /x HTTP/1.1\r\nHost: a\r\nTransfer-Encoding : chunked\r\n\r\n0\r\n\r\n"[..],
        &b"GET /x HTTP/1.1\r\nHost: a\r\nno colon here\r\n\r\n"[..],
        &b"GET /x HTTP/1.1\r\nHost: a\r\nX-A: 1\r\n folded: 2\r\n\r\n"[..],
        &b"GET /x HTTP/1.1\r\nHost: a\r\nX-A: 1\r\n\tfolded\r\n\r\n"[..],
        &b"GET /x HTTP/1.1\r\nHost: a\r\nX-A: 1\r\n   \r\n\r\n"[..],
        &b"GET /x HTTP/1.1\r\nHost: a\r\n: empty-name\r\n\r\n"[..],
        &b"GET /x HTTP/1.1\r\nHost: a\r\nX A: 1\r\n\r\n"[..],
    ] {
        let resp = exchange(head, false, server::HTTP_SERVER_DEFAULT_LIMITS, |_, r| panic!("the handler saw {r:?}"));
        assert_eq!(status_line(&resp), "HTTP/1.1 400 Bad Request", "{:?}", String::from_utf8_lossy(head));
    }
    let ok = exchange(
        b"GET /x HTTP/1.1\r\nHost: a\r\nX-A:\t 1 \t\r\nX-B:2\r\n\r\n",
        false,
        server::HTTP_SERVER_DEFAULT_LIMITS,
        |conn, (_, _, _, headers)| server::http_server_write(conn, 200, &[], format!("{headers:?}")).expect("written"),
    );
    assert!(ok.ends_with(r#"[("Host", "a"), ("X-A", "1"), ("X-B", "2")]"#), "{ok:?}");
}

#[test]
fn header_lines_are_bounded_in_length_and_count() {
    static LONG: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
    let long = LONG.get_or_init(|| format!("GET /x HTTP/1.1\r\nHost: a\r\nX-Long: {}\r\n\r\n", "a".repeat(10_000)).into_bytes());
    let resp = exchange(long, false, server::HTTP_SERVER_DEFAULT_LIMITS, |_, r| panic!("the handler saw {r:?}"));
    assert_eq!(status_line(&resp), "HTTP/1.1 431 Request Header Fields Too Large");
    static MANY: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
    let many = MANY.get_or_init(|| format!("GET /x HTTP/1.1\r\nHost: a\r\n{}\r\n", "X-H: 1\r\n".repeat(101)).into_bytes());
    let resp = exchange(many, false, server::HTTP_SERVER_DEFAULT_LIMITS, |_, r| panic!("the handler saw {r:?}"));
    assert_eq!(status_line(&resp), "HTTP/1.1 431 Request Header Fields Too Large");
}

#[test]
fn a_crlf_header_is_refused_with_500() {
    let resp = exchange(b"GET /x HTTP/1.1\r\nHost: a\r\n\r\n", false, server::HTTP_SERVER_DEFAULT_LIMITS, |conn, _| {
        let evil = [("X-A".to_string(), "1\r\nSet-Cookie: evil=1".to_string())];
        server::http_server_write(conn, 200, &evil, "x").expect("written");
    });
    assert_eq!(status_line(&resp), "HTTP/1.1 500 Internal Server Error");
    assert!(!resp.contains("Set-Cookie"), "{resp:?}");
}

#[test]
fn a_control_character_in_a_value_is_refused_and_a_bad_name_is_quoted() {
    assert_eq!(server::http_server_bad_header("X-A", "a\tb"), None);
    assert_eq!(server::http_server_bad_header("X-A", "café"), None);
    for v in ["a\u{1}b", "a\u{7f}", "\u{1b}[31m", "1\r\nx", "1\0"] {
        assert_eq!(server::http_server_bad_header("X-A", v).as_deref(), Some("response header X-A has a control character in its value"), "{v:?}");
    }
    assert_eq!(server::http_server_bad_header("a b", "v").as_deref(), Some("response header name \"a b\" is not a token"));
    assert_eq!(server::http_server_bad_header("é\"\\\u{1}\u{85}", "v").as_deref(), Some("response header name \"é\\\"\\\\\\u{1}\\u{85}\" is not a token"));
    assert_eq!(server::http_server_bad_header("", "v").as_deref(), Some("response header name \"\" is not a token"));
}

#[test]
fn a_status_outside_200_to_599_is_refused() {
    for s in [200, 204, 299, 304, 418, 599] {
        assert_eq!(server::http_server_bad_status(s), None, "{s}");
    }
    for s in [0, 42, 100, 103, 199, 600, 1000, -1, i64::MIN, i64::MAX] {
        assert_eq!(server::http_server_bad_status(s), Some(format!("response status {s} is not a final status code")), "{s}");
    }
}

#[test]
fn the_handlers_framing_fields_are_dropped() {
    let headers = [
        ("Content-Length".to_string(), "99".to_string()),
        ("transfer-encoding".to_string(), "chunked".to_string()),
        ("Keep-Alive".to_string(), "timeout=5".to_string()),
        ("Connection".to_string(), "keep-alive".to_string()),
        ("X-B".to_string(), "2".to_string()),
    ];
    let out = text(server::http_server_response_bytes(200, &headers, "hello"));
    assert_eq!(out, "HTTP/1.1 200 OK\r\nX-B: 2\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\nContent-Length: 5\r\n\r\nhello");
}

#[test]
fn a_bad_status_or_control_value_is_answered_500_with_the_reason() {
    let resp = exchange(b"GET /x HTTP/1.1\r\nHost: a\r\n\r\n", false, server::HTTP_SERVER_DEFAULT_LIMITS, |conn, _| {
        server::http_server_write(conn, 103, &[], "x").expect("written");
    });
    assert_eq!(status_line(&resp), "HTTP/1.1 500 Internal Server Error");
    assert!(resp.ends_with("\r\n\r\nInternal Server Error"), "{resp:?}");
    let resp = exchange(b"GET /x HTTP/1.1\r\nHost: a\r\n\r\n", false, server::HTTP_SERVER_DEFAULT_LIMITS, |conn, _| {
        server::http_server_write(conn, 200, &[("a b".to_string(), "v".to_string())], "x").expect("written");
    });
    assert!(resp.ends_with("\r\n\r\nInternal Server Error"), "{resp:?}");
}

#[test]
fn the_server_skips_an_unparsable_request_and_answers_the_next() {
    let listener = server::http_server_bind(0).expect("bind");
    let port = port_of(&listener);
    let client = thread::spawn(move || {
        let mut bad = connect_send(port, b"GARBAGE\r\n\r\n").expect("the client reaches the server");
        let mut rest = Vec::new();
        let _ = bad.read_to_end(&mut rest);
        assert!(rest.starts_with(b"HTTP/1.1 400 Bad Request\r\n"), "{:?}", String::from_utf8_lossy(&rest));
        fetch(port, b"POST /echo?x=1 HTTP/1.1\r\nHost: t\r\ncontent-length: 4\r\nX-K:  v \r\n\r\nping")
            .expect("the second connection is answered")
    });
    let (stream, (method, target, body, headers)) = server::http_server_next(&listener).expect("no shutdown signal in this test");
    assert_eq!((method.as_str(), target.as_str(), body.as_slice()), ("POST", "/echo?x=1", b"ping".as_slice()));
    assert_eq!(
        headers,
        vec![
            ("Host".to_string(), "t".to_string()),
            ("content-length".to_string(), "4".to_string()),
            ("X-K".to_string(), "v".to_string()),
        ]
    );
    server::http_server_write(stream, 404, &[("X-R".to_string(), "1".to_string())], "nope").expect("written");
    assert_eq!(join(client), "HTTP/1.1 404 Not Found\r\nX-R: 1\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\nContent-Length: 4\r\n\r\nnope");
}

#[test]
fn a_request_without_a_body_reads_as_empty_and_a_garbled_length_is_400() {
    let resp = exchange(b"GET / HTTP/1.1\r\nHost: a\r\n\r\n", false, server::HTTP_SERVER_DEFAULT_LIMITS, |conn, (method, target, body, _)| {
        assert_eq!((method.as_str(), target.as_str(), body.as_slice()), ("GET", "/", b"".as_slice()));
        server::http_server_write(conn, 200, &[], "").expect("written");
    });
    assert_eq!(resp, "HTTP/1.1 200 OK\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\nContent-Length: 0\r\n\r\n");
    let nan = exchange(b"GET / HTTP/1.1\r\nHost: a\r\nContent-Length: nan\r\n\r\n", false, server::HTTP_SERVER_DEFAULT_LIMITS, |_, r| {
        panic!("the handler saw {r:?}")
    });
    assert_eq!(status_line(&nan), "HTTP/1.1 400 Bad Request");
}

fn pool_serving(listener: TcpListener, limits: server::HttpServerLimits) {
    thread::spawn(move || {
        let pool = server::http_server_pool(listener, limits);
        while let Some((conn, req)) = pool.next() {
            let _ = server::http_server_write(conn, 200, &[], &req.1);
        }
    });
}

fn desk_serving(listener: TcpListener, limits: server::HttpServerLimits, nap: Duration) {
    fn start(desk: &std::sync::Arc<server::HttpServerDesk>, nap: Duration) -> bool {
        let Some(seat) = desk.seat() else { return false };
        let desk = desk.clone();
        thread::spawn(move || {
            desk.serve(&seat, &|| start(&desk, nap), &mut |conn, req| {
                if req.1 == "/nap" {
                    thread::sleep(nap);
                }
                let _ = server::http_server_write(conn, 200, &[], &req.1);
            });
        });
        true
    }
    let desk = std::sync::Arc::new(server::HttpServerDesk::new(listener, limits));
    start(&desk, nap);
    thread::spawn(move || desk.watch(&|| true));
}

fn each_serving(limits: server::HttpServerLimits) -> [u16; 2] {
    let (pool, desk) = (server::http_server_bind(0).expect("bind"), server::http_server_bind(0).expect("bind"));
    let ports = [port_of(&pool), port_of(&desk)];
    pool_serving(pool, limits);
    desk_serving(desk, limits, Duration::ZERO);
    ports
}

fn trickle(port: u16, head: &'static [u8], gap: Duration) -> thread::JoinHandle<(String, Duration)> {
    thread::spawn(move || {
        let started = std::time::Instant::now();
        let mut s = TcpStream::connect(("127.0.0.1", port)).expect("the slow client connects");
        for b in head {
            if s.write_all(&[*b]).is_err() {
                break;
            }
            thread::sleep(gap);
            s.set_nonblocking(true).expect("nonblocking");
            let answered = !matches!(s.peek(&mut [0u8; 1]), Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock);
            s.set_nonblocking(false).expect("blocking");
            if answered {
                break;
            }
        }
        let mut out = Vec::new();
        let _ = s.read_to_end(&mut out);
        (String::from_utf8_lossy(&out).into_owned(), started.elapsed())
    })
}

#[test]
fn a_client_trickling_its_head_does_not_hold_up_the_next_client() {
    for port in each_serving(server::HTTP_SERVER_DEFAULT_LIMITS) {
        a_trickling_client_holds_up_nobody(port);
    }
}

fn a_trickling_client_holds_up_nobody(port: u16) {
    let slow = trickle(port, b"GET /slow HTTP/1.1\r\nHost: a\r\nX-A: 1\r\n\r\n", Duration::from_millis(50));
    thread::sleep(Duration::from_millis(200));
    let started = std::time::Instant::now();
    let fast = fetch(port, b"GET /fast HTTP/1.1\r\nHost: a\r\n\r\n").expect("the second client is answered");
    let took = started.elapsed();
    assert!(fast.ends_with("\r\n\r\n/fast"), "{fast:?}");
    assert!(took < Duration::from_secs(1), "the second client waited {took:?} behind the slow one");
    let (resp, _) = join(slow);
    assert!(resp.ends_with("\r\n\r\n/slow"), "{resp:?}");
}

#[test]
fn a_head_not_whole_by_the_header_deadline_is_408_and_a_silent_client_is_closed_unanswered() {
    let limits = server::HttpServerLimits { header_timeout_ms: 300, ..server::HTTP_SERVER_DEFAULT_LIMITS };
    for port in each_serving(limits) {
        a_late_head_is_408_and_silence_is_not_answered(port);
    }
    let limits = server::HttpServerLimits { header_timeout_ms: 200, ..server::HTTP_SERVER_DEFAULT_LIMITS };
    let resp = exchange(b"GET /x HTTP/1.1\r\nHost: a\r\n", false, limits, |_, r| panic!("the handler saw {r:?}"));
    assert_eq!(status_line(&resp), "HTTP/1.1 408 Request Timeout");
    let limits = server::HttpServerLimits { header_timeout_ms: 200, request_timeout_ms: 400, ..server::HTTP_SERVER_DEFAULT_LIMITS };
    let resp = exchange(b"POST /x HTTP/1.1\r\nHost: a\r\nContent-Length: 10\r\n\r\nabc", false, limits, |_, r| panic!("the handler saw {r:?}"));
    assert_eq!(status_line(&resp), "HTTP/1.1 503 Service Unavailable");
}

fn a_late_head_is_408_and_silence_is_not_answered(port: u16) {
    let slow = trickle(port, &[b'G'; 120], Duration::from_millis(50));
    let silent = thread::spawn(move || {
        let mut s = TcpStream::connect(("127.0.0.1", port)).expect("the silent client connects");
        let mut out = Vec::new();
        let _ = s.read_to_end(&mut out);
        out
    });
    let (resp, took) = join(slow);
    assert_eq!(status_line(&resp), "HTTP/1.1 408 Request Timeout", "{resp:?}");
    assert!(resp.contains("\r\nConnection: close\r\n"), "{resp:?}");
    assert!(took >= Duration::from_millis(300) && took < Duration::from_secs(3), "the 408 came after {took:?}");
    assert!(join(silent).is_empty(), "a client that sent nothing gets no answer");
}

#[test]
fn at_max_in_flight_the_server_stops_accepting_until_a_connection_closes() {
    let limits = server::HttpServerLimits { header_timeout_ms: 500, max_in_flight: 2, ..server::HTTP_SERVER_DEFAULT_LIMITS };
    for port in each_serving(limits) {
        a_third_connection_waits_for_a_place(port);
    }
}

fn a_third_connection_waits_for_a_place(port: u16) {
    let held: Vec<TcpStream> = (0..2).map(|_| TcpStream::connect(("127.0.0.1", port)).expect("connect")).collect();
    thread::sleep(Duration::from_millis(100));
    let started = std::time::Instant::now();
    let third = fetch(port, b"GET /third HTTP/1.1\r\nHost: a\r\n\r\n").expect("the third client is answered");
    let took = started.elapsed();
    assert!(third.ends_with("\r\n\r\n/third"), "{third:?}");
    assert!(took >= Duration::from_millis(300), "the third connection was read at {took:?}, past the bound of 2");
    drop(held);
}

#[test]
fn at_the_request_timeout_the_desk_answers_503_while_the_handler_runs_on() {
    let limits = server::HttpServerLimits { request_timeout_ms: 300, max_in_flight: 1, ..server::HTTP_SERVER_DEFAULT_LIMITS };
    let listener = server::http_server_bind(0).expect("bind");
    let port = port_of(&listener);
    desk_serving(listener, limits, Duration::from_millis(1200));
    let started = std::time::Instant::now();
    let late = fetch(port, b"GET /nap HTTP/1.1\r\nHost: a\r\n\r\n").expect("the late request is answered");
    let took = started.elapsed();
    assert_eq!(late, "HTTP/1.1 503 Service Unavailable\r\nContent-Type: text/plain\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\nContent-Length: 19\r\n\r\nService Unavailable");
    assert!(took >= Duration::from_millis(300) && took < Duration::from_millis(1000), "the 503 came after {took:?}");
    let next = fetch(port, b"GET /next HTTP/1.1\r\nHost: a\r\n\r\n").expect("the next request is answered");
    assert!(next.ends_with("\r\n\r\n/next"), "{next:?}");
    assert!(started.elapsed() >= Duration::from_millis(1150), "the place was given away while its handler ran");
}

#[test]
fn workers_stepping_down_at_once_leave_as_many_as_are_wanted() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let desk = server::HttpServerDesk::new(listener, server::HTTP_SERVER_DEFAULT_LIMITS);
    let seats: Vec<_> = (0..40).map(|_| desk.seat().unwrap()).collect();
    let start = std::sync::Barrier::new(seats.len());
    let left: usize = std::thread::scope(|scope| {
        let asked: Vec<_> = seats.iter().map(|seat| scope.spawn(|| { start.wait(); usize::from(desk.step_down(seat, 7)) })).collect();
        asked.into_iter().map(|one| one.join().unwrap()).sum()
    });
    assert_eq!((left, desk.seated()), (33, 7));
    let kept: usize = seats.iter().map(|seat| usize::from(desk.step_down(seat, 0))).sum();
    assert_eq!((kept >= 6, desk.seated()), (true, 1));
}

fn head_of_request(method: &str) -> String {
    let l = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    let url = format!("http://127.0.0.1:{}/v2/r/blobs/uploads/", port_of(&l));
    let h = thread::spawn(move || {
        let (mut s, _) = l.accept().expect("accept");
        let mut r = BufReader::new(s.try_clone().expect("clone"));
        let mut head = String::new();
        loop {
            let mut line = String::new();
            if r.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                break;
            }
            head.push_str(&line);
        }
        let _ = s.write_all(b"HTTP/1.1 202 Accepted\r\nContent-Length: 0\r\n\r\n");
        head
    });
    let (status, _, _) = client::request_response_bytes(method, &url, "", &[]).expect("answered");
    assert_eq!(status, 202);
    join(h).to_ascii_lowercase()
}

#[test]
fn an_empty_post_put_or_patch_says_its_length_is_zero() {
    for method in ["POST", "PUT", "PATCH"] {
        assert!(head_of_request(method).contains("content-length: 0\r\n"), "{method}");
    }
    for method in ["GET", "DELETE"] {
        assert!(!head_of_request(method).contains("content-length"), "{method}");
    }
}

type BodyLengthCase<'a> = (bool, i64, &'a [(&'a str, &'a str)], almide_rt_core::http_client_core::HttpBodyLength);

fn fields(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
}

#[test]
fn the_body_length_follows_rfc_9112_as_go_does() {
    use almide_rt_core::http_client_core::HttpBodyLength::{Chunked, Empty, Length, UntilClose};
    let ok: &[BodyLengthCase] = &[
        (true, 200, &[("Content-Length", "81")], Empty),
        (true, 404, &[("Transfer-Encoding", "chunked")], Empty),
        (false, 100, &[("Content-Length", "5")], Empty),
        (false, 101, &[], Empty),
        (false, 204, &[("Content-Length", "5")], Empty),
        (false, 304, &[("Content-Length", "10")], Empty),
        (false, 200, &[("Content-Length", "81")], Length(81)),
        (false, 200, &[("content-length", " 0 ")], Length(0)),
        (false, 200, &[("Content-Length", "81, 81")], Length(81)),
        (false, 200, &[("Content-Length", "81"), ("Content-Length", "81")], Length(81)),
        (false, 200, &[("Transfer-Encoding", "chunked")], Chunked),
        (false, 200, &[("transfer-encoding", "Chunked")], Chunked),
        (false, 200, &[("Transfer-Encoding", "chunked"), ("Content-Length", "5")], Chunked),
        (false, 200, &[("Content-Type", "text/plain")], UntilClose),
        (false, 404, &[], UntilClose),
    ];
    for (head, status, f, want) in ok {
        assert_eq!(client::http_body_length(*head, *status, &fields(f)), Ok(*want), "{head} {status} {f:?}");
    }
    let refused: &[&[(&str, &str)]] = &[
        &[("Content-Length", "81"), ("Content-Length", "82")],
        &[("Content-Length", "81, 82")],
        &[("Content-Length", "+5")],
        &[("Content-Length", "-1")],
        &[("Content-Length", "0x5")],
        &[("Content-Length", "")],
        &[("Content-Length", "99999999999999999999999999")],
        &[("Transfer-Encoding", "gzip")],
        &[("Transfer-Encoding", "gzip, chunked")],
        &[("Transfer-Encoding", "chunked, chunked")],
        &[("Transfer-Encoding", "chunked"), ("Transfer-Encoding", "chunked")],
    ];
    for f in refused {
        assert!(client::http_body_length(false, 200, &fields(f)).is_err(), "{f:?}");
    }
}

fn answers_while_the_peer_stays(method: &'static str, reply: &'static [u8]) -> (i64, Vec<u8>, i64, Vec<u8>) {
    let mut out = vec![];
    for call in [false, true] {
        let (tx, rx) = mpsc::channel::<()>();
        let (url, h) = peer(move |mut s| {
            let _ = s.write_all(reply);
            let _ = s.flush();
            let _ = rx.recv_timeout(Duration::from_secs(20));
        });
        let (done_tx, done_rx) = mpsc::channel();
        let u = url.clone();
        thread::spawn(move || {
            let got = if call {
                client::http_call_spawn(method, &u, "", vec![], 20_000, 0).and_then(|sh| client::http_call_wait(&sh))
            } else {
                client::request_response_bytes(method, &u, "", &[])
            };
            let _ = done_tx.send(got);
        });
        let got = done_rx.recv_timeout(Duration::from_secs(5)).unwrap_or_else(|_| panic!("{method} {} waited for the close", if call { "call" } else { "buffered" }));
        let (status, _, body) = got.expect("answered");
        out.push((status, body));
        let _ = tx.send(());
        join(h);
    }
    let (b, c) = (out.remove(0), out.remove(0));
    (b.0, b.1, c.0, c.1)
}

#[test]
fn both_clients_end_a_framed_answer_without_waiting_for_the_close() {
    let cases: &[(&'static str, &'static [u8], i64, &[u8])] = &[
        ("GET", b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok", 200, b"ok"),
        ("GET", b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\nok\r\n1\r\n!\r\n0\r\n\r\n", 200, b"ok!"),
        ("GET", b"HTTP/1.1 204 No Content\r\nContent-Length: 5\r\n\r\n", 204, b""),
        ("HEAD", b"HTTP/1.1 404 Not Found\r\nContent-Length: 81\r\n\r\n", 404, b""),
        ("HEAD", b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n", 200, b""),
    ];
    for (method, reply, status, body) in cases {
        let got = answers_while_the_peer_stays(method, reply);
        assert_eq!(got, (*status, body.to_vec(), *status, body.to_vec()), "{method} {}", String::from_utf8_lossy(reply));
    }
}

#[test]
fn both_clients_refuse_a_framing_they_cannot_read() {
    for reply in [
        &b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nContent-Length: 3\r\n\r\nokk"[..],
        &b"HTTP/1.1 200 OK\r\nTransfer-Encoding: gzip\r\n\r\nxx"[..],
        &b"HTTP/1.1 200 OK\r\nContent-Length: +2\r\n\r\nok"[..],
    ] {
        let (url, h) = pieces_peer(vec![reply.to_vec()]);
        assert!(client::request_response_bytes("GET", &url, "", &[]).is_err(), "{}", String::from_utf8_lossy(reply));
        join(h);
        let (url, h) = pieces_peer(vec![reply.to_vec()]);
        let sh = client::http_call_spawn("GET", &url, "", vec![], 5000, 0).expect("call starts");
        assert!(client::http_call_wait(&sh).is_err(), "{}", String::from_utf8_lossy(reply));
        join(h);
    }
}
