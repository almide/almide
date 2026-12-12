//! `GuestForward.replace` (#5199): the host puts a real value in place of a
//! guest's placeholder on its way out, and everything a response carries
//! back, its headers and its body, has the placeholder again before the guest
//! or the `sent` hook sees it. The host program runs native and compiled to
//! wasm, the guest as a WASI 0.2 and as a WASI 0.3 component, and the far end
//! is a loopback server that echoes what it was sent, cut where it hurts.
#![cfg(unix)]
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::process::Command;
use std::sync::{Arc, Mutex};

fn almide() -> String {
    std::env::var("ALMIDE_BIN").unwrap_or_else(|_| env!("CARGO_BIN_EXE_almide").to_string())
}

const REAL: &str = "r3al-valu3";

/// Sends its first argument, a URL, a GET with the placeholder as its token
/// and prints all it got back.
const GUEST: &str = r#"import env
import http

effect fn main() -> Unit = {
  let target = list.get(env.args(), 0) ?? ""
  match http.send(http.new_request("GET", target, "", [("authorization", "Bearer PLACEHOLDER"), ("accept-encoding", "gzip")])) {
    ok(resp) => {
      println("${http.status(resp)} echo=${http.header(resp, "x-echo") ?? "none"} length=${http.header(resp, "content-length") ?? "none"}")
      println(http.body(resp))
    },
    err(why) => println("failed: ${why}"),
  }
}
"#;

const HOST: &str = r#"import env
import fs
import wasmhost

let REAL = "r3al-valu3"

effect fn request(r: wasmhost.GuestRequest) -> wasmhost.GuestReply = Forward(wasmhost.GuestForward {
  addresses: ["127.0.0.1"],
  headers: r.headers |> list.map((h) => (h.0, string.replace(h.1, "PLACEHOLDER", REAL))),
  keep: string.contains(r.query, "keep"),
  replace: [(bytes.from_string(REAL), bytes.from_string("PLACEHOLDER"))],
})

effect fn sent(r: wasmhost.GuestRequest, s: wasmhost.GuestSent) -> Unit = match s {
  Received(got) => {
    let echo = list.find(got.headers, (h) => h.0 == "x-echo") |> option.map((h) => h.1)
    println("  sent: ${got.status} echo=${echo ?? "none"} body=${bytes.to_string_lossy(got.body ?? bytes.from_string("not kept"))}")
  },
  NotSent(why) => println("  not sent: ${why}"),
}

effect fn main() -> Unit = {
  let base = "http://server.test:${env.get("SERVER_PORT") ?? ""}"
  let policy = wasmhost.GuestPolicy { sockets: false, lookups: false, socket: (u, a, p) => Deny, lookup: (n) => none, request: request, sent: sent }
  for path in ["/cut", "/cut?keep", "/sized", "/sized?keep", "/unfinished", "/encoded"] {
    let run = wasmhost.run_with(fs.read_bytes("guest.wasm")!, wasmhost.GuestCommand { args: ["guest", base + path], capture: 65536 }, policy)!
    println("${path}: ${string.trim(bytes.to_string_lossy(run.stdout))}")
  }
}
"#;

fn build(dir: &Path, p3: bool) {
    let mut command = Command::new(almide());
    command.current_dir(dir).args(["build", "guest.almd", "--target", "wasm", "--component", "-o", "guest.wasm"]);
    if p3 {
        command.env("ALMIDE_COMPONENT_P3", "1").args(["--allow-switch", "ALMIDE_COMPONENT_P3"]);
    }
    let out = command.output().expect("build the guest");
    assert!(out.status.success(), "building the guest:\n{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
}

/// Answers each request by its path, echoing its token, and records the
/// tokens and the encodings it was asked for.
fn serve(listener: TcpListener, seen: Arc<Mutex<Vec<String>>>) {
    for stream in listener.incoming().flatten() {
        let _ = answer(stream, &seen);
    }
}

fn answer(mut stream: TcpStream, seen: &Mutex<Vec<String>>) -> std::io::Result<()> {
    stream.set_nodelay(true)?;
    let mut head = Vec::new();
    for line in BufReader::new(stream.try_clone()?).lines() {
        let line = line?;
        if line.is_empty() {
            break;
        }
        head.push(line);
    }
    let Some(path) = head.first().and_then(|line| line.split(' ').nth(1)) else { return Ok(()) };
    let header = |name: &str| head.iter().find_map(|line| line.split_once(": ").filter(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, value)| value.to_string())).unwrap_or_default();
    let token = header("authorization");
    seen.lock().unwrap().push(format!("{path} {token} {}", header("accept-encoding")));
    let echoed = format!("HTTP/1.1 200 OK\r\nconnection: close\r\nx-echo: you sent {token}\r\n");
    let value = token.trim_start_matches("Bearer ");
    let mut send = |bytes: &[u8]| {
        stream.write_all(bytes)?;
        stream.flush()?;
        // Long enough for each piece to arrive by itself.
        std::thread::sleep(std::time::Duration::from_millis(5));
        std::io::Result::Ok(())
    };
    match path.split('?').next().unwrap_or("") {
        // The value once for every place it can be cut at, each half a chunk.
        "/cut" => {
            send(format!("{echoed}transfer-encoding: chunked\r\n\r\n").as_bytes())?;
            for at in 0..=value.len() {
                for half in [format!("<{}", &value[..at]), format!("{}>", &value[at..])] {
                    send(format!("{:x}\r\n{half}\r\n", half.len()).as_bytes())?;
                }
            }
            send(b"0\r\n\r\n")
        }
        "/sized" => {
            let body = format!("{value} and {value}");
            send(format!("{echoed}content-length: {}\r\n\r\n{body}", body.len()).as_bytes())
        }
        // A body that ends where a value had begun.
        "/unfinished" => {
            let body = &value[..value.len() - 1];
            send(format!("{echoed}content-length: {}\r\n\r\n{body}", body.len()).as_bytes())
        }
        // Encoded although it was asked not to be.
        _ => send(format!("{echoed}content-encoding: gzip\r\ncontent-length: {}\r\n\r\n{value}", value.len()).as_bytes()),
    }
}

#[test]
fn values_in_a_forwarded_response_are_replaced_before_the_guest_or_the_record_sees_them() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join("guest.almd"), GUEST).unwrap();
    std::fs::write(root.join("host.almd"), HOST).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let recorder = seen.clone();
    std::thread::spawn(move || serve(listener, recorder));
    let cut = "<PLACEHOLDER>".repeat(REAL.len() + 1);
    let echo = "echo=you sent Bearer PLACEHOLDER";
    let want = format!(
        "  sent: 200 {echo} body=not kept\n\
         /cut: 200 {echo} length=none\n{cut}\n\
         \x20 sent: 200 {echo} body={cut}\n\
         /cut?keep: 200 {echo} length=none\n{cut}\n\
         \x20 sent: 200 {echo} body=not kept\n\
         /sized: 200 {echo} length=none\nPLACEHOLDER and PLACEHOLDER\n\
         \x20 sent: 200 {echo} body=PLACEHOLDER and PLACEHOLDER\n\
         /sized?keep: 200 {echo} length=none\nPLACEHOLDER and PLACEHOLDER\n\
         \x20 sent: 200 {echo} body=not kept\n\
         /unfinished: 200 {echo} length=none\n{}\n\
         \x20 not sent: internal error: the response's body is encoded, so its values cannot be replaced\n\
         /encoded: failed: the response's body is encoded, so its values cannot be replaced\n",
        &REAL[..REAL.len() - 1]
    );
    for p3 in [false, true] {
        build(root, p3);
        for leg in [&[][..], &["--target", "wasm"][..]] {
            seen.lock().unwrap().clear();
            let out = Command::new(almide()).current_dir(root).arg("run").arg("host.almd").args(leg).env("SERVER_PORT", port.to_string()).output().expect("run the host");
            let stdout = String::from_utf8_lossy(&out.stdout);
            let stderr = String::from_utf8_lossy(&out.stderr);
            assert_eq!(stdout, want, "WASI 0.{} {leg:?} stderr:\n{stderr}", if p3 { 3 } else { 2 });
            // The server had the real value, and was asked for a plain body.
            let seen = seen.lock().unwrap();
            assert_eq!(seen.len(), 6, "{seen:?}");
            for asked in seen.iter() {
                assert!(asked.ends_with(&format!(" Bearer {REAL} identity")), "{asked}");
            }
        }
    }
}

/// Asks for the range in its second argument.
const TAKES_PARTS: &str = r#"import env
import http

effect fn main() -> Unit = {
  let args = env.args()
  for part in list.drop(args, 1) {
    match http.send(http.new_request("GET", list.get(args, 0) ?? "", "", [("authorization", "Bearer PLACEHOLDER"), ("range", part), ("if-range", "x"), ("te", "gzip")])) {
      ok(resp) => println("${http.status(resp)} ${http.body(resp)}"),
      err(why) => println("failed: ${why}"),
    }
  }
}
"#;

/// Answers a range with that part, and `/stubborn` with a part whatever it is
/// asked. The body is the token.
fn serve_parts(listener: TcpListener) {
    for mut stream in listener.incoming().flatten() {
        let head: Vec<String> = BufReader::new(stream.try_clone().unwrap()).lines().map_while(Result::ok).take_while(|line| !line.is_empty()).collect();
        let header = |name: &str| head.iter().find_map(|line| line.split_once(": ").filter(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, value)| value.to_string()));
        let Some(token) = header("authorization").map(|value| value.trim_start_matches("Bearer ").to_string()) else { continue };
        let asked = header("range").or_else(|| head[0].contains("/stubborn").then(|| "bytes=0-4".to_string()));
        let answer = match asked.as_deref().and_then(|range| range.strip_prefix("bytes=")).and_then(|range| range.split_once('-')) {
            Some((from, to)) => {
                let (from, to): (usize, usize) = (from.parse().unwrap(), to.parse().unwrap());
                let part = &token[from..=to];
                format!("HTTP/1.1 206 Partial Content\r\nconnection: close\r\ncontent-range: bytes {from}-{to}/{}\r\ncontent-length: {}\r\n\r\n{part}", token.len(), part.len())
            }
            None => format!("HTTP/1.1 200 OK\r\nconnection: close\r\ncontent-length: {}\r\n\r\n{token}", token.len()),
        };
        let _ = stream.write_all(answer.as_bytes());
    }
}

/// A value taken in two halves is in neither answer whole: the far end is
/// asked for all of it, and one that answers with a part is refused.
#[test]
fn a_value_is_not_had_in_parts() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join("guest.almd"), TAKES_PARTS).unwrap();
    let source = HOST.replace("[\"/cut\", \"/cut?keep\", \"/sized\", \"/sized?keep\", \"/unfinished\", \"/encoded\"]", "[\"/\", \"/stubborn\"]").replace("[\"guest\", base + path]", "[\"guest\", base + path, \"bytes=0-4\", \"bytes=5-9\"]");
    std::fs::write(root.join("host.almd"), source).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || serve_parts(listener));
    for p3 in [false, true] {
        build(root, p3);
        for leg in [&[][..], &["--target", "wasm"][..]] {
            let out = Command::new(almide()).current_dir(root).arg("run").arg("host.almd").args(leg).env("SERVER_PORT", port.to_string()).output().expect("run the host");
            let stdout = String::from_utf8_lossy(&out.stdout);
            for half in [&REAL[..5], &REAL[5..]] {
                assert!(!stdout.contains(half), "WASI 0.{} {leg:?}: the guest has {half}:\n{stdout}", if p3 { 3 } else { 2 });
            }
            assert!(stdout.contains("/: 200 PLACEHOLDER\n200 PLACEHOLDER\n"), "{leg:?}:\n{stdout}{}", String::from_utf8_lossy(&out.stderr));
            let refused = "the response is a part of one, so its values cannot be replaced";
            assert!(stdout.contains(&format!("/stubborn: failed: {refused}\nfailed: {refused}\n")), "{leg:?}:\n{stdout}");
        }
    }
}
