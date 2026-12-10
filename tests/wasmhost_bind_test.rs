//! `wasmhost.run_with`'s moved binds (#5197): a guest binds an address, the
//! policy makes the bind at another with `BindAt`, and the guest is told its
//! own address while nothing is open there. TCP and UDP, as WASI 0.2 and as
//! WASI 0.3 components, the host program native and compiled to wasm.
//!
//! Each guest here is written out in WAT over the parts of `wasi:sockets` it
//! uses. It binds `0.0.0.0` at the asked port, requires its local address to
//! be exactly that, waits for this test, and requires the same port of a
//! connection that came in. It ends with exit code 0 only when every answer
//! was the one it asked for.
#![cfg(unix)]
use std::io::ErrorKind;
use std::net::{TcpListener, TcpStream, UdpSocket};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use wit_component::{embed_component_metadata, ComponentEncoder, StringEncoding};

fn almide() -> String {
    std::env::var("ALMIDE_BIN").unwrap_or_else(|_| env!("CARGO_BIN_EXE_almide").to_string())
}

/// `wasi:sockets` 0.2, as much of it as the guests use.
const WIT_P2: &[&str] = &[
    "package wasi:io@0.2.12;
     interface poll { resource pollable { block: func(); } }
     interface streams { resource input-stream; resource output-stream; }",
    "package wasi:sockets@0.2.12;
     interface network {
       resource network;
       enum error-code { unknown, access-denied, not-supported, invalid-argument, out-of-memory, timeout, concurrency-conflict, not-in-progress, would-block, invalid-state, new-socket-limit, address-not-bindable, address-in-use, remote-unreachable, connection-refused, connection-reset, connection-aborted, datagram-too-large, name-unresolvable, temporary-resolver-failure, permanent-resolver-failure }
       enum ip-address-family { ipv4, ipv6 }
       type ipv4-address = tuple<u8, u8, u8, u8>;
       type ipv6-address = tuple<u16, u16, u16, u16, u16, u16, u16, u16>;
       record ipv4-socket-address { port: u16, address: ipv4-address }
       record ipv6-socket-address { port: u16, flow-info: u32, address: ipv6-address, scope-id: u32 }
       variant ip-socket-address { ipv4(ipv4-socket-address), ipv6(ipv6-socket-address) }
     }
     interface instance-network { use network.{network}; instance-network: func() -> network; }
     interface tcp {
       use wasi:io/poll@0.2.12.{pollable};
       use wasi:io/streams@0.2.12.{input-stream, output-stream};
       use network.{network, error-code, ip-socket-address};
       resource tcp-socket {
         start-bind: func(network: borrow<network>, local-address: ip-socket-address) -> result<_, error-code>;
         finish-bind: func() -> result<_, error-code>;
         start-listen: func() -> result<_, error-code>;
         finish-listen: func() -> result<_, error-code>;
         accept: func() -> result<tuple<tcp-socket, input-stream, output-stream>, error-code>;
         local-address: func() -> result<ip-socket-address, error-code>;
         subscribe: func() -> pollable;
       }
     }
     interface tcp-create-socket {
       use network.{error-code, ip-address-family};
       use tcp.{tcp-socket};
       create-tcp-socket: func(address-family: ip-address-family) -> result<tcp-socket, error-code>;
     }
     interface udp {
       use wasi:io/poll@0.2.12.{pollable};
       use network.{network, error-code, ip-socket-address};
       record incoming-datagram { data: list<u8>, remote-address: ip-socket-address }
       resource udp-socket {
         start-bind: func(network: borrow<network>, local-address: ip-socket-address) -> result<_, error-code>;
         finish-bind: func() -> result<_, error-code>;
         %stream: func(remote-address: option<ip-socket-address>) -> result<tuple<incoming-datagram-stream, outgoing-datagram-stream>, error-code>;
         local-address: func() -> result<ip-socket-address, error-code>;
       }
       resource incoming-datagram-stream {
         receive: func(max-results: u64) -> result<list<incoming-datagram>, error-code>;
         subscribe: func() -> pollable;
       }
       resource outgoing-datagram-stream;
     }
     interface udp-create-socket {
       use network.{error-code, ip-address-family};
       use udp.{udp-socket};
       create-udp-socket: func(address-family: ip-address-family) -> result<udp-socket, error-code>;
     }",
    "package wasi:cli@0.2.12;
     interface run { run: func() -> result; }",
    "package test:guest;
     world tcp {
       import wasi:io/poll@0.2.12;
       import wasi:sockets/instance-network@0.2.12;
       import wasi:sockets/tcp@0.2.12;
       import wasi:sockets/tcp-create-socket@0.2.12;
       export wasi:cli/run@0.2.12;
     }
     world udp {
       import wasi:io/poll@0.2.12;
       import wasi:sockets/instance-network@0.2.12;
       import wasi:sockets/udp@0.2.12;
       import wasi:sockets/udp-create-socket@0.2.12;
       export wasi:cli/run@0.2.12;
     }",
];

/// `wasi:sockets` 0.3, likewise.
const WIT_P3: &[&str] = &[
    "package wasi:sockets@0.3.0;
     interface types {
       variant error-code { access-denied, not-supported, invalid-argument, out-of-memory, timeout, invalid-state, address-not-bindable, address-in-use, remote-unreachable, connection-refused, connection-broken, connection-reset, connection-aborted, datagram-too-large, other(option<string>) }
       enum ip-address-family { ipv4, ipv6 }
       type ipv4-address = tuple<u8, u8, u8, u8>;
       type ipv6-address = tuple<u16, u16, u16, u16, u16, u16, u16, u16>;
       record ipv4-socket-address { port: u16, address: ipv4-address }
       record ipv6-socket-address { port: u16, flow-info: u32, address: ipv6-address, scope-id: u32 }
       variant ip-socket-address { ipv4(ipv4-socket-address), ipv6(ipv6-socket-address) }
       resource tcp-socket {
         create: static func(address-family: ip-address-family) -> result<tcp-socket, error-code>;
         bind: func(local-address: ip-socket-address) -> result<_, error-code>;
         listen: func() -> result<stream<tcp-socket>, error-code>;
         get-local-address: func() -> result<ip-socket-address, error-code>;
       }
       resource udp-socket {
         create: static func(address-family: ip-address-family) -> result<udp-socket, error-code>;
         bind: func(local-address: ip-socket-address) -> result<_, error-code>;
         receive: async func() -> result<tuple<list<u8>, ip-socket-address>, error-code>;
         get-local-address: func() -> result<ip-socket-address, error-code>;
       }
     }",
    "package wasi:cli@0.3.0;
     interface run { run: async func() -> result; }",
    "package test:guest;
     world tcp { import wasi:sockets/types@0.3.0; export wasi:cli/run@0.3.0; }
     world udp { import wasi:sockets/types@0.3.0; export wasi:cli/run@0.3.0; }",
];

/// What every guest has: memory, its allocator, and the two checks. An
/// answer at `$at` is `result<ip-socket-address, _>` (or any result with its
/// tag first): `$fail` is whether it is the error, `$is` whether it is this
/// IPv4 address (little-endian) at the port the guest is to be told.
const COMMON: &str = r#"
  (memory (export "memory") 1)
  (global $top (mut i32) (i32.const 4096))
  (func (export "cabi_realloc") (param i32 i32 i32 i32) (result i32)
    (local $at i32)
    (local.set $at (i32.and (i32.add (global.get $top) (i32.const 7)) (i32.const -8)))
    (global.set $top (i32.add (local.get $at) (local.get 3)))
    (local.get $at))
  (func $fail (param $at i32) (result i32) (i32.load8_u (local.get $at)))
  (func $is (param $at i32) (param $ip i32) (result i32)
    (i32.and
      (i32.eqz (i32.or (i32.load8_u (local.get $at)) (i32.load8_u offset=4 (local.get $at))))
      (i32.and
        (i32.eq (i32.load16_u offset=8 (local.get $at)) (i32.const TOLD))
        (i32.eq (i32.load offset=10 align=2 (local.get $at)) (local.get $ip)))))
"#;

/// `0.0.0.0` at the asked port, flattened.
const ASKED: &str = "(i32.const 0) (i32.const ASKED) (i32.const 0) (i32.const 0) (i32.const 0) (i32.const 0) (i32.const 0) (i32.const 0) (i32.const 0) (i32.const 0) (i32.const 0) (i32.const 0)";

const TCP_P2: &str = r#"(module
  (import "wasi:io/poll@0.2.12" "[method]pollable.block" (func $block (param i32)))
  (import "wasi:sockets/instance-network@0.2.12" "instance-network" (func $network (result i32)))
  (import "wasi:sockets/tcp-create-socket@0.2.12" "create-tcp-socket" (func $create (param i32 i32)))
  (import "wasi:sockets/tcp@0.2.12" "[method]tcp-socket.start-bind" (func $bind (param i32 i32 i32 i32 i32 i32 i32 i32 i32 i32 i32 i32 i32 i32 i32)))
  (import "wasi:sockets/tcp@0.2.12" "[method]tcp-socket.finish-bind" (func $bound (param i32 i32)))
  (import "wasi:sockets/tcp@0.2.12" "[method]tcp-socket.start-listen" (func $listen (param i32 i32)))
  (import "wasi:sockets/tcp@0.2.12" "[method]tcp-socket.finish-listen" (func $listening (param i32 i32)))
  (import "wasi:sockets/tcp@0.2.12" "[method]tcp-socket.accept" (func $accept (param i32 i32)))
  (import "wasi:sockets/tcp@0.2.12" "[method]tcp-socket.local-address" (func $local (param i32 i32)))
  (import "wasi:sockets/tcp@0.2.12" "[method]tcp-socket.subscribe" (func $subscribe (param i32) (result i32)))
  COMMON
  (func (export "wasi:cli/run@0.2.12#run") (result i32)
    (local $socket i32) (local $left i32)
    (call $create (i32.const 0) (i32.const 64))
    (if (call $fail (i32.const 64)) (then (return (i32.const 1))))
    (local.set $socket (i32.load (i32.const 68)))
    (call $bind (local.get $socket) (call $network) ADDRESS (i32.const 64))
    (if (call $fail (i32.const 64)) (then (return (i32.const 1))))
    (call $bound (local.get $socket) (i32.const 64))
    (call $local (local.get $socket) (i32.const 64))
    (if (i32.eqz (call $is (i32.const 64) (i32.const 0))) (then (return (i32.const 1))))
    (call $listen (local.get $socket) (i32.const 64))
    (if (call $fail (i32.const 64)) (then (return (i32.const 1))))
    (call $listening (local.get $socket) (i32.const 64))
    (call $local (local.get $socket) (i32.const 64))
    (if (i32.eqz (call $is (i32.const 64) (i32.const 0))) (then (return (i32.const 1))))
    (local.set $left (i32.const 2))
    (loop $next
      (call $block (call $subscribe (local.get $socket)))
      (call $accept (local.get $socket) (i32.const 64))
      (br_if $next (call $fail (i32.const 64)))
      (call $local (i32.load (i32.const 68)) (i32.const 64))
      (if (i32.eqz (call $is (i32.const 64) (i32.const 0x0100007f))) (then (return (i32.const 1))))
      (br_if $next (local.tee $left (i32.sub (local.get $left) (i32.const 1)))))
    (i32.const 0)))"#;

const UDP_P2: &str = r#"(module
  (import "wasi:io/poll@0.2.12" "[method]pollable.block" (func $block (param i32)))
  (import "wasi:sockets/instance-network@0.2.12" "instance-network" (func $network (result i32)))
  (import "wasi:sockets/udp-create-socket@0.2.12" "create-udp-socket" (func $create (param i32 i32)))
  (import "wasi:sockets/udp@0.2.12" "[method]udp-socket.start-bind" (func $bind (param i32 i32 i32 i32 i32 i32 i32 i32 i32 i32 i32 i32 i32 i32 i32)))
  (import "wasi:sockets/udp@0.2.12" "[method]udp-socket.finish-bind" (func $bound (param i32 i32)))
  (import "wasi:sockets/udp@0.2.12" "[method]udp-socket.stream" (func $stream (param i32 i32 i32 i32 i32 i32 i32 i32 i32 i32 i32 i32 i32 i32 i32)))
  (import "wasi:sockets/udp@0.2.12" "[method]udp-socket.local-address" (func $local (param i32 i32)))
  (import "wasi:sockets/udp@0.2.12" "[method]incoming-datagram-stream.subscribe" (func $subscribe (param i32) (result i32)))
  (import "wasi:sockets/udp@0.2.12" "[method]incoming-datagram-stream.receive" (func $receive (param i32 i64 i32)))
  COMMON
  (func (export "wasi:cli/run@0.2.12#run") (result i32)
    (local $socket i32) (local $incoming i32)
    (call $create (i32.const 0) (i32.const 64))
    (if (call $fail (i32.const 64)) (then (return (i32.const 1))))
    (local.set $socket (i32.load (i32.const 68)))
    (call $bind (local.get $socket) (call $network) ADDRESS (i32.const 64))
    (if (call $fail (i32.const 64)) (then (return (i32.const 1))))
    (call $bound (local.get $socket) (i32.const 64))
    (call $local (local.get $socket) (i32.const 64))
    (if (i32.eqz (call $is (i32.const 64) (i32.const 0))) (then (return (i32.const 1))))
    (call $stream (local.get $socket) (i32.const 0) ADDRESS (i32.const 64))
    (if (call $fail (i32.const 64)) (then (return (i32.const 1))))
    (local.set $incoming (i32.load (i32.const 68)))
    (loop $next
      (call $block (call $subscribe (local.get $incoming)))
      (call $receive (local.get $incoming) (i64.const 1) (i32.const 64))
      (if (call $fail (i32.const 64)) (then (return (i32.const 1))))
      (br_if $next (i32.eqz (i32.load (i32.const 72))))
      (br_if $next (i32.eqz (i32.load offset=4 (i32.load (i32.const 68))))))
    (i32.const 0)))"#;

const TCP_P3: &str = r#"(module
  (import "wasi:sockets/types@0.3.0" "[static]tcp-socket.create" (func $create (param i32 i32)))
  (import "wasi:sockets/types@0.3.0" "[method]tcp-socket.bind" (func $bind (param i32 i32 i32 i32 i32 i32 i32 i32 i32 i32 i32 i32 i32 i32)))
  (import "wasi:sockets/types@0.3.0" "[method]tcp-socket.listen" (func $listen (param i32 i32)))
  (import "wasi:sockets/types@0.3.0" "[stream-read-0][method]tcp-socket.listen" (func $accept (param i32 i32 i32) (result i32)))
  (import "wasi:sockets/types@0.3.0" "[method]tcp-socket.get-local-address" (func $local (param i32 i32)))
  COMMON
  (func (export "wasi:cli/run@0.3.0#run") (result i32)
    (local $socket i32) (local $incoming i32) (local $left i32)
    (call $create (i32.const 0) (i32.const 64))
    (if (call $fail (i32.const 64)) (then (return (i32.const 1))))
    (local.set $socket (i32.load (i32.const 68)))
    (call $bind (local.get $socket) ADDRESS (i32.const 64))
    (if (call $fail (i32.const 64)) (then (return (i32.const 1))))
    (call $local (local.get $socket) (i32.const 64))
    (if (i32.eqz (call $is (i32.const 64) (i32.const 0))) (then (return (i32.const 1))))
    (call $listen (local.get $socket) (i32.const 64))
    (if (call $fail (i32.const 64)) (then (return (i32.const 1))))
    (local.set $incoming (i32.load (i32.const 68)))
    (call $local (local.get $socket) (i32.const 64))
    (if (i32.eqz (call $is (i32.const 64) (i32.const 0))) (then (return (i32.const 1))))
    (local.set $left (i32.const 2))
    (loop $next
      (br_if $next (i32.ne (call $accept (local.get $incoming) (i32.const 128) (i32.const 1)) (i32.const 16)))
      (call $local (i32.load (i32.const 128)) (i32.const 64))
      (if (i32.eqz (call $is (i32.const 64) (i32.const 0x0100007f))) (then (return (i32.const 1))))
      (br_if $next (local.tee $left (i32.sub (local.get $left) (i32.const 1)))))
    (i32.const 0)))"#;

const UDP_P3: &str = r#"(module
  (import "wasi:sockets/types@0.3.0" "[static]udp-socket.create" (func $create (param i32 i32)))
  (import "wasi:sockets/types@0.3.0" "[method]udp-socket.bind" (func $bind (param i32 i32 i32 i32 i32 i32 i32 i32 i32 i32 i32 i32 i32 i32)))
  (import "wasi:sockets/types@0.3.0" "[method]udp-socket.receive" (func $receive (param i32 i32)))
  (import "wasi:sockets/types@0.3.0" "[method]udp-socket.get-local-address" (func $local (param i32 i32)))
  COMMON
  (func (export "wasi:cli/run@0.3.0#run") (result i32)
    (local $socket i32)
    (call $create (i32.const 0) (i32.const 64))
    (if (call $fail (i32.const 64)) (then (return (i32.const 1))))
    (local.set $socket (i32.load (i32.const 68)))
    (call $bind (local.get $socket) ADDRESS (i32.const 64))
    (if (call $fail (i32.const 64)) (then (return (i32.const 1))))
    (call $local (local.get $socket) (i32.const 64))
    (if (i32.eqz (call $is (i32.const 64) (i32.const 0))) (then (return (i32.const 1))))
    (loop $next
      (call $receive (local.get $socket) (i32.const 64))
      (if (call $fail (i32.const 64)) (then (return (i32.const 1))))
      (br_if $next (i32.eqz (i32.load (i32.const 72)))))
    (i32.const 0)))"#;

/// The component of `source` over `wit`'s world `world`, binding the port
/// `asked` and to be told `told`.
fn guest(source: &str, wit: &[&str], world: &str, asked: u16, told: u16) -> Vec<u8> {
    let source = source.replace("COMMON", COMMON).replace("ADDRESS", ASKED).replace("ASKED", &asked.to_string()).replace("TOLD", &told.to_string());
    let mut module = wat::parse_str(&source).expect("the guest's WAT");
    let mut resolve = wit_parser::Resolve::default();
    resolve.all_features = true;
    let mut package = None;
    for (i, text) in wit.iter().enumerate() {
        package = Some(resolve.push_str(format!("{i}.wit"), text).expect("the guest's WIT"));
    }
    let world = resolve.select_world(&[package.unwrap()], Some(world)).expect("the guest's world");
    embed_component_metadata(&mut module, &resolve, world, StringEncoding::UTF8, false).expect("embed the world");
    ComponentEncoder::default().module(&module).expect("the guest's module").validate(true).encode().expect("the guest's component")
}

/// The host: it moves the guest's bind to 127.0.0.1 at `REAL`, or (with no
/// `REAL`) denies it, and prints every use it is asked about.
const HOST: &str = r#"import env
import fs
import wasmhost

effect fn main() -> Unit = {
  let asked = int.parse(env.get("ASKED") ?? "")!
  let real = int.parse(env.get("REAL") ?? "0")!
  let policy = wasmhost.GuestPolicy {
    sockets: true,
    lookups: false,
    socket: (used, address, port) => {
      // A peer's port is the system's choice.
      let shown = if port == asked or port == real then "${address}:${port}" else address
      println("  ${used} ${shown}")
      match used {
        "TcpBind" | "UdpBind" => if real == 0 then Deny else BindAt(env.get("AT") ?? "127.0.0.1", real),
        _ => if env.get("MOVE_ALL") == none then Allow else BindAt("127.0.0.1", real),
      }
    },
    lookup: (name) => none,
    request: (r) => Refuse,
    sent: (r, s) => (),
  }
  let run = wasmhost.run_with(fs.read_bytes("guest.wasm")!, wasmhost.GuestCommand {}, policy)!
  match run.ended {
    Exited(code) => println("exited ${code}"),
    _ => println("did not exit"),
  }
}
"#;

/// A port nothing holds, for TCP and for UDP.
fn free_port() -> u16 {
    loop {
        let tcp = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = tcp.local_addr().unwrap().port();
        if UdpSocket::bind(("127.0.0.1", port)).is_ok() {
            return port;
        }
    }
}

struct Host(Child);

impl Drop for Host {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn start(root: &Path, leg: &[&str], env: &[(&str, String)]) -> Host {
    let mut command = Command::new(almide());
    command.current_dir(root).arg("run").arg("host.almd").args(leg).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    Host(command.envs(env.iter().map(|(name, value)| (name, value))).spawn().expect("run the host"))
}

fn finish(mut host: Host) -> (String, String) {
    let read = |from: &mut dyn std::io::Read| {
        let mut text = String::new();
        from.read_to_string(&mut text).unwrap();
        text
    };
    let stdout = read(host.0.stdout.as_mut().unwrap());
    let stderr = read(host.0.stderr.as_mut().unwrap());
    host.0.wait().unwrap();
    (stdout, stderr)
}

/// Tries `ready` until it holds, for as long as the host runs (its native
/// build included).
fn wait_until(host: &mut Host, what: &str, mut ready: impl FnMut() -> bool) {
    let since = Instant::now();
    while !ready() {
        if let Some(status) = host.0.try_wait().unwrap() {
            let mut said = String::new();
            let _ = std::io::Read::read_to_string(host.0.stdout.as_mut().unwrap(), &mut said);
            let _ = std::io::Read::read_to_string(host.0.stderr.as_mut().unwrap(), &mut said);
            panic!("the host ended ({status}) before {what}:\n{said}");
        }
        assert!(since.elapsed() < Duration::from_secs(1200), "{what} did not happen");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Whether a UDP socket is open at `port`: a datagram to a closed one comes
/// back as a refusal. The datagram is empty, which the guests read past.
fn udp_open(port: u16) -> bool {
    let probe = UdpSocket::bind("127.0.0.1:0").unwrap();
    probe.connect(("127.0.0.1", port)).unwrap();
    probe.set_read_timeout(Some(Duration::from_millis(200))).unwrap();
    probe.send(&[]).is_ok() && !matches!(probe.recv(&mut [0; 1]), Err(error) if error.kind() == ErrorKind::ConnectionRefused)
}

fn tcp_open(port: u16) -> bool {
    TcpStream::connect(("127.0.0.1", port)).is_ok()
}

const LEGS: &[&[&str]] = &[&[], &["--target", "wasm"]];

#[test]
fn a_bind_the_policy_moves_is_made_there_and_the_guest_is_told_its_own_address() {
    for (label, source, wit, world) in [("TCP, WASI 0.2", TCP_P2, WIT_P2, "tcp"), ("UDP, WASI 0.2", UDP_P2, WIT_P2, "udp"), ("TCP, WASI 0.3", TCP_P3, WIT_P3, "tcp"), ("UDP, WASI 0.3", UDP_P3, WIT_P3, "udp")] {
        let dir = tempfile::tempdir().unwrap();
        let (asked, real) = (free_port(), free_port());
        std::fs::write(dir.path().join("host.almd"), HOST).unwrap();
        std::fs::write(dir.path().join("guest.wasm"), guest(source, wit, world, asked, asked)).unwrap();
        for leg in LEGS {
            let label = format!("{label} {leg:?}");
            let mut host = start(dir.path(), leg, &[("ASKED", asked.to_string()), ("REAL", real.to_string())]);
            let expected = if world == "tcp" {
                // The first connection shows the guest is listening, the
                // second lets it end.
                wait_until(&mut host, &label, || tcp_open(real));
                assert!(!tcp_open(asked), "{label}: something listens at the address the guest asked for");
                assert!(tcp_open(real), "{label}: the guest is still listening");
                format!("  TcpBind 0.0.0.0:{asked}\n  TcpListen 127.0.0.1:{real}\n  TcpAccept 127.0.0.1\n  TcpAccept 127.0.0.1\nexited 0\n")
            } else {
                wait_until(&mut host, &label, || udp_open(real));
                assert!(!udp_open(asked), "{label}: something is open at the address the guest asked for");
                let sender = UdpSocket::bind("127.0.0.1:0").unwrap();
                sender.send_to(b"go", ("127.0.0.1", real)).unwrap();
                format!("  UdpBind 0.0.0.0:{asked}\n  UdpReceive 127.0.0.1\nexited 0\n")
            };
            let (stdout, stderr) = finish(host);
            // How many probes it took differs from run to run.
            let mut lines: Vec<&str> = stdout.lines().collect();
            if world == "udp" {
                lines.dedup();
            }
            assert_eq!(lines.join("\n") + "\n", expected, "{label} stderr:\n{stderr}");
        }
    }
}

/// `BindAt` is an answer to a bind the guest asks for; a listen answered so
/// is denied.
#[test]
fn a_use_that_is_no_bind_cannot_be_moved() {
    let dir = tempfile::tempdir().unwrap();
    let (asked, real) = (free_port(), free_port());
    std::fs::write(dir.path().join("host.almd"), HOST).unwrap();
    for (source, wit) in [(TCP_P2, WIT_P2), (TCP_P3, WIT_P3)] {
        std::fs::write(dir.path().join("guest.wasm"), guest(source, wit, "tcp", asked, asked)).unwrap();
        for leg in LEGS {
            let env = [("ASKED", asked.to_string()), ("REAL", real.to_string()), ("MOVE_ALL", "1".to_string())];
            let (stdout, stderr) = finish(start(dir.path(), leg, &env));
            assert_eq!(stdout, format!("  TcpBind 0.0.0.0:{asked}\n  TcpListen 127.0.0.1:{real}\nexited 1\n"), "{leg:?} stderr:\n{stderr}");
        }
    }
}

/// A guest that asks for port 0 is told the port its socket got, at the
/// address it asked for.
#[test]
fn a_moved_bind_of_port_0_is_told_the_port_the_socket_got() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("host.almd"), HOST).unwrap();
    for leg in LEGS {
        let real = free_port();
        std::fs::write(dir.path().join("guest.wasm"), guest(UDP_P3, WIT_P3, "udp", 0, real)).unwrap();
        let mut host = start(dir.path(), leg, &[("ASKED", "0".to_string()), ("REAL", real.to_string())]);
        wait_until(&mut host, "a bind of port 0", || udp_open(real));
        UdpSocket::bind("127.0.0.1:0").unwrap().send_to(b"go", ("127.0.0.1", real)).unwrap();
        let (stdout, stderr) = finish(host);
        assert!(stdout.starts_with("  UdpBind 0.0.0.0:0\n") && stdout.ends_with("exited 0\n"), "{leg:?}: {stdout}{stderr}");
    }
}

#[test]
fn a_bind_the_policy_denies_or_moves_nowhere_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let (asked, real) = (free_port(), free_port());
    std::fs::write(dir.path().join("host.almd"), HOST).unwrap();
    for (source, wit, world) in [(TCP_P2, WIT_P2, "tcp"), (UDP_P3, WIT_P3, "udp")] {
        std::fs::write(dir.path().join("guest.wasm"), guest(source, wit, world, asked, asked)).unwrap();
        for leg in LEGS {
            for env in [&[("REAL", "0")][..], &[("REAL", "70000")], &[("REAL", &real.to_string()), ("AT", "localhost")], &[("REAL", &real.to_string()), ("AT", "::1")]] {
                let mut env: Vec<(&str, String)> = env.iter().map(|(name, value)| (*name, value.to_string())).collect();
                env.push(("ASKED", asked.to_string()));
                let (stdout, stderr) = finish(start(dir.path(), leg, &env));
                let bind = if world == "tcp" { "TcpBind" } else { "UdpBind" };
                assert_eq!(stdout, format!("  {bind} 0.0.0.0:{asked}\nexited 1\n"), "{world} {leg:?} {env:?} stderr:\n{stderr}");
            }
        }
    }
}
