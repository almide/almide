//! A component served on an address (#5138, `wasmhost_core::{listen, serve}`)
//! with a WASI 0.2 handler, which nothing in this tree compiles to: the guest
//! is a core module written out here and wrapped by wit-component. The 0.3
//! handler is a served Almide program (tests/wasmhost_serve_test.rs).
use almide_rt_core::wasmhost_core as engine;
use std::io::{Read, Write};

const IO: &str = "package wasi:io@0.2.0;
interface error { resource error; }
interface streams {
  use error.{error};
  variant stream-error { last-operation-failed(error), closed }
  resource output-stream {
    blocking-write-and-flush: func(contents: list<u8>) -> result<_, stream-error>;
  }
}";

const HTTP: &str = "package wasi:http@0.2.0;
interface types {
  use wasi:io/streams@0.2.0.{output-stream};
  record DNS-error-payload {
    rcode: option<string>,
    info-code: option<u16>,
  }
  record TLS-alert-received-payload {
    alert-id: option<u8>,
    alert-message: option<string>,
  }
  record field-size-payload {
    field-name: option<string>,
    field-size: option<u32>,
  }
  variant error-code {
    DNS-timeout,
    DNS-error(DNS-error-payload),
    destination-not-found,
    destination-unavailable,
    destination-IP-prohibited,
    destination-IP-unroutable,
    connection-refused,
    connection-terminated,
    connection-timeout,
    connection-read-timeout,
    connection-write-timeout,
    connection-limit-reached,
    TLS-protocol-error,
    TLS-certificate-error,
    TLS-alert-received(TLS-alert-received-payload),
    HTTP-request-denied,
    HTTP-request-length-required,
    HTTP-request-body-size(option<u64>),
    HTTP-request-method-invalid,
    HTTP-request-URI-invalid,
    HTTP-request-URI-too-long,
    HTTP-request-header-section-size(option<u32>),
    HTTP-request-header-size(option<field-size-payload>),
    HTTP-request-trailer-section-size(option<u32>),
    HTTP-request-trailer-size(field-size-payload),
    HTTP-response-incomplete,
    HTTP-response-header-section-size(option<u32>),
    HTTP-response-header-size(field-size-payload),
    HTTP-response-body-size(option<u64>),
    HTTP-response-trailer-section-size(option<u32>),
    HTTP-response-trailer-size(field-size-payload),
    HTTP-response-transfer-coding(option<string>),
    HTTP-response-content-coding(option<string>),
    HTTP-response-timeout,
    HTTP-upgrade-failed,
    HTTP-protocol-error,
    loop-detected,
    configuration-error,
    internal-error(option<string>),
  }
  resource fields { constructor(); }
  resource incoming-request { }
  resource outgoing-body {
    write: func() -> result<output-stream>;
    finish: static func(this: outgoing-body, trailers: option<fields>) -> result<_, error-code>;
  }
  resource outgoing-response {
    constructor(headers: fields);
    body: func() -> result<outgoing-body>;
  }
  resource response-outparam {
    set: static func(param: response-outparam, response: result<outgoing-response, error-code>);
  }
}
interface incoming-handler {
  use types.{incoming-request, response-outparam};
  handle: func(request: incoming-request, response-out: response-outparam);
}
world proxy { import types; export incoming-handler; }";

/// Answers how many requests this instance has had, as one digit.
const COUNTS: &str = r#"
    (global.set $had (i32.add (global.get $had) (i32.const 1)))
    (i32.store8 (i32.const 64) (i32.add (i32.const 48) (global.get $had)))
    (local.set $response (call $response_new (call $fields_new)))
    (call $response_body (local.get $response) (i32.const 0))
    (local.set $body (i32.load (i32.const 4)))
    (call $set (local.get 1) (i32.const 0) (local.get $response) (i32.const 0) (i64.const 0) (i32.const 0) (i32.const 0) (i32.const 0) (i32.const 0))
    (call $body_write (local.get $body) (i32.const 0))
    (local.set $stream (i32.load (i32.const 4)))
    (call $write (local.get $stream) (i32.const 64) (i32.const 1) (i32.const 0))
    (call $stream_drop (local.get $stream))
    (call $finish (local.get $body) (i32.const 0) (i32.const 0) (i32.const 128))"#;

/// Computes until it is stopped.
const SPINS: &str = "(loop $again (br $again))";

fn handler(handle: &str) -> Vec<u8> {
    handler_with("", handle)
}

fn handler_with(besides: &str, handle: &str) -> Vec<u8> {
    let core = format!(
        r#"(module
  (import "wasi:http/types@0.2.0" "[constructor]fields" (func $fields_new (result i32)))
  (import "wasi:http/types@0.2.0" "[constructor]outgoing-response" (func $response_new (param i32) (result i32)))
  (import "wasi:http/types@0.2.0" "[method]outgoing-response.body" (func $response_body (param i32 i32)))
  (import "wasi:http/types@0.2.0" "[method]outgoing-body.write" (func $body_write (param i32 i32)))
  (import "wasi:http/types@0.2.0" "[static]outgoing-body.finish" (func $finish (param i32 i32 i32 i32)))
  (import "wasi:http/types@0.2.0" "[static]response-outparam.set" (func $set (param i32 i32 i32 i32 i64 i32 i32 i32 i32)))
  (import "wasi:io/streams@0.2.0" "[method]output-stream.blocking-write-and-flush" (func $write (param i32 i32 i32 i32)))
  (import "wasi:io/streams@0.2.0" "[resource-drop]output-stream" (func $stream_drop (param i32)))
  (memory (export "memory") 1)
  (global $had (mut i32) (i32.const 0))
  (global $free (mut i32) (i32.const 1024))
  {besides}
  (func (export "cabi_realloc") (param i32 i32 i32 i32) (result i32)
    (local $at i32)
    (local.set $at (i32.and (i32.add (global.get $free) (i32.const 7)) (i32.const -8)))
    (global.set $free (i32.add (local.get $at) (local.get 3)))
    (local.get $at))
  (func (export "wasi:http/incoming-handler@0.2.0#handle") (param i32 i32)
    (local $response i32) (local $body i32) (local $stream i32)
    {handle}))"#
    );
    let mut core = wat::parse_str(core).expect("the core module");
    let mut resolve = wit_parser::Resolve::default();
    resolve.push_str("io.wit", IO).expect("io.wit");
    let package = resolve.push_str("http.wit", HTTP).expect("http.wit");
    let world = resolve.select_world(&[package], Some("proxy")).expect("the world");
    wit_component::embed_component_metadata(&mut core, &resolve, world, wit_component::StringEncoding::UTF8, false).expect("embeds");
    wit_component::ComponentEncoder::default().module(&core).expect("a module").encode().expect("a component")
}

fn settings(timeout_ms: i64) -> engine::Settings {
    engine::Settings::from_operands(engine::Operands {
        args: Vec::new(),
        env: Vec::new(),
        inherit_stdin: false,
        given_stdin: false,
        stdin: Vec::new(),
        capture: 0,
        dirs: Vec::new(),
        memory_bytes: 0,
        fuel: 0,
        timeout_ms,
        compiled_dir: String::new(),
        compiled_readonly: false,
    })
}

fn at(host: &str, port: i64, keep_alive: bool) -> engine::Address {
    engine::Address { host: host.to_string(), port, keep_alive, max_in_flight: 0 }
}

/// Serves `wasm` for as long as the answer is held, and the port.
fn served(wasm: &[u8], timeout_ms: i64, keep_alive: bool, max_in_flight: i64) -> (engine::Service, u16) {
    let site = engine::listen(wasm, settings(timeout_ms), &engine::Address { max_in_flight, ..at("127.0.0.1", 0, keep_alive) }).expect("listens");
    let port = site.port();
    (engine::serve(site, (false, false), engine::Signals { arrived: || 0, force: || {} }), port)
}

/// The whole of what `port` answers to `requests` sent on one connection.
fn exchange(port: u16, requests: &str) -> String {
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).expect("connects");
    stream.set_read_timeout(Some(std::time::Duration::from_secs(20))).expect("a deadline");
    stream.write_all(requests.as_bytes()).expect("sends");
    let mut answer = Vec::new();
    stream.read_to_end(&mut answer).expect("an answer and the end of the connection");
    String::from_utf8(answer).expect("text")
}

const ONE: &str = "GET / HTTP/1.1\r\nhost: guest.test\r\n\r\n";
const LAST: &str = "GET / HTTP/1.1\r\nhost: guest.test\r\nconnection: close\r\n\r\n";

#[test]
fn each_request_of_a_02_handler_has_an_instance_of_its_own() {
    let (_service, port) = served(&handler(COUNTS), 5000, false, 0);
    for _ in 0..3 {
        let answer = exchange(port, LAST);
        assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
        // The one digit is the first chunk.
        assert!(answer.contains("\r\n1\r\n1\r\n"), "{answer}");
    }
}

#[test]
fn a_connection_is_kept_only_when_it_is_asked_for() {
    let wasm = handler(COUNTS);
    let (_closing, port) = served(&wasm, 5000, false, 0);
    assert_eq!(exchange(port, ONE).matches("HTTP/1.1 200").count(), 1, "closed after one");
    let (_keeping, port) = served(&wasm, 5000, true, 0);
    assert_eq!(exchange(port, &format!("{ONE}{LAST}")).matches("HTTP/1.1 200").count(), 2, "both answered");
}

#[test]
fn a_request_past_its_deadline_is_answered_and_holds_up_no_other() {
    let (_service, port) = served(&handler(SPINS), 200, false, 0);
    let began = std::time::Instant::now();
    let answers: Vec<String> = std::thread::scope(|scope| {
        let asking: Vec<_> = (0..8).map(|_| scope.spawn(|| exchange(port, LAST))).collect();
        asking.into_iter().map(|one| one.join().expect("answered")).collect()
    });
    for answer in answers {
        assert!(answer.starts_with("HTTP/1.1 500"), "{answer}");
    }
    assert!(began.elapsed() < std::time::Duration::from_secs(5), "{:?}", began.elapsed());
}

#[test]
fn what_cannot_be_served_is_an_error_before_anything_listens() {
    let refused = |wasm: &[u8], host: &str| engine::listen(wasm, settings(0), &at(host, 0, false)).err().expect("refused");
    let module = wat::parse_str("(module)").expect("wat");
    assert!(refused(&module, "127.0.0.1").contains("a core module has no wasi:http handler"));
    let component = wat::parse_str("(component)").expect("wat");
    assert!(refused(&component, "127.0.0.1").contains("exports no wasi:http handler"));
    assert!(refused(&handler(COUNTS), "guest.test").contains("not an IP address"));
    // An address in use.
    let taken = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("binds");
    let port = i64::from(taken.local_addr().expect("bound").port());
    let error = engine::listen(&handler(COUNTS), settings(0), &at("127.0.0.1", port, false)).err().expect("refused");
    assert!(error.contains("cannot listen on"), "{error}");
}

/// One request in flight at a time: the others wait for its place, and those
/// that wait longer than a request may take are told so, the guest not asked.
#[test]
fn a_request_past_the_limit_waits_for_a_place_or_is_answered_503() {
    let (_service, port) = served(&handler(COUNTS), 5000, false, 1);
    std::thread::scope(|scope| {
        let asking: Vec<_> = (0..8).map(|_| scope.spawn(|| exchange(port, LAST))).collect();
        assert!(asking.into_iter().all(|one| one.join().expect("answered").starts_with("HTTP/1.1 200")));
    });
    let (_service, port) = served(&handler(SPINS), 300, false, 1);
    let answers: Vec<String> = std::thread::scope(|scope| {
        let asking: Vec<_> = (0..4).map(|_| scope.spawn(|| exchange(port, LAST))).collect();
        asking.into_iter().map(|one| one.join().expect("answered")).collect()
    });
    assert!(answers.iter().any(|answer| answer.starts_with("HTTP/1.1 503")), "{answers:?}");
    assert!(answers.iter().all(|answer| answer.starts_with("HTTP/1.1 50")), "{answers:?}");
    let error = engine::listen(&handler(COUNTS), settings(0), &engine::Address { max_in_flight: -1, ..at("127.0.0.1", 0, false) }).err().expect("refused");
    assert!(error.contains("-1 requests in flight is not a limit"), "{error}");
}

/// A client that does not finish a head is let go after ten seconds, a kept
/// connection with nothing on it too, and neither holds up another client.
#[test]
fn a_head_that_does_not_end_closes_its_connection() {
    let (_service, port) = served(&handler(COUNTS), 5000, true, 1);
    let began = std::time::Instant::now();
    std::thread::scope(|scope| {
        let silent = scope.spawn(|| exchange(port, ONE));
        let trickling = scope.spawn(|| exchange(port, "GET / HTTP/1.1\r\nhost: "));
        assert!(exchange(port, LAST).starts_with("HTTP/1.1 200"));
        assert!(began.elapsed() < std::time::Duration::from_secs(5), "{:?}", began.elapsed());
        assert!(silent.join().expect("let go").starts_with("HTTP/1.1 200"));
        let _ = trickling.join().expect("let go");
    });
    let took = began.elapsed().as_secs();
    assert!((9..15).contains(&took), "{took} s");
}

/// One request in flight, and its guest computes on after it has answered: the
/// next one has no place for as long as a request may take, and the one after
/// it has an instance of its own once that guest was stopped.
#[test]
fn a_guest_that_computes_on_keeps_its_place_until_it_is_stopped() {
    let (_service, port) = served(&handler(&format!("{COUNTS} {SPINS}")), 1500, false, 1);
    let began = std::time::Instant::now();
    assert!(exchange(port, LAST).starts_with("HTTP/1.1 200"));
    assert!(began.elapsed() < std::time::Duration::from_millis(1200), "answered at once: {:?}", began.elapsed());
    let beside = exchange(port, LAST);
    assert!(beside.starts_with("HTTP/1.1 503"), "it ran beside the first's guest after {:?}: {beside}", began.elapsed());
    assert!(exchange(port, LAST).starts_with("HTTP/1.1 200"));
    assert!(began.elapsed() < std::time::Duration::from_secs(5), "{:?}", began.elapsed());
}

/// A guest that never finishes being made takes no longer than a request may.
#[test]
fn an_instance_is_made_within_the_time_a_request_may_take() {
    let wasm = handler_with("(func $spin (loop $again (br $again))) (start $spin)", COUNTS);
    let (_service, port) = served(&wasm, 300, false, 1);
    let began = std::time::Instant::now();
    for _ in 0..3 {
        assert!(exchange(port, LAST).starts_with("HTTP/1.1 50"));
    }
    assert!(began.elapsed() < std::time::Duration::from_secs(5), "{:?}", began.elapsed());
}
