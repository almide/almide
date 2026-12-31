#![cfg(unix)]

use std::io::{Read, Write};
use std::net::TcpStream;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

include!("http_serve_test_parts/ports.rs");

const SERVER: &str = r#"import http
import env
import net
fn at(xs: List[Int], i: Int) -> Int = xs[i]
fn upto(n: Int) -> Int = {
  var total = 0
  for i in 0..<n { total = (total + i * i) % 1000003 }
  total
}
effect fn work(name: String, ms: Int, i: Int) -> Result[String, String] = {
  env.sleep_ms(ms)
  println("${name} ran")
  ok("${name}${at([1], i)}")
}
fn heavy(i: Int, bad: Int) -> Int = {
  let n = upto(200000 + i)
  if i >= bad then 10 / (bad - bad) + n else if i == bad - 1 then at([1], i + 5) else n % 2
}
effect fn late(path: String) -> Result[Int, String] = {
  env.sleep_ms(80)
  ok(10 / (string.len(path) - 6))
}
effect fn dial() -> Result[String, String] = {
  let _ = net.tcp_connect("127.0.0.1", QUIET)!
  ok("dialed")
}
effect fn answer(path: String) -> Result[String, String] = match path {
  "/arms" => {
    let (a, b, c) = fan { work("a", 60, 0)!, work("b", 1, 7)!, work("c", 1, 0)! }
    ok(a + b + c)
  },
  "/first" => {
    let (a, b) = fan { late(path)!, work("b", 1, 7)! }
    ok("${a}" + b)
  },
  "/map" => ok(list.join(fan.map([0, 0, 9, 0], (i) => work("m", 1, i))!, ",")),
  "/settle" => ok("${list.len(fan.settle([0, 9], (i) => work("s", 1, i)))}"),
  "/nested" => {
    let (a, b) = fan { list.join(fan.map([0, 9], (i) => work("n", 1, i))!, ","), work("o", 1, 0)! }
    ok(a + b)
  },
  "/heavy" => ok("${list.len(fan.map(list.range(0, 64), (i) => ok(heavy(i, 9)))!)}"),
  "/min" => ok(fan.min(duration.s(20)) { work("x", 1, 7), work("y", 5000, 0) } ?? "none"),
  "/open" => {
    let (a, b) = fan { dial()!, work("d", 100, 7)! }
    ok(a + b)
  },
  "/won" => ok(fan.min(duration.s(20)) { work("x", 1, 0), work("y", 0, 0) } ?? "none"),
  _ => ok("hi"),
}
effect fn main() -> Unit = http.serve(PORT, (req) => http.response(200, answer(http.path(req))!))
"#;

struct Server(Child);
impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn get(port: u16, path: &str) -> std::io::Result<String> {
    let mut s = TcpStream::connect(("127.0.0.1", port))?;
    s.set_read_timeout(Some(Duration::from_secs(20)))?;
    write!(s, "GET {path} HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n")?;
    let mut out = String::new();
    s.read_to_string(&mut out)?;
    Ok(out)
}

const ABORTS: &[(&str, &str)] = &[
    ("/arms", "index out of bounds"),
    ("/first", "division by zero"),
    ("/map", "index out of bounds"),
    ("/settle", "index out of bounds"),
    ("/nested", "index out of bounds"),
    ("/heavy", "index out of bounds"),
    ("/min", "index out of bounds"),
    ("/open", "index out of bounds"),
];

#[test]
fn an_abort_in_an_arm_fails_only_its_request() {
    let dir = tempfile::tempdir().expect("scratch");
    for env in [&[][..], &[("ALMIDE_FAN_SEQUENTIAL", "1")]] {
        let port = free_port();
        let quiet = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
        let theirs = quiet.local_addr().expect("address").port().to_string();
        std::fs::write(dir.path().join("s.almd"), SERVER.replace("PORT", &port.to_string()).replace("QUIET", &theirs)).expect("source");
        let built = Command::new(env!("CARGO_BIN_EXE_almide")).args(["build", "s.almd", "-o", "server"]).current_dir(dir.path()).output().expect("almide");
        assert!(built.status.success(), "{}", String::from_utf8_lossy(&built.stderr));
        let file = |name: &str| dir.path().join(name);
        let _server = Server(Command::new(file("server")).envs(env.iter().copied()).stdin(Stdio::null())
            .stdout(std::fs::File::create(file("out")).expect("out")).stderr(std::fs::File::create(file("err")).expect("err")).spawn().expect("server"));
        let start = Instant::now();
        while !get(port, "/").is_ok_and(|r| r.ends_with("hi")) {
            assert!(start.elapsed() < Duration::from_secs(60), "the server never came up");
            std::thread::sleep(Duration::from_millis(50));
        }
        for round in 0..3 {
            for (path, why) in ABORTS {
                let before = std::fs::read_to_string(file("err")).expect("err").len();
                let answer = get(port, path).unwrap_or_else(|e| panic!("{env:?} {path}: {e}"));
                assert!(answer.starts_with("HTTP/1.1 500"), "{env:?} {path}, round {round}: {answer}");
                let said = std::fs::read_to_string(file("err")).expect("err")[before..].to_string();
                assert!(said.contains(why) && said.lines().count() == 1, "{env:?} {path}: {said}");
                assert!(get(port, "/").is_ok_and(|r| r.ends_with("hi")), "{env:?} {path}: the server is gone");
            }
        }
        for _ in 0..3 {
            let (mut s, _) = quiet.accept().expect("a dial");
            s.set_read_timeout(Some(Duration::from_secs(5))).expect("timeout");
            assert!(s.read_to_end(&mut Vec::new()).is_ok(), "{env:?}: a socket of the failed request is still open");
        }
        assert!(get(port, "/won").is_ok_and(|r| r.starts_with("HTTP/1.1 200")), "{env:?}");
        let out = std::fs::read_to_string(file("out")).expect("out");
        assert_eq!(out.matches("a ran\n").count(), 3, "{env:?}: {out}");
        assert!(!out.contains("c ran") && !out.contains("o ran"), "{env:?}: an arm after the one that aborted printed\n{out}");
    }
}
