#![cfg(unix)]
#![allow(dead_code)]

include!("http_serve_test_parts/driver.rs");

const PROGRAM: &str = r#"import env
import http

effect fn handle(req: HttpRequest) -> HttpResponse = {
  guard http.header(req, "Authorization") == some("Bearer sesame") else http.response(401, "token")
  println("hit ${http.path(req)}")
  match http.path(req) {
    "/own" => match http.receive(req) {
      ok(whole) => http.response(200, http.body(whole)),
      err(e) => http.response(422, e),
    },
    "/twice" => {
      let whole = http.receive(req)!
      match http.receive(whole) {
        ok(_) => http.response(200, "whole"),
        err(e) => http.response(200, e),
      }
    },
    "/nap" => {
      env.sleep_ms(3000)
      http.response(200, "late")
    },
    _ => {
      let whole = http.receive(req)!
      http.response(200, "${bytes.len(http.body_bytes(whole))} ${http.body(whole)}")
    },
  }
}

fn arg(args: List[String], i: Int) -> Int = int.parse(list.get(args, i) ?? "") ?? 0

effect fn main() -> Unit = {
  let args = env.args()
  let limits = {
    ...http.serve_limits(),
    host: "127.0.0.1",
    max_body_bytes: 1024,
    max_in_flight: arg(args, 1),
    body_timeout_ms: arg(args, 2),
    stop_timeout_ms: arg(args, 3),
    handler_reads_body: true,
  }
  eprintln("ready")
  http.serve_keep_alive(arg(args, 0), (req) => handle(req)!, limits, 5000)!
  println("stopped")
}
"#;

fn server(wasm: bool, args: &[&str]) -> Running {
    let dir = tempfile::tempdir().expect("a directory");
    let file = dir.path().join("receive.almd");
    std::fs::write(&file, PROGRAM).expect("write");
    run_fixture(&file, wasm, args)
}

fn answer(port: u16, path: &str, fields: &str, body: &[u8]) -> (u16, String) {
    let head = format!("POST {path} HTTP/1.1\r\nHost: t\r\nConnection: close\r\nAuthorization: Bearer sesame\r\n{fields}\r\n");
    let raw = String::from_utf8_lossy(&ask(port, &[head.as_bytes(), body].concat())).into_owned();
    let (head, body) = raw.split_once("\r\n\r\n").unwrap_or((&raw, ""));
    (head.split(' ').nth(1).and_then(|s| s.parse().ok()).unwrap_or(0), body.to_string())
}

#[cfg_attr(debug_assertions, ignore = "serve net is release-only (CI: release-shape job)")]
#[test]
fn a_caller_without_the_token_is_refused_on_its_head_and_keeps_no_one_else_out() {
    for wasm in [false, true] {
        let server = server(wasm, &["8", "20000", "30000"]);
        let mut held: Vec<TcpStream> = (0..40)
            .map(|_| {
                let mut s = connect_when_bound(server.port);
                std::io::Write::write_all(&mut s, b"POST / HTTP/1.1\r\nHost: t\r\nContent-Length: 10\r\n\r\nx").expect("write");
                s
            })
            .collect();
        let started = Instant::now();
        assert_eq!(answer(server.port, "/x", "Content-Length: 2\r\n", b"hi"), (200, "2 hi".into()), "wasm={wasm}");
        assert!(started.elapsed() < Duration::from_secs(8), "wasm={wasm}: answered after {:?}", started.elapsed());
        let mut first = [0u8; 12];
        std::io::Read::read_exact(&mut held[0], &mut first).expect("the refusal");
        assert_eq!(&first, b"HTTP/1.1 401", "wasm={wasm}");
        drop(held);
        let (code, out, _) = server.stop();
        assert_eq!((code, out.as_str()), (Some(0), "hit /x\nstopped\n"), "wasm={wasm}");
    }
}

#[cfg_attr(debug_assertions, ignore = "serve net is release-only (CI: release-shape job)")]
#[test]
fn a_received_body_is_the_one_sent_and_one_that_cannot_be_is_refused_on_native_and_the_embedded_lane() {
    let ask_all = |wasm: bool| {
        let server = server(wasm, &["8", "500", "30000"]);
        let port = server.port;
        let long = "x".repeat(1025);
        let seen = vec![
            answer(port, "/x", "Content-Length: 5\r\n", b"hello"),
            answer(port, "/x", "Content-Length: 3\r\n", b"a\xffb"),
            answer(port, "/x", "Transfer-Encoding: chunked\r\n", b"3\r\nabc\r\n0\r\n\r\n"),
            answer(port, "/x", "", b""),
            answer(port, "/x", "Content-Length: 1025\r\n", long.as_bytes()),
            answer(port, "/x", "Content-Length: 9\r\n", b"x"),
            answer(port, "/x", "Transfer-Encoding: chunked\r\n", b"zz\r\n"),
            answer(port, "/own", "Content-Length: 1025\r\n", long.as_bytes()),
            answer(port, "/own", "Content-Length: 9\r\n", b"x"),
            answer(port, "/twice", "Content-Length: 2\r\n", b"hi"),
        ];
        let (code, _, err) = server.stop();
        (seen, code, err)
    };
    let (seen, code, err) = ask_all(false);
    assert_eq!(
        seen,
        [
            (200, "5 hello"),
            (200, "3 a\u{fffd}b"),
            (200, "3 abc"),
            (200, "0 "),
            (413, "Content Too Large"),
            (408, "Request Timeout"),
            (400, "Bad Request"),
            (422, "http.receive: the body is larger than max_body_bytes"),
            (422, "http.receive: the body did not arrive in time"),
            (200, "http.receive: this request's body was already received"),
        ]
        .map(|(status, body)| (status, body.to_string()))
    );
    assert_eq!((code, err.as_str()), (Some(0), "ready\n"));
    assert_eq!(ask_all(true), (seen, code, err), "native and the embedded lane disagree");
}

#[cfg_attr(debug_assertions, ignore = "serve net is release-only (CI: release-shape job)")]
#[test]
fn a_sigterm_gives_up_a_running_request_at_stop_timeout_ms_and_exits_0() {
    for (wasm, stop_ms, printed) in [(false, "0", "hit /nap\nstopped\n"), (false, "600", "hit /nap\nstopped\n"), (true, "0", "hit /nap\n"), (true, "600", "hit /nap\n")] {
        let server = server(wasm, &["8", "5000", stop_ms]);
        let port = server.port;
        let client = std::thread::spawn(move || answer(port, "/nap", "", b""));
        std::thread::sleep(Duration::from_millis(800));
        let started = Instant::now();
        let (code, out, _) = server.stop();
        let took = started.elapsed();
        assert_eq!((code, out.as_str()), (Some(0), printed), "wasm={wasm} stop_timeout_ms={stop_ms}");
        let least = Duration::from_millis(stop_ms.parse().expect("a number"));
        assert!(took >= least && took < least + Duration::from_millis(1000), "wasm={wasm} stop_timeout_ms={stop_ms}: {took:?}");
        assert_eq!(client.join().expect("the client").0, 0, "wasm={wasm}: the given-up request was answered");
    }
}

const NAPPING: &str = r#"import env
import http

effect fn nap(req: HttpRequest) -> HttpResponse = {
  println("hit ${http.path(req)}")
  env.sleep_ms(60000)
  http.response(200, "late")
}

effect fn main() -> Unit = {
  let args = env.args()
  let loopback = { ...http.serve_limits(), host: "127.0.0.1" }
  let limits = if list.get(args, 1) == some("tight") then { ...loopback, request_timeout_ms: 2000, stop_timeout_ms: 1000 } else loopback
  eprintln("ready")
  http.serve_keep_alive(int.parse(list.get(args, 0) ?? "") ?? 0, (req) => nap(req)!, limits, 0)!
  println("stopped")
}
"#;

#[cfg_attr(debug_assertions, ignore = "serve net is release-only (CI: release-shape job)")]
#[test]
fn a_sigterm_gives_up_a_handler_running_past_its_request_timeout_and_exits_0() {
    let dir = tempfile::tempdir().expect("a directory");
    let file = dir.path().join("napping.almd");
    std::fs::write(&file, NAPPING).expect("write");
    for (wasm, limits, wait_ms, stop_ms, status) in [(false, "default", 1000, 10_000, 0), (true, "default", 1000, 10_000, 0), (false, "tight", 2600, 1000, 503), (true, "tight", 2600, 1000, 503)] {
        let server = run_fixture(&file, wasm, &[limits]);
        let port = server.port;
        let client = std::thread::spawn(move || answer(port, "/nap", "", b"").0);
        std::thread::sleep(Duration::from_millis(wait_ms));
        let started = Instant::now();
        let (code, out, _) = server.stop();
        let took = started.elapsed();
        let printed = if wasm { "hit /nap\n" } else { "hit /nap\nstopped\n" };
        assert_eq!((code, out.as_str()), (Some(0), printed), "wasm={wasm} limits={limits}");
        let least = Duration::from_millis(stop_ms);
        assert!(took >= least && took < least + Duration::from_millis(1500), "wasm={wasm} limits={limits}: stopped after {took:?}");
        assert_eq!(client.join().expect("the client"), status, "wasm={wasm} limits={limits}");
    }
}
