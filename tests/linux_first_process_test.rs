//! `linux` (ADR-0044, #5140, #5141) as process 1 of a system of its own.
//!
//! The program below runs in fresh user, pid, mount and network namespaces
//! (`unshare`), where an ordinary user's process is process 1, holds every
//! capability over those namespaces and finds an interface that is down and
//! nothing but what it inherited mounted. It does what Nautra does when a
//! kernel starts it: mounts a file system, brings the network up, starts its
//! workload, passes signals on, waits for orphans, and powers off, which in a
//! pid namespace ends the namespace.
//!
//! What only a machine can show is left to one (Nautra's `bench/microvm`): that
//! a kernel with nothing mounted starts the program, that `power_off` turns the
//! machine off, and how long the start takes.
//!
//! A host that gives an ordinary user no user namespace (Ubuntu 24.04's
//! AppArmor rule) runs it through `sudo -n` where that asks for nothing, as on
//! GitHub's runners. With neither, the test fails rather than pass unrun.
#![cfg(target_os = "linux")]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn almide() -> String {
    std::env::var("ALMIDE_BIN").unwrap_or_else(|_| env!("CARGO_BIN_EXE_almide").to_string())
}

fn said(o: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
}

fn build(name: &str, source: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("almide-linux-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(dir.join("src/main.almd"), source).unwrap();
    let o = Command::new(almide()).current_dir(&dir).args(["build", "src/main.almd", "-o", "app"]).output().expect("almide build");
    assert!(o.status.success(), "{}", said(&o));
    dir
}

const SPACES: &[&str] = &["--pid", "--fork", "--mount", "--net", "--propagation", "private"];

/// `program` as process 1 of namespaces of its own.
fn as_process_1(dir: &Path, args: &[&str]) -> Output {
    let user = ["unshare", "--user", "--map-root-user"];
    let sudo = ["sudo", "-n", "unshare"];
    let open = |how: &[&str]| Command::new(how[0]).args(&how[1..]).args(SPACES).arg("true").output().is_ok_and(|o| o.status.success());
    let how: &[&str] = if open(&user) {
        &user
    } else if open(&sudo) {
        &sudo
    } else {
        panic!("this host opens no namespace for the test, neither `unshare --user` nor `sudo -n unshare`")
    };
    Command::new(how[0]).args(&how[1..]).args(SPACES).arg(dir.join("app")).args(args).current_dir(dir).output().expect("unshare")
}

const FIRST_PROCESS: &str = r##"import env
import fs
import linux
import net
import process

fn said(r: Result[Unit, String]) -> String = match r {
  ok(_) => "ok",
  err(e) => e,
}

effect fn route(line: String) -> Bool = {
  let words = string.split(line, "\t")
  list.get(words, 0) == some("lo") and list.get(words, 1) == some("00000000") and list.get(words, 2) == some("0100000A")
}

effect fn stand() -> Int = match linux.wait_workload(50)! {
  some(code) => code,
  none => stand()!,
}

effect fn main() -> Unit = {
  println("pid ${process.pid()}")
  // /proc still shows the outer namespace's processes until this mount.
  println("proc ${said(linux.mount(linux.Mount { source: "proc", target: "/proc", fstype: "proc", nosuid: true, nodev: true, noexec: true }))}")
  let mounts = fs.read_text("/proc/self/mounts")!
  let last = string.lines(mounts) |> list.filter((l) => string.contains(l, " /proc proc ")) |> list.last
  println("flags ${string.contains(last ?? "", "nosuid,nodev,noexec")}")
  fs.mkdir_p("kept")!
  println("tmpfs ${said(linux.mount(linux.Mount { source: "tmpfs", target: "kept", fstype: "tmpfs", data: "mode=0700,size=64k" }))}")
  fs.write_text("kept/file", "in memory")!
  println("readonly ${said(linux.mount(linux.Mount { source: "tmpfs", target: "kept", fstype: "tmpfs", readonly: true }))}")
  println("write ${match fs.write_text("kept/file", "x") { ok(_) => "ok", err(e) => if string.contains(e, "os error 30") then "read-only" else e }}")

  let ip = net.parse_ip("10.0.0.2")!
  println("up ${said(linux.interface_up("lo"))}")
  println("address ${said(linux.add_address("lo", ip, 24))}")
  println("again ${said(linux.add_address("lo", ip, 24))}")
  println("v6 ${said(linux.add_address("lo", net.parse_ip("fd00::2")!, 64))}")
  let gateway = net.parse_ip("10.0.0.1")!
  println("route ${said(linux.set_default_route("lo", gateway))}")
  println("same route ${said(linux.set_default_route("lo", gateway))}")
  let routes = string.lines(fs.read_text("/proc/net/route")!)
  println("default routes ${list.len(list.filter(routes, (l) => route(l)!)!)}")
  // A socket bound to the new address: the interface has it and is up.
  let heard = net.tcp_listen("10.0.0.2", 0)!
  println("listens ${net.tcp_local_port(heard)! > 0}")

  // The workload leaves orphans behind, is told SIGTERM by process 1's own
  // SIGTERM, and ends with 42.
  let _ = linux.start_workload("/bin/sh", ["-c", "trap 'exit 42' TERM; (sleep 0.05 &); (sleep 0.05 &); sleep 0.2; kill -TERM 1; while :; do sleep 0.02; done"])!
  println("code ${stand()!}")
  // Every orphan was waited for: the one process left is this one.
  let left = fs.list_dir("/proc")! |> list.filter((n) => string.is_digit(n))
  println("left ${list.len(list.filter(left, (n) => string.contains(fs.read_text("/proc/${n}/stat") ?? "", ") Z "))) }")
  println("off")
  linux.power_off()!
  println("still here")
}
"##;

#[test]
fn a_first_process_mounts_connects_supervises_and_powers_off() {
    let dir = build("first", FIRST_PROCESS);
    let o = as_process_1(&dir, &[]);
    let out = said(&o);
    let want = "pid 1\nproc ok\nflags true\ntmpfs ok\nreadonly ok\nwrite read-only\nup ok\naddress ok\nagain ok\nv6 ok\nroute ok\nsame route ok\ndefault routes 1\nlistens true\ncode 42\nleft 0\noff\n";
    assert_eq!(out, want, "{:?}", o.status);
    // reboot(2) in a pid namespace ends its process 1 with a signal, which
    // `unshare --fork` hands on as its own.
    assert!(!o.status.success(), "power_off returned: {:?}", o.status);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The unprivileged side of the same: process 1's ends are its children's, so
/// an orphan a `start_workload` program inherits (`PR_SET_CHILD_SUBREAPER`) is
/// waited for by a process that is not process 1.
#[test]
fn a_process_that_is_not_the_first_gets_its_workloads_orphans() {
    let dir = build("reaper", r##"import fs
import linux
import process

effect fn main() -> Unit = {
  let _ = linux.start_workload("/bin/sh", ["-c", "(sleep 0.3 & echo $! >&1); sleep 0.1; exit 3"])!
  println("code ${match linux.wait_workload(0)! { some(c) => c, none => -1 }}")
  // The orphan is this process's child now, not process 1's.
  let mine = int.to_string(process.pid())
  let kids = string.trim(fs.read_text("/proc/${mine}/task/${mine}/children")!)
  println("orphans ${list.len(string.split(kids, " ") |> list.filter((k) => k != ""))}")
}
"##);
    let o = Command::new(dir.join("app")).output().expect("run");
    let out = said(&o);
    let lines: Vec<&str> = out.lines().skip(1).collect();
    assert_eq!(lines, ["code 3", "orphans 1"], "{out}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The signals are this process's own again once the workload has ended or could
/// not start, and one it ignored from the beginning (`nohup`) was never taken:
/// its workload ignores it too.
#[test]
fn the_signals_are_put_back_and_an_ignored_one_stays_ignored() {
    use std::os::unix::process::ExitStatusExt;
    let dir = build("signals", r##"import env
import linux
import process

effect fn main() -> Unit = {
  match list.get(env.args(), 0) {
    some("ignored") => {
      let _ = linux.start_workload("/bin/sh", ["-c", "kill -HUP $$; kill -HUP $PPID; exit 5"])!
      println("code ${linux.wait_workload(0)! ?? -1}")
    },
    some("failed") => println("refused ${linux.start_workload("/nonexistent/x", [])? == none}"),
    _ => {
      let _ = linux.start_workload("/bin/true", [])!
      println("code ${linux.wait_workload(0)! ?? -1}")
    },
  }
  process.kill(process.pid(), 15)!
  println("SIGTERM did not end it")
}
"##);
    for (how, want) in [("ignored", "code 5\n"), ("failed", "refused true\n"), ("ended", "code 0\n")] {
        let o = Command::new("/bin/sh").args(["-c", "trap '' HUP; exec \"$0\" \"$1\""]).arg(dir.join("app")).arg(how).output().expect("run");
        assert_eq!(said(&o), want, "{how}");
        assert_eq!(o.status.signal(), Some(15), "{how}: SIGTERM has its own action again");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// `System` is a capability of its own: a manifest that grants every other leaf
/// does not grant it, and starting the workload needs `Proc` beside it.
#[test]
fn changing_the_system_is_granted_by_system_alone() {
    let check = |allow: &str, body: &str| {
        let dir = std::env::temp_dir().join(format!("almide-linux-grant-{}-{}", std::process::id(), allow.len()));
        std::fs::create_dir_all(dir.join("src")).unwrap();
        let places = if allow.contains("Proc") { "proc = [\"*\"]\n" } else { "" };
        std::fs::write(dir.join("almide.toml"), format!("[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = [{allow}]\n{places}")).unwrap();
        std::fs::write(dir.join("src/main.almd"), format!("import linux\n\neffect fn main() -> Unit = {{\n  {body}\n}}\n")).unwrap();
        let o = Command::new(almide()).current_dir(&dir).args(["check", "src/main.almd"]).output().expect("almide check");
        let _ = std::fs::remove_dir_all(&dir);
        (o.status.success(), said(&o))
    };
    let mount = "linux.mount(linux.Mount { source: \"proc\", target: \"/proc\", fstype: \"proc\" })!";
    let (ok, out) = check("\"System\"", mount);
    assert!(ok, "{out}");
    let (ok, out) = check("\"IO.stdout\"", mount);
    assert!(!ok && out.contains("System"), "{out}");
    let start = "let _ = linux.start_workload(\"/bin/true\", [])!";
    let (ok, out) = check("\"System\"", start);
    assert!(!ok && out.contains("Proc"), "{out}");
    let (ok, out) = check("\"System\", \"Proc\"", start);
    assert!(ok, "{out}");
}
