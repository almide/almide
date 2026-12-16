#![cfg(unix)]

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const SERVER: &str = r#"import http
effect fn main() -> Unit =
  http.serve(PORT, (req) => {
    let xs = [10, 20, 30]
    let i = string.len(http.body(req))
    http.response(200, "val=" + int.to_string(xs[i]))
  })
"#;

struct Server(Child);
impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn request(port: u16, body: &str) -> std::io::Result<String> {
    let mut s = TcpStream::connect(("127.0.0.1", port))?;
    s.set_read_timeout(Some(Duration::from_secs(10)))?;
    write!(s, "POST / HTTP/1.1\r\nHost: a\r\nContent-Length: {}\r\n\r\n{}", body.len(), body)?;
    let mut out = String::new();
    s.read_to_string(&mut out)?;
    Ok(out)
}

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0").expect("bind an ephemeral port").local_addr().expect("addr").port()
}

fn wait_up(port: u16) {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(240) {
        if let Ok(r) = request(port, "X")
            && r.starts_with("HTTP/1.1 200") {
                return;
            }
        std::thread::sleep(Duration::from_millis(200));
    }
    panic!("the server never came up on {port}");
}

#[test]
fn an_abort_in_the_handler_fails_only_its_request() {
    check_abort("xs[i]", "val=20", "index out of bounds");
}

#[test]
fn a_native_arithmetic_abort_fails_only_its_request() {
    check_abort("10 / (i - 5)", "val=-2", "division by zero");
}

fn check_abort(expression: &str, served: &str, message: &str) {
    let dir = tempfile::tempdir().unwrap();
    let port = free_port();
    std::fs::write(dir.path().join("s.almd"), SERVER.replace("PORT", &port.to_string()).replace("xs[i]", expression)).unwrap();
    let stderr_path = dir.path().join("stderr.txt");
    let app = dir.path().join("server");
    let built = Command::new(env!("CARGO_BIN_EXE_almide"))
        .args(["build", "s.almd", "-o"]).arg(&app).current_dir(dir.path())
        .env("ALMIDE_VERIFIED_DEBUG", "1").output().unwrap();
    assert!(built.status.success(), "{}", String::from_utf8_lossy(&built.stderr));
    assert!(String::from_utf8_lossy(&built.stderr).contains("native: v1 trust-spine render"),
        "handler containment must use v1: {}", String::from_utf8_lossy(&built.stderr));
    let child = Command::new(&app)
        .current_dir(dir.path())
        .stdout(Stdio::null())
        .stderr(std::fs::File::create(&stderr_path).unwrap())
        .spawn()
        .expect("spawn almide run");
    let mut server = Server(child);
    wait_up(port);

    let ok = request(port, "X").expect("served request");
    assert!(ok.starts_with("HTTP/1.1 200") && ok.ends_with(served), "{ok}");

    let bad = request(port, "XXXXX").expect("the aborting request is answered");
    assert!(bad.starts_with("HTTP/1.1 500"), "{bad}");
    assert!(bad.contains("Internal Server Error (request "), "the C-409 body: {bad}");
    assert!(!bad.contains("out of bounds"), "the abort text never reaches the client: {bad}");

    let after = request(port, "X").expect("the server survives the abort");
    assert!(after.starts_with("HTTP/1.1 200") && after.ends_with(served), "{after}");
    assert!(server.0.try_wait().unwrap().is_none(), "the server process is still running");

    drop(server);
    let stderr = std::fs::read_to_string(&stderr_path).unwrap();
    assert!(
        stderr.lines().any(|l| l.starts_with("http.serve: request ") && l.ends_with(&format!("handler aborted: {message:?}"))),
        "one stderr line names the request and the abort:\n{stderr}"
    );
    assert!(!stderr.contains("panicked"), "no Rust panic banner:\n{stderr}");
}

const GRID_SERVER: &str = r#"import http

var grid = [[10, 20, 30]]

effect fn main() -> Unit =
  http.serve(PORT, (req) => {
    grid[0][string.len(http.body(req))] = 7
    http.response(200, "val=${grid}")
  })
"#;

#[test]
fn an_abort_in_a_write_past_an_index_leaves_the_list_whole() {
    let dir = tempfile::tempdir().unwrap();
    let port = free_port();
    std::fs::write(dir.path().join("s.almd"), GRID_SERVER.replace("PORT", &port.to_string())).unwrap();
    let app = dir.path().join("server");
    let built = Command::new(env!("CARGO_BIN_EXE_almide"))
        .args(["build", "s.almd", "-o"]).arg(&app).current_dir(dir.path()).output().unwrap();
    assert!(built.status.success(), "{}", String::from_utf8_lossy(&built.stderr));
    let child = Command::new(&app).stdout(Stdio::null()).stderr(Stdio::null()).spawn().expect("spawn the server");
    let _server = Server(child);
    wait_up(port);
    let bad = request(port, "XXXXX").expect("the aborting request is answered");
    assert!(bad.starts_with("HTTP/1.1 500"), "{bad}");
    let after = request(port, "X").expect("the server survives the abort");
    assert!(after.ends_with("val=[[10, 7, 30]]"), "{after}");
}
