//! `http.serve_with_limits` (#2829, ADR-0020 §5.7, C-475). The server fixture
//! `spec/serve_cross/http_serve_with_limits.almd` takes its `ServeLimits` as
//! arguments — `<port> <host> <max_body_bytes> <request_timeout_ms>
//! <max_in_flight>` — and never exits, so this driver starts it natively and
//! on the embedded lane (`almide run --target wasm`) and sends requests:
//!
//! - a body over `max_body_bytes` is `413` and the handler is not called
//!   (it prints `hit <path>` when it is);
//! - a handler that answers after `request_timeout_ms` is answered `503`;
//! - `host` is the address the listener binds: `127.0.0.1` is reached from
//!   this machine's loopback address only, and `http.serve` stays on every
//!   interface;
//! - a `host` that is not an IP address aborts as a bind failure does, with
//!   one stderr line and exit 1, before anything is served.
//!
//! Each property is asked of both legs, and the two legs' observations are
//! compared.

#![cfg(unix)]
#![allow(dead_code)]

include!("http_serve_test_parts/driver.rs");

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("spec/serve_cross/http_serve_with_limits.almd")
}

/// `observe` asked of the fixture on each leg, started with `args`; the two
/// observations must be equal, and the native one is handed back.
fn on_both<T: PartialEq + std::fmt::Debug>(args: &[&str], observe: impl Fn(Running) -> T) -> T {
    let native = observe(run_fixture(&fixture(), false, args));
    let lane = observe(run_fixture(&fixture(), true, args));
    assert_eq!(native, lane, "native and the embedded lane disagree under {args:?}");
    native
}

/// A chunked POST of `body` in one chunk.
fn post_chunked(port: u16, path: &str, body: &str) -> u16 {
    let raw = format!("POST {path} HTTP/1.1\r\nHost: t\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n{:x}\r\n{body}\r\n0\r\n\r\n", body.len());
    let answer = String::from_utf8_lossy(&ask(port, raw.as_bytes())).into_owned();
    answer.split(' ').nth(1).and_then(|s| s.parse().ok()).unwrap_or(0)
}

#[cfg_attr(debug_assertions, ignore = "serve net is release-only (CI: release-shape job)")]
#[test]
fn a_body_over_max_body_bytes_is_413_and_the_handler_is_not_called_on_native_and_the_embedded_lane() {
    let seen = on_both(&["127.0.0.1", "16", "5000", "4"], |server| {
        let port = server.port;
        let post = |path: &str, body: &str| send_text("127.0.0.1", port, path, Some(body)).expect("a POST");
        let answers = vec![
            post("/at-limit", "0123456789abcdef"),
            post("/over", "0123456789abcdefg"),
            (post_chunked(port, "/over-chunked", "0123456789abcdefg"), String::new()),
            (post_chunked(port, "/chunked", "0123456789abcdef"), String::new()),
        ];
        let (code, out, err) = server.stop();
        (answers.into_iter().map(|(status, _)| status).collect::<Vec<u16>>(), code, out, err.replace("ready\n", ""))
    });
    let (statuses, code, out, err) = seen;
    assert_eq!(statuses, [200, 413, 413, 200]);
    // The handler ran for the two bodies within the limit and for no other.
    assert_eq!(out, "listening\nhit /at-limit\nhit /chunked\nstopped\n");
    assert_eq!((code, err.as_str()), (Some(0), ""));
}

#[cfg_attr(debug_assertions, ignore = "serve net is release-only (CI: release-shape job)")]
#[test]
fn a_handler_that_answers_after_request_timeout_ms_is_answered_503_on_native_and_the_embedded_lane() {
    let seen = on_both(&["127.0.0.1", "1024", "500", "4"], |server| {
        let port = server.port;
        let start = Instant::now();
        let nap = get_text(port, "/nap");
        let answered_in = start.elapsed();
        // The handler's own answer, 1.5 s after accept, is dropped: the 503
        // came at the timeout, not when the handler returned.
        assert!(answered_in < Duration::from_millis(1400), "wasm={}: the 503 waited for the handler ({answered_in:?})", server.wasm);
        // The nap is still running on the embedded lane (one request at a
        // time); the next request is answered once it has ended.
        std::thread::sleep(Duration::from_millis(1500));
        let quick = get_text(port, "/quick");
        let (code, out, _) = server.stop();
        (nap.0, quick, code, out)
    });
    assert_eq!(seen, (503, (200, "ok /quick 0".to_string()), Some(0), "listening\nhit /nap\nhit /quick\nstopped\n".to_string()));
}

/// An address of this machine other than `127.0.0.1`: the one a route to
/// another network leaves from, or on Linux — where all of 127.0.0.0/8 is the
/// loopback interface — `127.0.0.2`.
fn another_local_address() -> Option<String> {
    let routed = std::net::UdpSocket::bind("0.0.0.0:0")
        .and_then(|s| s.connect("192.0.2.1:9").and_then(|_| s.local_addr()))
        .ok()
        .map(|a| a.ip().to_string())
        .filter(|a| a != "127.0.0.1" && a != "0.0.0.0");
    routed.or_else(|| cfg!(target_os = "linux").then(|| "127.0.0.2".to_string()))
}

#[cfg_attr(debug_assertions, ignore = "serve net is release-only (CI: release-shape job)")]
#[test]
fn host_is_the_address_bound_and_http_serve_stays_on_every_interface() {
    let other = another_local_address();
    // Without a second address the "not reached" half below would pass for
    // any listener: Linux always has one, so there it is required.
    assert!(other.is_some() || !cfg!(target_os = "linux"), "no second local address to ask");
    let Some(other) = other else {
        eprintln!("host_is_the_address_bound: this machine has no address but 127.0.0.1; nothing asked");
        return;
    };
    let reach = |server: &Running, addr: &str| send_text(addr, server.port, "/x", None).map(|(status, _)| status).ok();
    for wasm in [false, true] {
        // `host: "127.0.0.1"`: loopback only.
        let server = run_fixture(&fixture(), wasm, &["127.0.0.1", "1024", "5000", "4"]);
        assert_eq!(reach(&server, "127.0.0.1"), Some(200), "wasm={wasm}");
        assert_eq!(reach(&server, &other), None, "wasm={wasm}: a listener on 127.0.0.1 answered at {other}");
        assert_eq!(server.stop().0, Some(0), "wasm={wasm}");
        // `http.serve_limits()`'s host, "0.0.0.0": every IPv4 interface.
        let server = run_fixture(&fixture(), wasm, &["0.0.0.0", "1024", "5000", "4"]);
        assert_eq!(reach(&server, "127.0.0.1"), Some(200), "wasm={wasm}");
        assert_eq!(reach(&server, &other), Some(200), "wasm={wasm}: a listener on 0.0.0.0 did not answer at {other}");
        assert_eq!(server.stop().0, Some(0), "wasm={wasm}");
        // `http.serve(port, app)` is that default: it stays reachable from
        // outside the machine (C-367).
        let plain = Path::new(env!("CARGO_MANIFEST_DIR")).join("spec/serve_cross/http_serve_concurrent.almd");
        let server = run_fixture(&plain, wasm, &[]);
        assert_eq!(send_text(&other, server.port, "/fast", None).ok(), Some((200, "fast".to_string())), "wasm={wasm}: http.serve at {other}");
        assert_eq!(server.stop().0, Some(0), "wasm={wasm}");
    }
}

#[cfg_attr(debug_assertions, ignore = "serve net is release-only (CI: release-shape job)")]
#[test]
fn a_host_that_is_not_an_address_aborts_as_a_bind_failure_on_native_and_the_embedded_lane() {
    // A name is not resolved, and neither is text that only looks like an
    // address.
    // The refused host is an error text's operand: a character that would
    // reorder the line is written as its escape (C-418).
    for (host, quoted) in
        [("localhost", "\"localhost\""), ("127.0.0.1:80", "\"127.0.0.1:80\""), ("a b", "\"a b\""), ("", "\"\""), ("a\u{202e}b", "\"a\\u{202e}b\"")]
    {
        let seen = on_both(&[host, "1024", "5000", "4"], |server| {
            let port = server.port;
            let (code, out, err) = server.ended();
            // Nothing was served: the port is not bound.
            assert!(TcpStream::connect(("127.0.0.1", port)).is_err(), "wasm: a listener is up on {port}");
            (code, out, err)
        });
        // main printed its first line and never reached the one after the call.
        assert_eq!(seen, (Some(1), "listening\n".to_string(), format!("ready\nError: bind failed: the host is not an IP address: {quoted}\n")), "host {host:?}");
    }
}

/// `serve_with_limits` is `serve` under limits: natively it runs its handlers
/// at once, up to `max_in_flight` (C-474).
#[cfg_attr(debug_assertions, ignore = "serve net is release-only (CI: release-shape job)")]
#[test]
fn serve_with_limits_runs_handlers_at_once_natively() {
    let server = run_fixture(&fixture(), false, &["127.0.0.1", "1024", "10000", "4"]);
    let port = server.port;
    let start = Instant::now();
    let nap = std::thread::spawn(move || (get_text(port, "/nap"), start.elapsed()));
    std::thread::sleep(Duration::from_millis(300));
    let quick = get_text(port, "/quick");
    let quick_at = start.elapsed();
    let (nap, nap_at) = nap.join().expect("the /nap client");
    assert_eq!((quick, nap), ((200, "ok /quick 0".to_string()), (200, "ok /nap 0".to_string())));
    assert!(quick_at < nap_at && quick_at < Duration::from_millis(1200), "/quick at {quick_at:?}, /nap at {nap_at:?}");
    assert_eq!(server.stop().0, Some(0));
}
