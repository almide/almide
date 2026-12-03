//! Requests in flight at once (#2665, ADR-0020 §5.5, C-474). The server
//! fixture `spec/serve_cross/http_serve_concurrent.almd` never exits, so no
//! generic runner executes it: this driver starts it natively and on the
//! embedded lane (`almide run --target wasm`), waits for its "ready" line and
//! sends requests, several at once.
//!
//! - natively the handler runs for the requests in flight at once, each on a
//!   worker thread with an app instance of its own: a `/fast` sent while a
//!   `/slow` sleeps is answered first. On the embedded lane one instance
//!   runs one request at a time; the answers are the same;
//! - what requests share is what a `kv` store keeps: 64 `/hit` in flight
//!   together, each adding one, leave 64 on both lanes and answer 1..=64;
//! - stdout is one buffer for the process: no line a request prints is split
//!   by another request's, each request's lines keep their order, and every
//!   line is in the file by the time the server has stopped;
//! - two workers do not draw the same random stream.
//!
//! The fixture renders on the certified native route (`server_command`
//! asserts it). The standard route writes the worker's app factory in its own
//! way (crates/almide-codegen pass_instance_factory.rs), so the shapes only it
//! serves — a fn that serves its parameter, a router held in a top-level
//! `let` — are started here too.

#![cfg(unix)]
#![allow(dead_code)]

include!("http_serve_test_parts/driver.rs");

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("spec/serve_cross/http_serve_concurrent.almd")
}

/// When `/fast`, sent 300 ms after `/slow`, and `/slow` itself were answered,
/// counted from the moment `/slow` was sent.
fn slow_then_fast(port: u16) -> (Duration, Duration) {
    let start = Instant::now();
    let slow = std::thread::spawn(move || {
        let answer = get_text(port, "/slow");
        (answer, start.elapsed())
    });
    std::thread::sleep(Duration::from_millis(300));
    let fast = get_text(port, "/fast");
    let fast_at = start.elapsed();
    let (slow, slow_at) = slow.join().expect("the /slow client");
    assert_eq!(fast, (200, "fast".to_string()));
    assert_eq!(slow, (200, "slow".to_string()));
    (fast_at, slow_at)
}

#[cfg_attr(debug_assertions, ignore = "serve net is release-only (CI: release-shape job)")]
#[test]
fn a_fast_request_sent_during_a_slow_one_is_answered_first_natively() {
    let native = run_fixture(&fixture(), false, &[]);
    let (fast_at, slow_at) = slow_then_fast(native.port);
    assert!(fast_at < slow_at, "/fast was answered at {fast_at:?}, after /slow at {slow_at:?}");
    assert!(fast_at < Duration::from_millis(1500), "/fast waited for the sleeping /slow: answered at {fast_at:?}");
    assert!(slow_at >= Duration::from_millis(2000), "/slow sleeps 2 s, answered at {slow_at:?}");
    assert_eq!(native.stop().0, Some(0));
    // The embedded lane answers the same; when is not promised there (one
    // instance, one request at a time).
    let lane = run_fixture(&fixture(), true, &[]);
    slow_then_fast(lane.port);
    assert_eq!(lane.stop().0, Some(0));
}

#[cfg_attr(debug_assertions, ignore = "serve net is release-only (CI: release-shape job)")]
#[test]
fn sixty_four_requests_in_flight_together_each_adding_one_leave_sixty_four_on_native_and_the_embedded_lane() {
    for wasm in [false, true] {
        let server = run_fixture(&fixture(), wasm, &[]);
        let port = server.port;
        assert_eq!(get_text(port, "/count"), (200, "0".to_string()), "wasm={wasm}: a fresh store");
        let clients: Vec<_> = (0..64).map(|_| std::thread::spawn(move || get_text(port, "/hit"))).collect();
        let mut counts: Vec<i64> = clients
            .into_iter()
            .map(|c| {
                let (status, body) = c.join().expect("a /hit client");
                assert_eq!(status, 200, "wasm={wasm}: /hit answered {body:?}");
                body.parse().unwrap_or_else(|_| panic!("wasm={wasm}: /hit answered {body:?}"))
            })
            .collect();
        counts.sort_unstable();
        // Each add is atomic: no two requests read the same count.
        assert_eq!(counts, (1..=64).collect::<Vec<i64>>(), "wasm={wasm}");
        assert_eq!(get_text(port, "/count"), (200, "64".to_string()), "wasm={wasm}");
        assert_eq!(server.stop().0, Some(0), "wasm={wasm}");
    }
}

#[cfg_attr(debug_assertions, ignore = "serve net is release-only (CI: release-shape job)")]
#[test]
fn lines_printed_by_requests_in_flight_together_are_never_split_and_keep_each_requests_order() {
    const TAGS: [&str; 8] = ["a", "b", "c", "d", "e", "f", "g", "h"];
    for wasm in [false, true] {
        let server = run_fixture(&fixture(), wasm, &[]);
        let port = server.port;
        let clients: Vec<_> = TAGS.iter().map(|tag| std::thread::spawn(move || get_text(port, &format!("/log/{tag}")))).collect();
        for c in clients {
            assert_eq!(c.join().expect("a /log client"), (200, "logged".to_string()), "wasm={wasm}");
        }
        let (code, out, _) = server.stop();
        assert_eq!(code, Some(0), "wasm={wasm}");
        // Every line is one request's whole line, and the file ends at a line end.
        assert!(out.ends_with('\n'), "wasm={wasm}: stdout stops inside a line");
        let mut next = std::collections::BTreeMap::new();
        for line in out.lines() {
            let mut words = line.splitn(3, ' ');
            let (tag, i, filler) = (words.next().unwrap_or(""), words.next().unwrap_or(""), words.next().unwrap_or(""));
            assert!(TAGS.contains(&tag) && filler == tag.repeat(64), "wasm={wasm}: a split or foreign line: {line:?}");
            let expected = next.entry(tag.to_string()).or_insert(0usize);
            assert_eq!(i.parse::<usize>().ok(), Some(*expected), "wasm={wasm}: `{tag}` lines out of order at {line:?}");
            *expected += 1;
        }
        // Nothing was lost: 40 lines of each of the 8 requests.
        assert_eq!(next.len(), TAGS.len(), "wasm={wasm}: {next:?}");
        assert!(next.values().all(|n| *n == 40), "wasm={wasm}: {next:?}");
    }
}

#[cfg_attr(debug_assertions, ignore = "serve net is release-only (CI: release-shape job)")]
#[test]
fn two_workers_draw_different_random_streams() {
    // The first two requests of a fresh server, in flight together (each
    // sleeps 300 ms first): two workers, each drawing from its own start.
    let server = run_fixture(&fixture(), false, &[]);
    let port = server.port;
    let clients: Vec<_> = (0..2).map(|_| std::thread::spawn(move || get_text(port, "/rand"))).collect();
    let draws: Vec<(u16, String)> = clients.into_iter().map(|c| c.join().expect("a /rand client")).collect();
    assert!(draws.iter().all(|(status, body)| *status == 200 && body.split(' ').count() == 8), "{draws:?}");
    assert_ne!(draws[0].1, draws[1].1, "two workers drew the same eight numbers");
    assert_eq!(server.stop().0, Some(0));
}

/// A serve program the certified route does not render, built as written:
/// the standard route's own factory lowering serves it.
fn standard_route_server(source: &str) -> Running {
    let dir = tempfile::tempdir().expect("program directory");
    let program = dir.path().join("app.almd");
    std::fs::write(&program, source).expect("write the program");
    let app = dir.path().join("server");
    let built = Command::new(almide_bin()).arg("build").arg(&program).arg("-o").arg(&app)
        .env("ALMIDE_VERIFIED_DEBUG", "1").output().expect("almide runs");
    let log = String::from_utf8_lossy(&built.stderr).into_owned();
    assert!(built.status.success(), "{log}");
    // The shape is here to exercise the standard route: one the certified
    // route starts rendering belongs in the fixture instead.
    assert!(!log.contains("native: v1 trust-spine render"), "the certified route rendered this program:\n{source}");
    let port = free_port();
    let streams = tempfile::tempdir().expect("stream directory");
    let stream = |name: &str| std::fs::File::create(streams.path().join(name)).expect("stream file");
    let mut c = Command::new(&app);
    c.arg(port.to_string()).process_group(0).stdin(Stdio::null()).stdout(stream("out")).stderr(stream("err"));
    let child = c.spawn().expect("the server starts");
    let running = Running { child, port, wasm: false, dir: streams, _build: Some(dir) };
    let deadline = Instant::now() + Duration::from_secs(60);
    while !std::fs::read_to_string(running.dir.path().join("err")).unwrap_or_default().lines().any(|l| l == "ready") {
        assert!(Instant::now() < deadline, "no ready line");
        std::thread::sleep(Duration::from_millis(50));
    }
    running
}

const HANDLER: &str = r#"import env
import http

effect fn handle(req: HttpRequest) -> HttpResponse = match http.path(req) {
  "/slow" => {
    env.sleep_ms(2000)
    http.response(200, "slow")
  },
  _ => http.response(200, "fast"),
}
"#;

/// The serve call's app is a parameter (`serve_on`, twice removed in
/// `through`), the fn held as a value, or a router in a top-level `let`: the
/// factory is offered where the served expression stands and found by the
/// serve call that is handed that very app.
#[cfg_attr(debug_assertions, ignore = "serve net is release-only (CI: release-shape job)")]
#[test]
fn a_fn_that_serves_its_parameter_runs_handlers_at_once_on_the_standard_route() {
    let mains = [
        r#"
effect fn serve_on(port: Int, h: HttpHandler) -> Unit = http.serve(port, h)!

effect fn through(h: HttpHandler, port: Int) -> Unit = serve_on(port, h)!

effect fn main() -> Unit = {
  let port = int.parse(env.args() |> list.get(0) ?? "0") ?? 0
  eprintln("ready")
  through((req) => handle(req)!, port)!
}
"#,
        r#"
effect fn main() -> Unit = {
  let port = int.parse(env.args() |> list.get(0) ?? "0") ?? 0
  let serve = http.serve_with_limits
  eprintln("ready")
  serve(port, handle, http.serve_limits())!
}
"#,
        r#"
let app = http.router([http.route("GET /slow", handle), http.route("GET /fast", handle)])

effect fn main() -> Unit = {
  let port = int.parse(env.args() |> list.get(0) ?? "0") ?? 0
  eprintln("ready")
  http.serve(port, app!)!
}
"#,
    ];
    for main in mains {
        let server = standard_route_server(&format!("{HANDLER}{main}"));
        let (fast_at, slow_at) = slow_then_fast(server.port);
        assert!(fast_at < slow_at && fast_at < Duration::from_millis(1500), "/fast at {fast_at:?}, /slow at {slow_at:?}:\n{main}");
        assert_eq!(server.stop().0, Some(0), "{main}");
    }
}
