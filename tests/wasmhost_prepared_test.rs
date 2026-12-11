//! A prepared guest (#5137, ADR-0043): compiled and linked once, then run in a
//! fresh instance for each `invoke`. The host runs natively and compiled to
//! wasm (the embedded host), and prints the same text on both: how each run
//! ends, what a policy's hooks are asked by a prepared component, and a full
//! set of instances told as a value — found from inside a hook, where the run
//! that asks holds the one there is.
#![cfg(unix)]
use std::path::Path;
use std::process::{Command, Output};

fn almide() -> String {
    std::env::var("ALMIDE_BIN").unwrap_or_else(|_| env!("CARGO_BIN_EXE_almide").to_string())
}

/// The whole text `spec/embedded_cross/wasmhost_prepared.almd` prints; the
/// cross gate holds the two legs to each other, this holds them to it.
#[test]
fn a_prepared_guest_runs_fresh_each_time_and_ends_as_run_ends() {
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/spec/embedded_cross/wasmhost_prepared.almd");
    for leg in [&[][..], &["--target", "wasm"][..]] {
        let out = Command::new(almide()).arg("run").arg(file).args(leg).output().expect("run almide");
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            "  not started: wasmhost.invoke: no guest is prepared under this name\n\
             echo: ready\n\
             \x20 exited 0; out [one]; err [one]\n\
             \x20 exited 0; out [two]; err [two]\n\
             \x20 exited 0; out []; err []\n\
             hello: ready\n\
             \x20 exited 3; out [hello from guest]; err []\n\
             cut at the capture limit: ready\n\
             \x20 exited 3; out [hello]; err []\n\
             deadline: ready\n\
             \x20 past its deadline; out []; err []\n\
             \x20 past its deadline; out []; err []\n\
             fuel: ready\n\
             \x20 out of fuel; out []; err []\n\
             \x20 out of fuel; out []; err []\n\
             trap: ready\n\
             \x20 trapped at unreachable; out []; err []\n\
             not a guest: cannot be prepared: wasmhost.run: not a runnable module: failed to parse WebAssembly module\n\
             a 64-bit memory: does not fit the pool\n\
             \x20 trapped at unreachable; out []; err []\n\
             sharing stdout: ready\n\
             hello from guest\n\
             \x20 exited 3; out []; err []\n",
            "{leg:?} stderr:\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

/// Asks for the URL in `TARGET`, and says the status, the body and what the
/// guest was given on stdin.
const FETCH: &str = r#"import env
import http
import io

effect fn main() -> Unit = {
  let resp = http.send(http.new_request("GET", env.get("TARGET") ?? "", "", []))!
  println("${http.status(resp)} ${http.body(resp)} [${io.read_all()}]")
}
"#;

/// Connects to the name in `TARGET`.
const DIAL: &str = r#"import env
import net

effect fn main() -> Unit = {
  match net.tcp_connect(env.get("TARGET") ?? "", 9) {
    ok(_) => println("connected"),
    err(_) => println("not connected"),
  }
}
"#;

/// One instance of each guest at a time. The request hook answers `again`
/// from a run of the same guest, which finds no instance free, and `other`
/// from a run of another.
const HOST: &str = r#"import env
import fs
import wasmhost

let FETCH = wasmhost.guest("fetch")
let OTHER = wasmhost.guest("other")
let DIAL = wasmhost.guest("dial")

effect fn lookup(name: String) -> Option[List[String]] = {
  println("  lookup ${name}")
  if name == "here.test" then some(["127.0.0.2"]) else none
}

effect fn socket(used: String, address: String, port: Int) -> wasmhost.GuestSocket = {
  if used == "TcpConnect" then println("  ${used} ${address}:${port}") else ()
  if used == "TcpConnect" then Deny else Allow
}

effect fn inner(g: wasmhost.Guest) -> String =
  match wasmhost.invoke_with(g, wasmhost.GuestCall { env: [("TARGET", "http://plain.test/")] }, policy()!)! {
    Finished(run) => "inner ${string.trim(bytes.to_string_lossy(run.stdout))}",
    PoolFull => "no instance free",
  }

effect fn request(r: wasmhost.GuestRequest) -> wasmhost.GuestReply = {
  let said = match r.host {
    "again.test" => inner(FETCH)!,
    "other.test" => inner(OTHER)!,
    _ => "plain",
  }
  println("  ${r.method} ${r.host}: ${said}")
  Answer(wasmhost.GuestResponse { status: 200, headers: [], body: bytes.from_string(said) })
}

effect fn sent(r: wasmhost.GuestRequest, s: wasmhost.GuestSent) -> Unit = ()

effect fn policy() -> wasmhost.GuestPolicy = wasmhost.GuestPolicy { sockets: true, lookups: true, socket: socket, lookup: lookup, request: request, sent: sent }

effect fn show(g: wasmhost.Guest, target: String) -> Unit =
  match wasmhost.invoke_with(g, wasmhost.GuestCall { stdin: some(bytes.from_string(target)), env: [("TARGET", target)] }, policy()!)! {
    Finished(run) => println("${string.trim(bytes.to_string_lossy(run.stdout))}"),
    PoolFull => println("no instance free"),
  }

effect fn main() -> Unit = {
  let c = wasmhost.GuestCommand { args: ["guest"], capture: 4096, timeout_ms: int.parse(env.get("DEADLINE") ?? "") ?? 0 }
  let _ = wasmhost.prepare(FETCH, fs.read_bytes("fetch.wasm")!, c, 1)!
  let _ = wasmhost.prepare(OTHER, fs.read_bytes("fetch.wasm")!, c, 1)!
  let _ = wasmhost.prepare(DIAL, fs.read_bytes("dial.wasm")!, c, 1)!
  show(FETCH, "http://plain.test/")!
  show(FETCH, "http://again.test/")!
  show(FETCH, "http://other.test/")!
  show(DIAL, "here.test")!
  show(DIAL, "nowhere.test")!
}
"#;

const SAID: &str = "  GET plain.test: plain\n\
     200 plain [http://plain.test/]\n\
     \x20 GET again.test: no instance free\n\
     200 no instance free [http://again.test/]\n\
     \x20 GET plain.test: plain\n\
     \x20 GET other.test: inner 200 plain []\n\
     200 inner 200 plain [] [http://other.test/]\n\
     \x20 lookup here.test\n\
     \x20 TcpConnect 127.0.0.2:9\n\
     not connected\n\
     \x20 lookup nowhere.test\n\
     not connected\n";

fn ran(out: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

fn build(dir: &Path, source: &str, name: &str, p3: bool) {
    std::fs::write(dir.join(format!("{name}.almd")), source).unwrap();
    let mut build = Command::new(almide());
    build.current_dir(dir).args(["build", &format!("{name}.almd"), "--target", "wasm", "--component", "-o", &format!("{name}.wasm")]);
    if p3 {
        build.env("ALMIDE_COMPONENT_P3", "1").args(["--allow-switch", "ALMIDE_COMPONENT_P3"]);
    }
    let out = build.output().expect("build a guest");
    assert!(out.status.success(), "building {name}:\n{}", ran(&out));
}

#[test]
fn a_prepared_component_asks_its_policy_and_a_full_set_of_instances_is_a_value() {
    for p3 in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        build(dir.path(), FETCH, "fetch", p3);
        build(dir.path(), DIAL, "dial", p3);
        std::fs::write(dir.path().join("host.almd"), HOST).unwrap();
        for leg in [&[][..], &["--target", "wasm"][..]] {
            for deadline in ["0", "20000"] {
                let out = Command::new(almide()).current_dir(dir.path()).env("DEADLINE", deadline).arg("run").arg("host.almd").args(leg).output().expect("run the host");
                assert_eq!(String::from_utf8_lossy(&out.stdout), SAID, "{leg:?} p3 {p3} deadline {deadline} stderr:\n{}", String::from_utf8_lossy(&out.stderr));
            }
        }
    }
}
