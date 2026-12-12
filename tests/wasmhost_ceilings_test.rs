//! What a guest is held to (ADR-0043), by guests that try to get past it: the
//! deadline while it is being instantiated, one `memory_bytes` for all its
//! memories and tables, a served guest stopped once its client was told 500,
//! no lookup asked of a policy that allows none, and no writable directory
//! where its compiled code is kept. The host runs natively and compiled to
//! wasm (the embedded host), and answers the same on both.
#![cfg(unix)]
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const LEGS: [&[&str]; 2] = [&[], &["--target", "wasm"]];

fn almide() -> String {
    std::env::var("ALMIDE_BIN").unwrap_or_else(|_| env!("CARGO_BIN_EXE_almide").to_string())
}

fn run(dir: &Path, args: &[&str], envs: &[(&str, &str)]) -> String {
    let out = Command::new(almide()).args(args).envs(envs.iter().copied()).current_dir(dir).output().expect("run almide");
    assert!(out.status.success(), "almide {args:?}:\n{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).to_string()
}

fn run_host(dir: &Path, leg: &[&str]) -> String {
    let mut args = vec!["run", "host.almd"];
    args.extend(leg);
    run(dir, &args, &[])
}

fn write(dir: &Path, name: &str, text: &str) {
    let bytes = if name.ends_with(".wasm") { wat::parse_str(text).expect("the guest") } else { text.as_bytes().to_vec() };
    std::fs::write(dir.join(name), bytes).expect("write");
}

/// Waits eight seconds on the clock, from `at`.
fn sleeps(at: &str) -> String {
    format!(
        r#"(module
  (import "wasi_snapshot_preview1" "poll_oneoff" (func $poll (param i32 i32 i32 i32) (result i32)))
  (memory (export "memory") 1)
  (func $sleep
    (i64.store (i32.const 0) (i64.const 1))
    (i32.store (i32.const 16) (i32.const 1))
    (i64.store (i32.const 24) (i64.const 8000000000))
    (drop (call $poll (i32.const 0) (i32.const 100) (i32.const 1) (i32.const 200))))
  {at})"#
    )
}

const ENDS: &str = r#"import fs
import wasmhost

fn ending(e: wasmhost.GuestEnd) -> String = match e {
  Exited(code) => "exited ${code}",
  PastDeadline => "past its deadline",
  OutOfFuel => "out of fuel",
  Trapped(why) => "trapped",
}

effect fn show(label: String, file: String, c: wasmhost.GuestCommand) -> Unit = {
  let wasm = fs.read_bytes(file)!
  let g = wasmhost.guest("held")
  let once = match wasmhost.run(wasm, c) {
    ok(run) => ending(run.ended),
    err(_) => "not started",
  }
  let _ = wasmhost.prepare(g, wasm, c, 0)!
  let invoked = match wasmhost.invoke(g, wasmhost.GuestCall {}) {
    ok(Finished(run)) => ending(run.ended),
    ok(PoolFull) => "no place",
    err(_) => "not started",
  }
  println("${label}: ${once}, ${invoked}")
}

effect fn main() -> Unit = {
"#;

#[test]
fn a_guest_that_never_gets_to_its_entry_point_is_stopped_at_its_deadline_and_its_fuel() {
    let dir = tempfile::tempdir().expect("tempdir");
    write(dir.path(), "waits.wasm", &sleeps("(start $sleep) (func (export \"_start\"))"));
    write(dir.path(), "spins.wasm", "(module (func $spin (loop $l (br $l))) (start $spin) (func (export \"_start\")))");
    write(dir.path(), "host.almd", &format!("{ENDS}  show(\"waits\", \"waits.wasm\", wasmhost.GuestCommand {{ timeout_ms: 300 }})!\n  show(\"spins\", \"spins.wasm\", wasmhost.GuestCommand {{ timeout_ms: 300 }})!\n  show(\"burns\", \"spins.wasm\", wasmhost.GuestCommand {{ fuel: 100000 }})!\n}}\n"));
    run(dir.path(), &["build", "host.almd", "-o", "host"], &[]);
    let native = Instant::now();
    let out = Command::new(dir.path().join("host")).current_dir(dir.path()).output().expect("the host");
    assert!(native.elapsed() < Duration::from_secs(8), "a waiting start function outlived its deadline: {:?}", native.elapsed());
    let want = "waits: past its deadline, past its deadline\nspins: past its deadline, past its deadline\nburns: out of fuel, out of fuel\n";
    assert_eq!(String::from_utf8_lossy(&out.stdout), want, "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(run_host(dir.path(), LEGS[1]), want);
}

/// Takes pages of 64 KiB from four memories in turn until it is refused, and
/// exits with how many it has.
const MEMORIES: &str = r#"(module
  (import "wasi_snapshot_preview1" "proc_exit" (func $exit (param i32)))
  (memory (export "memory") 1) (memory $b 1) (memory $c 1) (memory $d 1)
  (global $had (mut i32) (i32.const 4))
  (func $one (param i32)
    (if (i32.eq (local.get 0) (i32.const -1)) (then (call $exit (global.get $had))))
    (global.set $had (i32.add (global.get $had) (i32.const 1)))
    (if (i32.gt_u (global.get $had) (i32.const 100)) (then (call $exit (global.get $had)))))
  (func (export "_start")
    (loop $again
      (call $one (memory.grow $b (i32.const 1)))
      (call $one (memory.grow $c (i32.const 1)))
      (call $one (memory.grow $d (i32.const 1)))
      (br $again))))"#;

/// Takes a table of eight thousand elements at a time, 64 KB each.
const TABLES: &str = r#"(module
  (import "wasi_snapshot_preview1" "proc_exit" (func $exit (param i32)))
  (memory (export "memory") 1) (table $t 0 funcref) (table $u 0 externref)
  (global $had (mut i32) (i32.const 0))
  (func $one (param i32)
    (if (i32.eq (local.get 0) (i32.const -1)) (then (call $exit (global.get $had))))
    (global.set $had (i32.add (global.get $had) (i32.const 1)))
    (if (i32.gt_u (global.get $had) (i32.const 100)) (then (call $exit (global.get $had)))))
  (func (export "_start")
    (loop $again
      (call $one (table.grow $t (ref.null func) (i32.const 8192)))
      (call $one (table.grow $u (ref.null extern) (i32.const 8192)))
      (br $again))))"#;

#[test]
fn memory_bytes_is_one_ceiling_for_every_memory_and_table_of_a_guest() {
    let dir = tempfile::tempdir().expect("tempdir");
    write(dir.path(), "memories.wasm", MEMORIES);
    write(dir.path(), "tables.wasm", TABLES);
    write(dir.path(), "begins.wasm", "(module (memory (export \"memory\") 9) (memory 9) (func (export \"_start\")))");
    write(dir.path(), "table.wasm", "(module (memory (export \"memory\") 1) (table 1000000 funcref) (func (export \"_start\")))");
    // Sixteen pages, one mebibyte.
    let held = ["memories", "tables", "begins", "table"].map(|name| format!("  show(\"{name}\", \"{name}.wasm\", wasmhost.GuestCommand {{ memory_bytes: 1048576 }})!\n"));
    write(dir.path(), "host.almd", &format!("{}{}}}\n", ENDS.replace("  let _ = wasmhost.prepare(g, wasm, c, 0)!\n  let invoked = match wasmhost.invoke(g, wasmhost.GuestCall {})", "  let invoked = match wasmhost.run(wasm, c) {\n    ok(run) => ok(Finished(run)),\n    err(why) => err(why),\n  }\n  let again = match invoked").replace("${invoked}", "${again}"), held.concat()));
    for leg in LEGS {
        assert_eq!(
            run_host(dir.path(), leg),
            "memories: exited 16, exited 16\ntables: exited 15, exited 15\nbegins: not started, not started\ntable: not started, not started\n",
            "{leg:?}"
        );
    }
}

/// Looks its first argument up and says what came of it.
const LOOKS: &str = r#"import env
import net

effect fn main() -> Unit = match net.lookup_host(list.get(env.args(), 0) ?? "") {
  ok(found) => println("found ${list.len(found)}"),
  err(_) => println("refused"),
}
"#;

const ASKED: &str = r#"import fs
import wasmhost

effect fn lookup(name: String) -> Option[List[String]] = {
  println("asked for ${name}")
  some(["192.0.2.1"])
}

effect fn show(lookups: Bool) -> Unit = {
  let policy = wasmhost.GuestPolicy { sockets: true, lookups: lookups, socket: (_, _, _) => wasmhost.Allow, lookup: lookup, request: (_) => wasmhost.Refuse, sent: (_, _) => () }
  let run = wasmhost.run_with(fs.read_bytes("looks.wasm")!, wasmhost.GuestCommand { args: ["looks", "secret.test"], capture: 1024 }, policy)!
  println("${lookups}: ${string.trim(bytes.to_string_lossy(run.stdout))}")
}

effect fn main() -> Unit = {
  show(false)!
  show(true)!
}
"#;

#[test]
fn a_policy_without_lookups_is_asked_for_none() {
    let dir = tempfile::tempdir().expect("tempdir");
    write(dir.path(), "looks.almd", LOOKS);
    write(dir.path(), "host.almd", ASKED);
    let build = ["build", "looks.almd", "--target", "wasm", "--component", "-o", "looks.wasm"];
    for p3 in [false, true] {
        if p3 {
            run(dir.path(), &[&build[..], &["--allow-switch", "ALMIDE_COMPONENT_P3"]].concat(), &[("ALMIDE_COMPONENT_P3", "1")]);
        } else {
            run(dir.path(), &build, &[]);
        }
        for leg in LEGS {
            assert_eq!(run_host(dir.path(), leg), "false: refused\nasked for secret.test\ntrue: found 1\n", "WASI 0.{} {leg:?}", if p3 { 3 } else { 2 });
        }
    }
}

const KEEPS: &str = r#"import env
import fs
import wasmhost

effect fn main() -> Unit = {
  let wasm = fs.read_bytes("guest.wasm")!
  for pair in env.args() {
    let names = string.split(pair, ",")
    let given = list.get(names, 0) ?? ""
    let dir = if string.starts_with(given, "ro:") then fs.preopen_read(string.slice(given, 3, string.len(given)), "/d")! else fs.preopen_write(given, "/d")!
    let keep = fs.preopen_write(list.get(names, 1) ?? "", "")!
    let c = wasmhost.GuestCommand { dirs: [dir], compiled_dir: some(keep) }
    let ran = match wasmhost.run(wasm, c) {
      ok(_) => "ran",
      err(why) => if string.contains(why, "the guest may write") then "refused" else why,
    }
    let prepared = match wasmhost.prepare(wasmhost.guest("g"), wasm, c, 0) {
      ok(_) => "prepared",
      err(_) => "refused",
    }
    println("${pair}: ${ran}, ${prepared}")
  }
}
"#;

#[test]
fn a_guest_is_not_run_where_it_could_write_its_own_compiled_code() {
    for leg in LEGS {
        let dir = tempfile::tempdir().expect("tempdir");
        write(dir.path(), "guest.wasm", "(module (memory (export \"memory\") 1) (func (export \"_start\")))");
        write(dir.path(), "host.almd", KEEPS);
        std::fs::create_dir_all(dir.path().join("data/cache/inner")).expect("mkdir");
        std::fs::create_dir_all(dir.path().join("data-beside")).expect("mkdir");
        std::os::unix::fs::symlink(dir.path().join("data"), dir.path().join("link")).expect("link");
        let pairs = ["data,data/cache", "data/cache,data/cache", "data/cache/inner,data/cache", "link,data/cache", "data,link/cache", "data/cache/inner/../..,data/cache", "ro:data,data/cache", "data-beside,data/cache", "data/cache,data-beside"];
        let mut args = vec!["run", "host.almd"];
        args.extend(leg);
        args.push("--");
        args.extend(pairs);
        let want: String = pairs.iter().enumerate().map(|(i, pair)| format!("{pair}: {}\n", if i < 6 { "refused, refused" } else { "ran, prepared" })).collect();
        assert_eq!(run(dir.path(), &args, &[]), want, "{leg:?}");
    }
}

/// Answers at once, computes without end, waits without end, or computes with
/// a pause now and then, in which its instance may see the deadline pass and
/// go on.
const SERVED: &str = r#"import env
import http

effect fn main() -> Unit = http.serve(8080, (req) => match http.path(req) {
  "/spin" => {
    var n = 0
    while n >= 0 {
      n = (n + 1) % 1000
    }
    http.response(200, "never")
  },
  "/wait" => {
    env.sleep_ms(3600000)
    http.response(200, "never")
  },
  "/pause" => {
    var n = 0
    while n >= 0 {
      for i in 0..<3000000 {
        n = (n + i) % 1000
      }
      env.sleep_ms(1)
    }
    http.response(200, "never")
  },
  _ => http.response(200, "here"),
})
"#;

const SERVES: &str = r#"import fs
import wasmhost

fn policy() -> wasmhost.GuestPolicy = {
  sockets: false,
  lookups: false,
  socket: (_, _, _) => wasmhost.Deny,
  lookup: (_) => none,
  request: (_) => wasmhost.Refuse,
  sent: (_, _) => (),
}

effect fn main() -> Unit = {
  let site = wasmhost.listen(fs.read_bytes("guest.wasm")!, wasmhost.GuestCommand { timeout_ms: 700 }, wasmhost.GuestService { port: 0, max_in_flight: 2 })!
  println("${site.port}")
  wasmhost.serve(site, wasmhost.answers(policy()))!
}
"#;

struct Serving(Child, u16);

impl Serving {
    fn start(mut command: Command, dir: &Path) -> Serving {
        let mut child = command.current_dir(dir).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().expect("starts the host");
        let mut first = String::new();
        BufReader::new(child.stdout.take().expect("its stdout")).read_line(&mut first).expect("its port");
        let port = first.trim().parse().unwrap_or_else(|_| panic!("not a port: {first:?}"));
        Serving(child, port)
    }

    /// The processor time it has used, in seconds.
    fn computed(&self) -> f64 {
        let out = Command::new("ps").args(["-o", "time=", "-p", &self.0.id().to_string()]).output().expect("ps");
        String::from_utf8_lossy(&out.stdout).trim().split(':').fold(0.0, |sum, part| sum * 60.0 + part.parse::<f64>().expect("a time"))
    }
}

impl Drop for Serving {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn status(port: u16, path: &str) -> String {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connects");
    stream.set_read_timeout(Some(Duration::from_secs(30))).expect("a deadline");
    write!(stream, "GET {path} HTTP/1.1\r\nhost: guest.test\r\nconnection: close\r\n\r\n").expect("sends");
    let mut answer = String::new();
    stream.read_to_string(&mut answer).expect("an answer");
    answer.split(' ').nth(1).unwrap_or("").to_string()
}

/// A guest past its deadline is gone soon after its client was told: the host
/// computes nothing more for it, and its place is another request's.
#[test]
fn a_served_guest_past_its_deadline_is_stopped_and_not_only_given_up() {
    let dir = tempfile::tempdir().expect("tempdir");
    write(dir.path(), "guest.almd", SERVED);
    write(dir.path(), "host.almd", SERVES);
    run(dir.path(), &["build", "guest.almd", "--target", "wasm", "-o", "guest.wasm"], &[]);
    run(dir.path(), &["build", "host.almd", "-o", "host"], &[]);
    for leg in LEGS {
        let mut command = Command::new(if leg.is_empty() { dir.path().join("host").into_os_string() } else { almide().into() });
        if !leg.is_empty() {
            command.args(["run", "host.almd"]).args(leg);
        }
        let host = Serving::start(command, dir.path());
        assert_eq!(status(host.1, "/"), "200", "{leg:?}");
        for path in ["/pause", "/spin", "/wait"] {
            std::thread::scope(|scope| {
                let asking: Vec<_> = (0..2).map(|_| scope.spawn(|| status(host.1, path))).collect();
                for one in asking {
                    assert_eq!(one.join().expect("answered"), "500", "{leg:?} {path}");
                }
            });
            std::thread::sleep(Duration::from_secs(1));
            let before = host.computed();
            std::thread::sleep(Duration::from_secs(3));
            let more = host.computed() - before;
            assert!(more < 1.5, "{leg:?} {path}: {more} s of processor time in 3 s after every client was answered");
            assert_eq!(status(host.1, "/"), "200", "{leg:?} after {path}: both places are free again");
        }
    }
}
