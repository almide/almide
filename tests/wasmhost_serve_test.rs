//! A component served on an address (#5138, ADR-0043): a served Almide program
//! is the guest, a WASI 0.3 `wasi:http` handler, and the host that serves it
//! runs natively and compiled to wasm (the embedded host). The same requests
//! are answered the same on both; what differs is declared: natively as many
//! questions are answered at once as there are threads, each with a policy of
//! its own. (A 0.2 handler: crates/almide-wasm-run/tests/wasmhost_serve.rs.)
#![cfg(unix)]
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

fn almide() -> String {
    std::env::var("ALMIDE_BIN").unwrap_or_else(|_| env!("CARGO_BIN_EXE_almide").to_string())
}

/// Asks for `http:/` and the path it was asked for, and says what came back.
const GUEST: &str = r#"import http

effect fn main() -> Unit = http.serve(8080, (req) =>
  if http.path(req) == "/" then http.response(200, "${http.method(req)} [${http.body(req)}]")
  else match http.get("http:/${http.path(req)}") {
    ok(body) => http.response(200, body),
    err(_) => http.response(502, "refused"),
  })
"#;

const HOST: &str = r#"import env
import fs
import wasmhost

effect fn request(r: wasmhost.GuestRequest) -> wasmhost.GuestReply = match r.host {
  "answer.test" => Answer(wasmhost.GuestResponse { status: 200, headers: [], body: bytes.from_string("answered ${r.path}") }),
  "slow.test" => {
    env.sleep_ms(if r.path == "/long" then 4000 else 300)
    Answer(wasmhost.GuestResponse { status: 200, headers: [], body: bytes.from_string("slow") })
  },
  "fails.test" => err("the hook failed")!,
  "forward.test" => Forward(wasmhost.GuestForward { addresses: ["127.0.0.1"], headers: r.headers, keep: true }),
  _ => Refuse,
}

effect fn sent(r: wasmhost.GuestRequest, s: wasmhost.GuestSent) -> Unit = match s {
  Received(a) => println("sent ${r.host}${r.path}: ${a.status} from ${a.address} [${bytes.to_string_lossy(a.body ?? bytes.new())}]"),
  NotSent(_) => println("not sent ${r.host}"),
}

fn policy() -> wasmhost.GuestPolicy = {
  sockets: false,
  lookups: false,
  socket: (_, _, _) => wasmhost.Deny,
  lookup: (_) => none,
  request: request,
  sent: sent,
}

// The answers as a parameter: the threads of a wrapper's serve build their
// own from the expression its caller wrote.
effect fn publish(site: wasmhost.GuestSite, answers: wasmhost.GuestAnswers) -> Unit = wasmhost.serve(site, answers)!

effect fn main() -> Unit = {
  let site = wasmhost.listen(fs.read_bytes("guest.wasm")!, wasmhost.GuestCommand { timeout_ms: 5000 }, wasmhost.GuestService { port: 0 })!
  println("${site.port}")
  if env.get("WRAPPED") == some("yes") then publish(site, wasmhost.answers(policy()))!
  else wasmhost.serve(site, wasmhost.answers(policy()))!
  println("stopped")
  if env.get("WAITS") == some("yes") then env.sleep_ms(20000) else ()
  match wasmhost.serve(site, wasmhost.answers(policy())) {
    ok(_) => println("served again"),
    err(e) => println(e),
  }
}
"#;

fn run(dir: &Path, args: &[&str]) {
    let out = Command::new(almide()).args(args).current_dir(dir).output().expect("run almide");
    assert!(out.status.success(), "almide {args:?}:\n{}", String::from_utf8_lossy(&out.stderr));
}

fn ask(port: u16, path: &str) -> String {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connects");
    stream.set_read_timeout(Some(Duration::from_secs(30))).expect("a deadline");
    write!(stream, "POST {path} HTTP/1.1\r\nhost: guest.test\r\nconnection: close\r\ncontent-length: 4\r\n\r\nbody").expect("sends");
    let mut answer = String::new();
    stream.read_to_string(&mut answer).expect("an answer");
    let (head, body) = answer.split_once("\r\n\r\n").expect("a head");
    let status = head.split(' ').nth(1).expect("a status");
    // The body is sized or chunked by the server's choice: its words only.
    let body: Vec<&str> = if head.to_lowercase().contains("chunked") { body.lines().skip(1).step_by(2).collect() } else { vec![body] };
    format!("{status} {}", body.concat())
}

/// Answers every connection "up", whatever it is asked.
fn upstream() -> u16 {
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("binds");
    let port = listener.local_addr().expect("bound").port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.expect("accepts");
            let mut asked = [0u8; 4096];
            let _ = stream.read(&mut asked);
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\nup");
        }
    });
    port
}

/// The host, its port, and what it goes on to write.
struct Host {
    child: Child,
    port: u16,
    said: BufReader<std::process::ChildStdout>,
}

impl Host {
    fn start(mut command: Command, dir: &Path) -> Host {
        let mut child = command.current_dir(dir).stdout(Stdio::piped()).spawn().expect("starts the host");
        let mut said = BufReader::new(child.stdout.take().expect("its stdout"));
        let mut first = String::new();
        said.read_line(&mut first).expect("its port");
        let port = first.trim().parse().unwrap_or_else(|_| panic!("not a port: {first:?}"));
        Host { child, port, said }
    }

    fn signal(&self, name: &str) {
        assert!(Command::new("kill").args([name, &self.child.id().to_string()]).status().expect("kill").success());
    }

    /// The exit code, and the rest of what it wrote.
    fn ended(mut self) -> (Option<i32>, String) {
        let mut rest = String::new();
        self.said.read_to_string(&mut rest).expect("the rest");
        (self.child.wait().expect("ends").code(), rest)
    }

    /// A stop signal, then the rest of what it wrote.
    fn stop(mut self) -> String {
        self.signal("-TERM");
        let mut rest = String::new();
        self.said.read_to_string(&mut rest).expect("the rest");
        assert!(self.child.wait().expect("ends").success());
        rest
    }
}

/// What every way to run the host answers alike; the time four slow
/// questions asked at once took.
fn check(host: Host, upstream: u16) -> Duration {
    let port = host.port;
    assert_eq!(ask(port, "/"), "200 POST [body]");
    assert_eq!(ask(port, "/answer.test/a/b"), "200 answered /a/b");
    assert_eq!(ask(port, "/refused.test/"), "502 refused");
    assert_eq!(ask(port, "/fails.test/"), "502 refused");
    assert_eq!(ask(port, &format!("/forward.test:{upstream}/x")), "200 up");
    let began = Instant::now();
    std::thread::scope(|scope| {
        let asking: Vec<_> = (0..4).map(|_| scope.spawn(|| ask(port, "/slow.test/"))).collect();
        for one in asking {
            assert_eq!(one.join().expect("answered"), "200 slow");
        }
    });
    let took = began.elapsed();
    assert_eq!(
        host.stop(),
        format!("sent forward.test/x: 200 from 127.0.0.1 [up]\nstopped\nwasmhost.serve: this site is served already\n")
    );
    took
}

/// What a stop signal does, as for `http.serve` (C-367): the first drains, a
/// second ends the program with exit 1, its stdout written, whether it comes
/// while a request is still in flight or after `serve` has returned.
fn check_signals(start: &dyn Fn() -> Host) {
    for signal in ["-TERM", "-INT"] {
        let host = start();
        host.signal(signal);
        // `serve` has returned when the port refuses.
        while TcpStream::connect(("127.0.0.1", host.port)).is_ok() {
            std::thread::sleep(Duration::from_millis(10));
        }
        std::thread::sleep(Duration::from_millis(500));
        let began = Instant::now();
        host.signal(signal);
        assert_eq!(host.ended(), (Some(1), "stopped\n".to_string()), "{signal} after serve returned");
        assert!(began.elapsed() < Duration::from_secs(5), "{signal}: {:?}", began.elapsed());
    }
    let host = start();
    let (port, began) = (host.port, Instant::now());
    let asking = std::thread::spawn(move || std::panic::catch_unwind(|| ask(port, "/slow.test/long")));
    std::thread::sleep(Duration::from_millis(500));
    host.signal("-TERM");
    std::thread::sleep(Duration::from_millis(300));
    host.signal("-TERM");
    assert_eq!(host.ended(), (Some(1), String::new()), "a second signal while a request is in flight");
    assert!(began.elapsed() < Duration::from_millis(3500), "{:?}", began.elapsed());
    let _ = asking.join();
}

#[test]
fn a_served_component_is_answered_and_stopped_alike_natively_and_on_the_embedded_host() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("guest.almd"), GUEST).expect("write");
    std::fs::write(dir.path().join("host.almd"), HOST).expect("write");
    run(dir.path(), &["build", "guest.almd", "--target", "wasm", "-o", "guest.wasm"]);
    run(dir.path(), &["build", "host.almd", "-o", "host"]);
    let upstream = upstream();
    for wrapped in ["no", "yes"] {
        let mut native = Command::new(dir.path().join("host"));
        native.env("WRAPPED", wrapped);
        let took = check(Host::start(native, dir.path()), upstream);
        assert!(took < Duration::from_millis(1100), "natively four questions are answered side by side: {took:?}");
    }
    let mut embedded = Command::new(almide());
    embedded.args(["run", "host.almd", "--target", "wasm"]);
    check(Host::start(embedded, dir.path()), upstream);
    check_signals(&|| {
        let mut native = Command::new(dir.path().join("host"));
        native.env("WAITS", "yes");
        Host::start(native, dir.path())
    });
    check_signals(&|| {
        let mut embedded = Command::new(almide());
        embedded.args(["run", "host.almd", "--target", "wasm"]).env("WAITS", "yes");
        Host::start(embedded, dir.path())
    });
    // A signal the program was started with ignored stays ignored.
    let mut ignoring = Command::new("sh");
    ignoring.args(["-c", "trap '' INT; exec ./host"]);
    let host = Host::start(ignoring, dir.path());
    host.signal("-INT");
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(ask(host.port, "/"), "200 POST [body]");
    host.stop();
}

/// The served expression is evaluated on each thread, so it reads no local.
#[test]
fn answers_that_read_a_local_are_refused_at_the_call() {
    let dir = tempfile::tempdir().expect("tempdir");
    let source = HOST.replace("  println(\"${site.port}\")\n", "  let chosen = policy()\n").replacen("publish(site, wasmhost.answers(policy()))", "publish(site, wasmhost.answers(chosen))", 1);
    std::fs::write(dir.path().join("host.almd"), source).expect("write");
    let out = Command::new(almide()).args(["check", "host.almd"]).current_dir(dir.path()).output().expect("run almide");
    let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(!out.status.success() && said.contains("E095"), "{said}");
}
