use std::io::{Read as _, Write as _};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

type Keys = &'static [(u64, &'static str)];
type Ran = (Option<i32>, String, String);

fn wasmtime_runs_p3() -> bool {
    let major = Command::new("wasmtime").arg("--version").output().ok()
        .and_then(|o| String::from_utf8_lossy(&o.stdout).split_whitespace().nth(1).map(str::to_string))
        .and_then(|v| v.split('.').next().and_then(|m| m.parse::<u32>().ok()))
        .unwrap_or(0);
    assert!(major >= 46 || std::env::var_os("ALMIDE_EXPECT_TOOLS").is_none(), "ALMIDE_EXPECT_TOOLS: no wasmtime at the p3 floor (46)");
    major >= 46
}

fn built(dir: &Path, source: &str) -> bool {
    std::fs::write(dir.join("main.almd"), source).expect("source");
    let out = Command::new(env!("CARGO_BIN_EXE_almide")).args(["build", "main.almd", "--target", "wasm", "-o", "main.wasm"]).current_dir(dir).output().expect("almide");
    let said = String::from_utf8_lossy(&out.stderr).into_owned() + &String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{said}");
    said.contains("WASI 0.3")
}

fn ran(dir: &Path, component: bool, keys: Keys) -> Ran {
    let flags: &[&str] = if component { &["-S", "http", "-S", "inherit-network", "-S", "allow-ip-name-lookup"] } else { &[] };
    let mut app = Command::new("wasmtime").arg("run").args(flags).args(["--dir", ".", "main.wasm"]).current_dir(dir)
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().expect("wasmtime");
    let mut keyboard = app.stdin.take().expect("stdin");
    let typed = std::thread::spawn(move || {
        for (after, text) in keys {
            std::thread::sleep(Duration::from_millis(*after));
            let _ = keyboard.write_all(text.as_bytes());
        }
    });
    let out = app.wait_with_output().expect("wasmtime");
    typed.join().expect("the typist");
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    (out.status.code(), text(&out.stdout), text(&out.stderr))
}

fn on_both_shapes(source: &str, keys: Keys, expected: &Ran) {
    if !wasmtime_runs_p3() {
        return;
    }
    for component in [false, true] {
        let dir = tempfile::tempdir().expect("scratch");
        let networked = source.replacen("effect fn main()", "effect fn unused(port: Int) -> Result[String, String] = http.get(\"http://127.0.0.1:${port}/\")\neffect fn main()", 1)
            .replacen(" -> Unit = {\n", " -> Unit = {\n  if datetime.now() < 0 then println(unused(1) ?? \"\") else ()\n", 1);
        let source = if component { format!("import http\nimport datetime\n{networked}") } else { source.to_string() };
        assert_eq!(built(dir.path(), &source), component);
        assert_eq!(&ran(dir.path(), component, keys), expected, "component {component}");
    }
}

fn shown(out: &str) -> Ran {
    (Some(0), out.to_string(), String::new())
}

const TYPED: &str = r#"import io
import fs
effect fn main() -> Unit = {
  println(fan.timeout(duration.ms(300)) { io.read_line() ?? "end" } ?? "no line")
  println(io.read_line() ?? "end")
  println(fan.timeout(duration.ms(300)) { io.read_all() } ?? "no text")
  println(io.read_all())
  println(fan.timeout(duration.s(20)) { io.read_line() ?? "end" } ?? "no line")
  println(fan.timeout(duration.s(20)) { fs.write_text("n.txt", "kept")!
    fs.read_text("n.txt")! } ?? "no file")
}
"#;

#[test]
fn a_read_of_stdin_ends_at_the_deadline_and_loses_no_input() {
    let keys = &[(100, "hel"), (2000, "lo\na\nb"), (1500, "c\n")];
    on_both_shapes(TYPED, keys, &shown("no line\nhello\nno text\na\nbc\n\nend\nkept\n"));
}

const MANY: &str = r#"import io
effect fn main() -> Unit = println(fan.timeout(duration.s(20)) { "${string.len(io.read_all())}" } ?? "no text")
"#;

#[test]
fn a_long_input_is_read_whole_under_a_deadline() {
    let dir = tempfile::tempdir().expect("scratch");
    assert!(!built(dir.path(), MANY));
    std::fs::write(dir.path().join("long.txt"), "x".repeat(700_001)).expect("input");
    let input = std::fs::File::open(dir.path().join("long.txt")).expect("input");
    let Ok(out) = Command::new("wasmtime").args(["run", "main.wasm"]).current_dir(dir.path()).stdin(input).output() else { return };
    assert_eq!(String::from_utf8_lossy(&out.stdout), "700001\n", "{}", String::from_utf8_lossy(&out.stderr));
}

const WAIT: &str = r#"effect fn wait(name: String, ms: Int) -> Result[String, String] = {
  println("${name} starts")
  env.sleep_ms(ms)
  println("${name} is back")
  ok(name)
}
"#;

const ARMS: &str = r#"effect fn retries(name: String) -> Result[String, String] = {
  var left = 3
  while left > 0 {
    env.sleep_ms(20)
    left = left - 1
    println("${name} ${left}")
  }
  ok(name)
}
effect fn fails(ms: Int) -> Result[Int, String] = {
  env.sleep_ms(ms)
  println("not shown")
  err("down")
}
effect fn nested(ms: Int) -> Result[String, String] = {
  io.print("raw, ")
  println("outer")
  let inner = fan.min(duration.s(50)) { wait("in", ms), wait("in2", 20000) } ?? "none"
  eprintln("after ${inner}")
  ok(inner)
}
effect fn main() -> Unit = {
  println(fan.min(duration.s(60)) { wait("a", 20000), wait("b", 50) } ?? "none")
  println(fan.min(duration.s(60), [20000, 20001, 60, 20002], (m) => wait("m${m}", m)) ?? "none")
  println(fan.min(duration.s(60)) { wait("s", 20000), retries("r") } ?? "none")
  println("${fan.min(duration.s(60)) { fails(10), fails(20) } ?? 0}")
  println(fan.min(duration.s(60)) { nested(20), wait("x", 20000) } ?? "none")
  println(fan.timeout(duration.ms(100)) { fan.min(duration.s(50)) { wait("v", 20000), wait("w", 20001) } ?? "never" } ?? "outer")
  println(string.repeat("z", 3))
}
"#;

#[test]
fn only_the_winner_of_a_built_fan_min_is_shown() {
    let expected = "b starts\nb is back\nb\nm60 starts\nm60 is back\nm60\nr 2\nr 1\nr 0\nr\n0\nraw, outer\nin starts\nin is back\nin\nouter\nzzz\n";
    on_both_shapes(&format!("import env\nimport io\n{WAIT}{ARMS}"), &[], &(Some(0), expected.to_string(), "after in\n".to_string()));
}

const ENDS: &str = r#"fn at(xs: List[Int], i: Int) -> Int = xs[i]
effect fn traps(ms: Int) -> Result[String, String] = {
  println("trap starts")
  env.sleep_ms(ms)
  ok("${at([1], 5)}")
}
effect fn leaves(ms: Int) -> Result[String, String] = {
  println("exit starts")
  env.sleep_ms(ms)
  process.exit(7)
}
"#;

#[test]
fn an_arm_that_ends_a_built_program_shows_what_it_printed() {
    for (arm, code, last, said) in [("traps(1)", 1, "trap starts\n", "Error: index out of bounds\n"), ("leaves(1)", 7, "exit starts\n", "")] {
        let main = format!("effect fn main() -> Unit = {{\n  println(\"before\")\n  println(fan.min(duration.s(60)) {{ {arm}, wait(\"b\", 20000) }} ?? \"none\")\n}}\n");
        on_both_shapes(&format!("import env\nimport process\n{WAIT}{ENDS}{main}"), &[], &(Some(code), format!("before\n{last}"), said.to_string()));
    }
}

const OUTSIDE: &str = r#"import env
import http
import net
import io
import datetime
effect fn page(port: Int) -> Result[String, String] = {
  let p = http.get("http://127.0.0.1:${port}/")!
  println("got a page")
  ok(p)
}
effect fn sent(port: Int) -> Result[String, String] = http.request("POST", "http://127.0.0.1:${port}/", string.repeat("x", 3000000), [])
effect fn whole(port: Int) -> Result[String, String] = ok("${http.status(http.get_response("http://127.0.0.1:${port}/")!)}")
effect fn handled(port: Int) -> Result[String, String] = {
  let c = http.start(http.new_request("GET", "http://127.0.0.1:${port}/", "", []), { total_ms: 60000, idle_ms: 60000 })!
  ok(http.body(http.wait(c)!))
}
effect fn dials(port: Int) -> Result[String, String] = {
  let _ = net.tcp_connect("127.0.0.1", port)!
  ok("connected")
}
effect fn reads(port: Int) -> Result[String, String] = {
  let s = net.tcp_connect("localhost", port)!
  ok("read ${bytes.len(io.read(s, 10)!)}")
}
effect fn accepts(l: TcpListener) -> Result[String, String] = {
  let _ = net.tcp_accept(l)!
  ok("accepted")
}
effect fn receives(u: UdpSocket) -> Result[String, String] = {
  let _ = net.udp_recv_from(u, 10)!
  ok("a datagram")
}
effect fn main() -> Unit = {
  let (quiet, stalls, answers) = (QUIET, STALLS, ANSWERS)
  let l = net.tcp_listen("127.0.0.1", 0)!
  let u = net.udp_bind("127.0.0.1", 0)!
  let at = datetime.now_ms()
  for port in [quiet, stalls] {
    println(fan.timeout(duration.ms(200)) { page(port) } ?? "no page")
    println(fan.timeout(duration.ms(200)) { page(port) ?? "caught" } ?? "no page")
    println(fan.timeout(duration.ms(200)) { sent(port) } ?? "not sent")
    println(fan.timeout(duration.ms(200)) { whole(port) } ?? "no response")
    println(fan.timeout(duration.ms(200)) { handled(port) } ?? "not handled")
    println(fan.timeout(duration.ms(200)) { list.join(fan.map([1, 2, 3], (n) => page(port))!, ",") } ?? "no pages")
  }
  println(fan.timeout(duration.s(20)) { page(answers) } ?? "no page")
  println(fan.timeout(duration.s(20)) { sent(answers) } ?? "not sent")
  println(fan.timeout(duration.s(20)) { whole(answers) } ?? "no response")
  println(fan.timeout(duration.s(20)) { list.join(fan.map([1, 2, 3], (n) => http.get("http://127.0.0.1:${answers}/"))!, ",") } ?? "no pages")
  println(fan.timeout(duration.s(20)) { dials(quiet) } ?? "not connected")
  println(fan.timeout(duration.ms(200)) { reads(quiet) } ?? "no bytes")
  println(fan.timeout(duration.ms(200)) { accepts(l) } ?? "nobody came")
  println(dials(net.tcp_local_port(l)!)!)
  println(accepts(l)!)
  println(fan.timeout(duration.ms(200)) { receives(u) } ?? "no datagram")
  println(fan.min(duration.s(60)) { http.get("http://127.0.0.1:${quiet}/"), page(answers) } ?? "none")
  println(if datetime.now_ms() - at < 15000 then "in time" else "late")
  env.sleep_ms(1500)
}
"#;

fn peer(answer: &'static [u8], open: std::sync::mpsc::Sender<bool>) -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
    let port = listener.local_addr().expect("address").port();
    std::thread::spawn(move || {
        for s in listener.incoming() {
            let open = open.clone();
            std::thread::spawn(move || {
                let mut s = s.expect("a request");
                s.set_read_timeout(Some(Duration::from_secs(20))).expect("timeout");
                let mut seen = Vec::new();
                let mut some = [0u8; 65536];
                let whole = |seen: &[u8]| seen.windows(4).position(|w| w == b"\r\n\r\n").is_some_and(|head| !seen.starts_with(b"POST") || seen.len() - head - 4 >= 3_000_000);
                while !whole(&seen) {
                    match s.read(&mut some) {
                        Ok(0) | Err(_) => {
                            let _ = open.send(false);
                            return;
                        }
                        Ok(n) => seen.extend_from_slice(&some[..n]),
                    }
                }
                let _ = s.write_all(answer);
                let ended = loop {
                    match s.read(&mut some) {
                        Ok(0) => break true,
                        Ok(_) => {}
                        Err(e) => break e.kind() == std::io::ErrorKind::ConnectionReset,
                    }
                };
                let _ = open.send(!ended);
            });
        }
    });
    port
}

#[test]
fn a_built_component_ends_a_request_and_a_socket_at_the_deadline() {
    if !wasmtime_runs_p3() {
        return;
    }
    let (open, closed) = std::sync::mpsc::channel();
    let (quiet, stalls) = (peer(b"", open.clone()), peer(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\nsome", open));
    let answers = peer(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nhi", std::sync::mpsc::channel().0);
    let dir = tempfile::tempdir().expect("scratch");
    let source = OUTSIDE.replace("QUIET", &quiet.to_string()).replace("STALLS", &stalls.to_string()).replace("ANSWERS", &answers.to_string());
    assert!(built(dir.path(), &source));
    let cut = "no page\nno page\nnot sent\nno response\nnot handled\nno pages\n";
    let expected = format!("{cut}{cut}got a page\nhi\nhi\n200\nhi,hi,hi\nconnected\nno bytes\nnobody came\nconnected\naccepted\nno datagram\ngot a page\nhi\nin time\n");
    assert_eq!(ran(dir.path(), true, &[]), shown(&expected));
    for k in 0..16 {
        assert!(!closed.recv_timeout(Duration::from_secs(20)).expect("a peer's report"), "connection {k} was never closed");
    }
}

#[test]
fn a_full_response_cut_on_the_embedded_host_leaves_nothing_running() {
    let (open, closed) = std::sync::mpsc::channel();
    let quiet = peer(b"", open);
    let answers = peer(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nhi", std::sync::mpsc::channel().0);
    let source = format!(
        "import http\neffect fn whole(port: Int) -> Result[String, String] = ok(\"${{http.status(http.get_response(\"http://127.0.0.1:${{port}}/\")!)}}\")\n\
         effect fn main() -> Unit = {{\n  println(fan.timeout(duration.ms(200)) {{ whole({quiet}) }} ?? \"cut\")\n  println(fan.timeout(duration.s(20)) {{ whole({answers}) }} ?? \"cut\")\n}}\n"
    );
    let dir = tempfile::tempdir().expect("scratch");
    std::fs::write(dir.path().join("main.almd"), source).expect("source");
    let started = std::time::Instant::now();
    let out = Command::new(env!("CARGO_BIN_EXE_almide")).args(["run", "--target", "wasm", "main.almd"]).current_dir(dir.path()).output().expect("almide");
    assert_eq!(String::from_utf8_lossy(&out.stdout), "cut\n200\n", "{}", String::from_utf8_lossy(&out.stderr));
    assert!(started.elapsed() < Duration::from_secs(20), "the cut request kept the program alive");
    assert!(!closed.recv_timeout(Duration::from_secs(5)).expect("the peer's report"), "its connection was never closed");
}
