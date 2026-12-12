//! `wasmhost.run_with` (ADR-0043, #5136): a guest's socket use, name lookups
//! and outgoing `wasi:http` requests are decided by Almide functions the
//! program hands over, called on the thread that started the run. The
//! guests are WASI 0.3 components this compiler builds; the far end is a
//! loopback server in this test, which records what reached it. The host
//! runs natively and compiled to wasm (the embedded host, where the program
//! answers its own policy's questions), and both print the same text.
#![cfg(unix)]
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::process::Command;
use std::sync::{Arc, Mutex};

fn almide() -> String {
    std::env::var("ALMIDE_BIN").unwrap_or_else(|_| env!("CARGO_BIN_EXE_almide").to_string())
}

/// Sends its first argument, a URL, a POST with the body "payload" and an
/// `x-guest` header, and prints the status and the body it got back.
const FETCH: &str = r#"import env
import http

effect fn main() -> Unit = {
  let target = list.get(env.args(), 0) ?? ""
  let resp = http.send(http.new_request("POST", target, "payload", [("x-guest", "1")]))!
  println("${http.status(resp)} ${http.body(resp)}")
}
"#;

/// Connects to its first argument, a host, on the port in its second.
const DIAL: &str = r#"import env
import io
import net

effect fn main() -> Unit = {
  let args = env.args()
  let stream = net.tcp_connect(list.get(args, 0) ?? "", int.parse(list.get(args, 1) ?? "0") ?? 0)!
  io.close(stream)!
  println("connected")
}
"#;

/// The host: a policy that lets the guest reach the test's server by the
/// name `server.test` only, rewrites a header, answers `answer.test` itself
/// (from a run of another guest started inside the hook), and refuses
/// everything else. Every decision is printed as it is made.
const HOST: &str = r#"import env
import fs
import wasmhost

effect fn socket(used: String, address: String, port: Int) -> wasmhost.GuestSocket = {
  let implicit = used == "TcpBind" and address == "0.0.0.0" and port == 0
  let allowed = implicit or (used == "TcpConnect" and address == "127.0.0.1")
  if not implicit then println("  socket ${used} ${address}:${port} ${if allowed then "allowed" else "refused"}") else ()
  if allowed then Allow else Deny
}

effect fn lookup(name: String) -> Option[List[String]] = {
  println("  lookup ${name}")
  if name == "server.test" then some(["127.0.0.1"]) else none
}

effect fn request(r: wasmhost.GuestRequest) -> wasmhost.GuestReply = match r.host {
  "server.test" => match r.body {
    BodyNotRead => {
      println("  ${r.method} ${r.scheme}://${r.host}:${r.port}${r.path}: read the body")
      ReadBody(1024)
    },
    BodyRead(body) => {
      println("  ${r.method} ${r.host}: body ${bytes.to_string_lossy(body)}, forwarded")
      let kept = r.headers |> list.filter((h) => h.0 != "x-guest")
      Forward(wasmhost.GuestForward { addresses: ["127.0.0.1"], headers: kept + [("x-policy", "yes")], keep: true })
    },
    BodyTooLarge => Refuse,
  },
  "answer.test" => {
    let inner = wasmhost.run(fs.read_bytes("dial.wasm")!, wasmhost.GuestCommand { args: ["dial"], capture: 1024 })!
    let said = string.trim(bytes.to_string_lossy(inner.stderr))
    println("  ${r.host}: answered from a nested run")
    Answer(wasmhost.GuestResponse { status: 203, headers: [], body: bytes.from_string(if string.contains(said, "permission denied") or string.contains(said, "connect") then "nested run had no network" else said) })
  },
  "missing.test" => NameNotFound,
  "failing.test" => {
    // The hook fails (its file is not there): the request is refused.
    let reason = fs.read_text("no-such-policy-file.txt")!
    Fail(reason)
  },
  _ => {
    println("  ${r.host}: refused")
    Refuse
  },
}

effect fn sent(r: wasmhost.GuestRequest, s: wasmhost.GuestSent) -> Unit = match s {
  Received(got) => println("  ${r.host}: ${got.status} from ${got.address}, kept ${bytes.len(got.body ?? bytes.new())} bytes"),
  NotSent(why) => println("  ${r.host}: not sent: ${why}"),
}

effect fn show(label: String, file: String, args: List[String]) -> Unit = {
  let policy = wasmhost.GuestPolicy { sockets: true, lookups: true, socket: socket, lookup: lookup, request: request, sent: sent }
  let run = wasmhost.run_with(fs.read_bytes(file)!, wasmhost.GuestCommand { args: args, capture: 4096 }, policy)!
  let ended = match run.ended {
    Exited(code) => "exited ${code}",
    PastDeadline => "past its deadline",
    OutOfFuel => "out of fuel",
    Trapped(why) => "trapped: ${why}",
  }
  let out = string.trim(bytes.to_string_lossy(run.stdout))
  let refused = string.contains(bytes.to_string_lossy(run.stderr), "denied")
  println("${label}: ${ended}${if out == "" then "" else ": " + out}${if refused then " (refused)" else ""}")
}

effect fn main() -> Unit = {
  let port = env.get("SERVER_PORT") ?? "0"
  show("forwarded", "fetch.wasm", ["fetch", "http://server.test:${port}/echo"])!
  show("answered", "fetch.wasm", ["fetch", "http://answer.test/"])!
  show("refused", "fetch.wasm", ["fetch", "http://elsewhere.test/"])!
  show("failing hook", "fetch.wasm", ["fetch", "http://failing.test/"])!
  show("by name", "dial.wasm", ["dial", "server.test", port])!
  show("by address", "dial.wasm", ["dial", "127.0.0.1", port])!
  show("not granted", "dial.wasm", ["dial", "10.0.0.1", "80"])!
  show("unknown name", "dial.wasm", ["dial", "other.test", port])!
}
"#;

fn build(dir: &Path, source: &str, name: &str) {
    std::fs::write(dir.join(format!("{name}.almd")), source).unwrap();
    let out = Command::new(almide())
        .current_dir(dir)
        .args(["build", &format!("{name}.almd"), "--target", "wasm", "--component", "-o", &format!("{name}.wasm")])
        .env("ALMIDE_COMPONENT_P3", "1")
        .args(["--allow-switch", "ALMIDE_COMPONENT_P3"])
        .output()
        .expect("build a guest");
    assert!(out.status.success(), "building {name}:\n{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
}

/// Answers every HTTP request with "echo <its body>", and records each
/// request's head; a connection that sends nothing is counted too.
fn serve(listener: TcpListener, seen: Arc<Mutex<Vec<String>>>) {
    for stream in listener.incoming().flatten() {
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut head = Vec::new();
        let mut length = 0usize;
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                break;
            }
            let lower = line.trim_end().to_ascii_lowercase();
            if let Some(value) = lower.strip_prefix("content-length:") {
                length = value.trim().parse().unwrap_or(0);
            }
            head.push(lower);
        }
        if head.is_empty() {
            seen.lock().unwrap().push("a connection".into());
            continue;
        }
        let mut body = vec![0; length];
        reader.read_exact(&mut body).unwrap();
        seen.lock().unwrap().push(head.iter().filter(|line| !line.starts_with("content-length") && !line.starts_with("host")).cloned().collect::<Vec<_>>().join(" | "));
        let answer = format!("echo {}", String::from_utf8_lossy(&body));
        let mut stream = stream;
        let _ = write!(stream, "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{answer}", answer.len());
    }
}

#[test]
fn a_policy_written_in_almide_decides_sockets_lookups_and_outgoing_requests() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    build(root, FETCH, "fetch");
    build(root, DIAL, "dial");
    std::fs::write(root.join("host.almd"), HOST).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let recorder = seen.clone();
    std::thread::spawn(move || serve(listener, recorder));
    for leg in [&[][..], &["--target", "wasm"][..]] {
        seen.lock().unwrap().clear();
        let out = Command::new(almide()).current_dir(root).arg("run").arg("host.almd").args(leg).env("SERVER_PORT", port.to_string()).output().expect("run the host");
        let stdout = String::from_utf8_lossy(&out.stdout).replace(&port.to_string(), "PORT");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(
            stdout,
            "  POST http://server.test:PORT/echo: read the body\n\
             \x20 POST server.test: body payload, forwarded\n\
             \x20 server.test: 200 from 127.0.0.1, kept 12 bytes\n\
             forwarded: exited 0: 200 echo payload\n\
             \x20 answer.test: answered from a nested run\n\
             answered: exited 0: 203 nested run had no network\n\
             \x20 elsewhere.test: refused\n\
             refused: exited 1 (refused)\n\
             failing hook: exited 1 (refused)\n\
             \x20 lookup server.test\n\
             \x20 socket TcpConnect 127.0.0.1:PORT allowed\n\
             by name: exited 0: connected\n\
             \x20 socket TcpConnect 127.0.0.1:PORT allowed\n\
             by address: exited 0: connected\n\
             \x20 socket TcpConnect 10.0.0.1:80 refused\n\
             not granted: exited 1 (refused)\n\
             \x20 lookup other.test\n\
             unknown name: exited 1\n",
            "{leg:?} stderr:\n{stderr}"
        );
        assert!(out.status.success(), "{leg:?} stderr:\n{stderr}");
        let seen = seen.lock().unwrap();
        // The forwarded request carries the policy's headers, not the guest's.
        assert_eq!(seen[0], "post /echo http/1.1 | x-policy: yes", "{leg:?} {seen:?}");
        assert_eq!(seen.len(), 3, "{leg:?}: the request and the two dials, nothing else: {seen:?}");
    }
}

#[test]
fn run_with_needs_net_fetch_beside_wasm() {
    let dir = tempfile::tempdir().unwrap();
    let main = "import wasmhost\n\neffect fn main() -> Unit = {\n  let policy = wasmhost.GuestPolicy { sockets: false, lookups: false, socket: (u, a, p) => Deny, lookup: (n) => none, request: (r) => Refuse, sent: (r, s) => () }\n  let run = wasmhost.run_with(bytes.new(), wasmhost.GuestCommand {}, policy)!\n  println(\"${bytes.len(run.stdout)}\")\n}\n";
    let check = |allow: &str| {
        std::fs::write(dir.path().join("almide.toml"), format!("[package]\nname = \"host\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = [{allow}]\nnet = [\"*\"]\n")).unwrap();
        std::fs::create_dir_all(dir.path().join("src")).unwrap();
        std::fs::write(dir.path().join("src/main.almd"), main).unwrap();
        let out = Command::new(almide()).current_dir(dir.path()).args(["check", "src/main.almd"]).output().expect("run almide");
        (out.status.success(), format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)))
    };
    let (ok, said) = check("\"IO.stdout\", \"Wasm\"");
    assert!(!ok && said.contains("Net.fetch is not in [permissions].allow"), "{said}");
    let (ok, said) = check("\"IO.stdout\", \"Wasm\", \"Net.fetch\"");
    assert!(ok, "{said}");
}
