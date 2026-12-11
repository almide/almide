// The serve tests' shared driver: where the compiler is, a port no other
// server of these suites is handed, how a fixture is started on each leg, and
// one request on a fresh connection. `include!`d by the serve test files
// (http_serve_cross_test.rs, http_serve_concurrent_test.rs,
// http_serve_with_limits_test.rs); each is its own crate, so the items live
// here once.

#[allow(unused_imports)]
use std::io::{BufRead, BufReader, Read, Write};
#[allow(unused_imports)]
use std::net::{TcpListener, TcpStream};
#[allow(unused_imports)]
use std::os::unix::process::CommandExt;
#[allow(unused_imports)]
use std::path::{Path, PathBuf};
#[allow(unused_imports)]
use std::process::{Child, Command, Stdio};
#[allow(unused_imports)]
use std::time::{Duration, Instant};

fn almide_bin() -> String {
    if let Ok(bin) = std::env::var("ALMIDE_BIN") {
        return bin;
    }
    let cargo_bin = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/release/almide");
    if cargo_bin.exists() {
        return cargo_bin.to_str().expect("utf8 path").to_string();
    }
    "almide".to_string()
}

/// The ports the servers of this suite are handed: below every ephemeral
/// range (Linux starts at 32768, macOS at 49152), so no `bind(0)` and no
/// client connection anywhere in the run is given one of them.
const SERVER_PORTS: std::ops::Range<u32> = 20000..30000;

/// A port for one server, handed to no other server of this suite (#4605).
///
/// It used to be `bind(0)` then drop: the kernel could hand the same
/// ephemeral port to a second test (each test is its own process under
/// nextest) or to a fixture's own listener (`held` below), and a request
/// meant for one server reached the other — `GET /hello` answered by a
/// socket that closed without a byte. Ports now come from a counter in a
/// file every test process locks, below the ephemeral range, and a port is
/// handed out only when nothing is bound to it.
fn free_port() -> u16 {
    use std::io::Seek;
    let floor = ephemeral_floor();
    assert!(SERVER_PORTS.end <= floor, "server ports {SERVER_PORTS:?} reach the ephemeral range at {floor}");
    let path = std::env::temp_dir().join("almide-serve-cross-ports");
    let mut file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)
        .expect("open the port counter");
    file.lock().expect("lock the port counter");
    let mut text = String::new();
    file.read_to_string(&mut text).expect("read the port counter");
    let mut next: u32 = text.trim().parse().unwrap_or(0);
    let span = SERVER_PORTS.end - SERVER_PORTS.start;
    let port = (0..span)
        .map(|_| {
            let port = (SERVER_PORTS.start + next % span) as u16;
            next = next.wrapping_add(1);
            port
        })
        .find(|&port| TcpListener::bind(("0.0.0.0", port)).is_ok() && TcpListener::bind(("127.0.0.1", port)).is_ok())
        .expect("every server port is bound");
    file.set_len(0).expect("truncate the port counter");
    file.rewind().expect("rewind the port counter");
    file.write_all(next.to_string().as_bytes()).expect("write the port counter");
    port
}

/// The lowest port the kernel hands out for `bind(0)` or a client connection.
/// Unknown is refused: a floor that cannot be read is not assumed.
fn ephemeral_floor() -> u32 {
    if cfg!(target_os = "linux") {
        let range = std::fs::read_to_string("/proc/sys/net/ipv4/ip_local_port_range").expect("read the ephemeral port range");
        range.split_whitespace().next().and_then(|s| s.parse().ok()).expect("the ephemeral range's floor")
    } else {
        let out = Command::new("sysctl").args(["-n", "net.inet.ip.portrange.first"]).output().expect("sysctl runs");
        String::from_utf8_lossy(&out.stdout).trim().parse().expect("the ephemeral range's floor")
    }
}

/// What a fixture's native build must say about its renderer.
#[allow(dead_code)]
#[derive(Clone, Copy)]
enum NativeRender {
    /// The certified renderer: every fixture but the ones named below.
    Certified,
    /// The certified renderer refuses the fixture with this reason and the
    /// standard codegen builds it. The reason is pinned, so the day the
    /// refusal goes the fixture has to move back to `Certified`.
    Walled(&'static str),
}

// Keep compilation diagnostics out of the runtime transcript, and require
// the native leg to exercise the certified renderer for every fixture.
fn server_command(fixture: &Path, wasm: bool) -> (Command, Option<tempfile::TempDir>) {
    server_command_as(fixture, wasm, NativeRender::Certified)
}

/// [`server_command`] for a fixture whose native build is held to `render`.
fn server_command_as(fixture: &Path, wasm: bool, render: NativeRender) -> (Command, Option<tempfile::TempDir>) {
    if wasm {
        let mut cmd = Command::new(almide_bin());
        cmd.arg("run").arg(fixture).args(["--target", "wasm", "--"]);
        (cmd, None)
    } else {
        let dir = tempfile::tempdir().expect("server build directory");
        let app = dir.path().join("server");
        let built = Command::new(almide_bin()).arg("build").arg(fixture).arg("-o").arg(&app)
            .env("ALMIDE_VERIFIED_DEBUG", "1").output().unwrap();
        let said = String::from_utf8_lossy(&built.stderr);
        assert!(built.status.success(), "{said}");
        match render {
            NativeRender::Certified => assert!(said.contains("native: v1 trust-spine render"), "HTTP listener must use v1: {said}"),
            NativeRender::Walled(reason) => assert!(
                said.contains("verified native render walled") && said.contains(reason),
                "the certified renderer no longer refuses this fixture for {reason:?}: hold it to NativeRender::Certified\n{said}"
            ),
        }
        (Command::new(app), Some(dir))
    }
}

fn spawn_server(mut c: Command, _build_dir: Option<tempfile::TempDir>) -> Child {
    // Unix keeps the spawned executable alive after the temp directory drops.
    c.spawn().expect("almide runs")
}

fn kill_group(child: &mut Child) {
    // `-9 -- -<pgid>`, the one spelling both kills agree on (measured in
    // ubuntu:24.04): procps `kill -9 -<pgid>` exits 0 and kills NOTHING, and
    // `-s KILL -- -<pgid>` is a usage error there — either left the server
    // running and the wait below hung the CI job until its timeout.
    let group = Command::new("kill").args(["-9", "--", &format!("-{}", child.id())]).status();
    assert!(group.as_ref().is_ok_and(|s| s.success()), "could not kill the server's process group: {group:?}");
    let _ = child.kill();
    let _ = child.wait();
}

/// A connection to `port`, retried while the server binds (its "ready" line
/// is printed just before `http.serve`).
fn connect_when_bound(port: u16) -> TcpStream {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        match TcpStream::connect(("127.0.0.1", port)) {
            Ok(c) => return c,
            Err(e) => {
                assert!(Instant::now() < deadline, "server on {port} never accepted: {e}");
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }
}

/// One request on a fresh connection; the answer is everything up to the
/// server's close. Connection attempts retry while the server binds (its
/// "ready" line is printed just before `http.serve`).
fn ask(port: u16, raw: &[u8]) -> Vec<u8> {
    let mut conn = connect_when_bound(port);
    conn.set_read_timeout(Some(Duration::from_secs(60))).expect("timeout");
    conn.write_all(raw).expect("send request");
    let mut out = Vec::new();
    conn.read_to_end(&mut out).expect("read response to close");
    out
}

/// A server fixture running on one leg, its stdout and stderr in files — a
/// redirected stdout is the buffered one, so what the file holds after the
/// stop is what the program flushed.
#[allow(dead_code)]
struct Running {
    child: Child,
    port: u16,
    wasm: bool,
    dir: tempfile::TempDir,
    _build: Option<tempfile::TempDir>,
}

/// Starts `fixture` with `<port> <args…>` and waits for its "ready" line on
/// stderr. A leg that exits first (a bind failure) is handed back as it is. The
/// line comes before the bind, so a leg about to fail there can still be
/// running: [`Running::ended`] waits for it, where a [`Running::stop`] would
/// signal it.
#[allow(dead_code)]
fn run_fixture(fixture: &Path, wasm: bool, args: &[&str]) -> Running {
    let port = free_port();
    let dir = tempfile::tempdir().expect("stream directory");
    let (mut c, build) = server_command(fixture, wasm);
    c.arg(port.to_string()).args(args);
    let stream = |name: &str| std::fs::File::create(dir.path().join(name)).expect("stream file");
    c.process_group(0).stdin(Stdio::null()).stdout(stream("out")).stderr(stream("err"));
    let mut child = c.spawn().expect("the fixture starts");
    let deadline = Instant::now() + Duration::from_secs(180);
    loop {
        let err = std::fs::read_to_string(dir.path().join("err")).unwrap_or_default();
        if err.lines().any(|l| l == "ready") || child.try_wait().expect("poll the fixture").is_some() {
            break;
        }
        if Instant::now() > deadline {
            kill_group(&mut child);
            panic!("wasm={wasm}: no ready line within 180 s; stderr so far: {err:?}");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Running { child, port, wasm, dir, _build: build }
}

#[allow(dead_code)]
impl Running {
    /// One SIGTERM, then the exit: the exit code (`None` for a death by
    /// signal), stdout and stderr. A leg that does not stop within 60 s is
    /// killed and fails the test.
    fn stop(mut self) -> (Option<i32>, String, String) {
        let pid = self.child.id().to_string();
        if self.child.try_wait().expect("poll the fixture").is_none() {
            let sent = Command::new("kill").args(["-TERM", &pid]).status();
            assert!(sent.as_ref().is_ok_and(|s| s.success()), "wasm={}: could not signal the server: {sent:?}", self.wasm);
        }
        self.exit("did not stop within 60 s of SIGTERM")
    }

    /// The exit of a program that ends by itself, as [`Running::stop`] answers
    /// it, with nothing sent: the embedded lane takes some milliseconds to end
    /// after its last line, and a SIGTERM in them took its exit code (a death
    /// by signal, `None`). One still running after 60 s fails the test.
    fn ended(mut self) -> (Option<i32>, String, String) {
        self.exit("did not end by itself within 60 s")
    }

    fn exit(&mut self, late: &str) -> (Option<i32>, String, String) {
        let deadline = Instant::now() + Duration::from_secs(60);
        let status = loop {
            if let Some(status) = self.child.try_wait().expect("poll the fixture") {
                break status;
            }
            if Instant::now() > deadline {
                kill_group(&mut self.child);
                panic!("wasm={}: the server {late}", self.wasm);
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        let read = |name: &str| std::fs::read_to_string(self.dir.path().join(name)).unwrap_or_default();
        (status.code(), read("out"), read("err"))
    }
}

impl Drop for Running {
    /// A test that failed before its stop leaves no server behind.
    fn drop(&mut self) {
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = Command::new("kill").args(["-9", "--", &format!("-{}", self.child.id())]).status();
            let _ = self.child.wait();
        }
    }
}

/// One request to `addr:port` with `body` (a GET when it is `None`), on a
/// fresh connection: the status code and the body, or the connect error.
#[allow(dead_code)]
fn send_text(addr: &str, port: u16, path: &str, body: Option<&str>) -> std::io::Result<(u16, String)> {
    let mut conn = TcpStream::connect_timeout(&format!("{addr}:{port}").parse().expect("an address"), Duration::from_secs(5))?;
    conn.set_read_timeout(Some(Duration::from_secs(60)))?;
    let request = match body {
        Some(b) => format!("POST {path} HTTP/1.1\r\nHost: t\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{b}", b.len()),
        None => format!("GET {path} HTTP/1.1\r\nHost: t\r\nConnection: close\r\n\r\n"),
    };
    conn.write_all(request.as_bytes())?;
    let mut raw = Vec::new();
    conn.read_to_end(&mut raw)?;
    let text = String::from_utf8_lossy(&raw).into_owned();
    let status = text.split(' ').nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
    let body = text.split_once("\r\n\r\n").map(|(_, b)| b.to_string()).unwrap_or_default();
    Ok((status, body))
}

/// [`send_text`] to the loopback address; a request that cannot be sent
/// fails the test.
#[allow(dead_code)]
fn get_text(port: u16, path: &str) -> (u16, String) {
    send_text("127.0.0.1", port, path, None).unwrap_or_else(|e| panic!("GET {path} on {port}: {e}"))
}
