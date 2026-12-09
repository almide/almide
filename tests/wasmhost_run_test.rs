//! `wasmhost.run` (ADR-0043, #5135): an Almide program runs a WebAssembly
//! guest, natively and compiled to wasm on the embedded host, which runs the
//! guest on the engine native runs. Each program below runs on both legs and
//! must print the same text:
//!
//! - spec/embedded_cross/wasmhost_run.almd: hand-written WASI 0.1 guests, for
//!   the ways a run ends (exit, deadline, fuel, trap), a memory ceiling, a
//!   directory that cannot be opened, captured and inherited output, stdin,
//!   and bytes that are not a guest;
//! - guests this compiler builds from Almide: a core module, a WASI 0.2
//!   component and a WASI 0.3 component, given arguments, an environment and
//!   a directory, read-write and read-only;
//! - the `Wasm` capability: a manifest that does not grant it refuses the
//!   program;
//! - the stock build: the artifact carries the private `almide:wasmhost/run`
//!   import, and the build says a stock runtime refuses it at load.
#![cfg(unix)]
use std::path::Path;
use std::process::Command;

/// `ALMIDE_BIN` runs it against another build (A/B); the default is this
/// workspace's binary.
fn almide() -> String {
    std::env::var("ALMIDE_BIN").unwrap_or_else(|_| env!("CARGO_BIN_EXE_almide").to_string())
}

fn text(out: &std::process::Output) -> (String, String) {
    (String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned())
}

/// The legs a program runs on: native, and the embedded wasm host.
const LEGS: &[&[&str]] = &[&[], &["--target", "wasm"]];

#[test]
fn a_guest_ends_by_exit_deadline_fuel_or_trap_and_its_output_is_kept_or_passed_on() {
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/spec/embedded_cross/wasmhost_run.almd");
    for leg in LEGS {
        let out = Command::new(almide()).arg("run").arg(file).args(*leg).output().expect("run almide");
        let (stdout, stderr) = text(&out);
        assert_eq!(
            stdout,
            "captured: exited 3; out [hello from guest]; err []\n\
             again, compiled once: exited 3; out [hello from guest]; err []\n\
             cut at the capture limit: exited 3; out [hello]; err []\n\
             stdin given: exited 0; out [ping]; err [ping]\n\
             stdin closed: exited 0; out []; err []\n\
             deadline: past its deadline; out []; err []\n\
             fuel: out of fuel; out []; err []\n\
             trap: trapped at unreachable; out []; err []\n\
             not a guest: not started: wasmhost.run: not a runnable module: failed to parse WebAssembly module\n\
             memory ceiling: not started: wasmhost.run: cannot instantiate: memory minimum size of 1 pages exceeds memory limits\n\
             missing directory: not opened: fs.list_dir(\"no-such-directory-for-wasmhost\"): No such file or directory (os error 2)\n\
             a directory: exited 3; out [hello from guest]; err []\n\
             hello from guest\n\
             inherited: exited 3; out []; err []\n",
            "{leg:?} stderr:\n{stderr}"
        );
        assert!(out.status.success(), "{leg:?} stderr:\n{stderr}");
    }
}

/// The guest: lists its arguments and environment, then copies the first
/// argument's file to the second, upper-cased.
const GUEST: &str = r#"import env
import fs

effect fn main() -> Unit = {
  let args = env.args()
  println("args ${list.join(args, " ")}")
  println("A=${env.get("A") ?? "unset"} PROBE=${env.get("WASMHOST_PROBE") ?? "unset"}")
  let text = fs.read_text(list.get(args, 0) ?? "")!
  fs.write_text(list.get(args, 1) ?? "", string.to_upper(text))!
  println("copied")
}
"#;

const HOST: &str = r#"import fs
import wasmhost

local effect fn show(label: String, path: String, readonly: Bool) -> Unit = {
  let wasm = fs.read_bytes(path)!
  let dir = if readonly then fs.preopen_read("data", "/data")! else fs.preopen_write("data", "/data")!
  let c = wasmhost.GuestCommand { args: ["guest", "/data/in.txt", "/data/out.txt"], env: [("A", "1")], dirs: [dir], capture: 4096 }
  let run = wasmhost.run(wasm, c)!
  let ended = match run.ended {
    Exited(code) => "exited ${code}",
    PastDeadline => "past its deadline",
    OutOfFuel => "out of fuel",
    Trapped(why) => "trapped: ${why}",
  }
  let wrote = string.replace(string.trim(bytes.to_string_lossy(run.stdout)), "\n", " / ")
  let refused = string.contains(bytes.to_string_lossy(run.stderr), "/data/out.txt")
  println("${label}: ${ended}: ${wrote}${if refused then " (write refused)" else ""}")
}

effect fn main() -> Unit = {
  show("core module", "guest.wasm", false)!
  show("WASI 0.2 component", "guest.p2.wasm", false)!
  show("WASI 0.3 component", "guest.p3.wasm", false)!
  fs.remove("data/out.txt")!
  show("read-only", "guest.wasm", true)!
  println("out.txt there: ${fs.exists("data/out.txt")!}")
}
"#;

fn build_guest(dir: &Path, args: &[&str], p3: bool) {
    let mut command = Command::new(almide());
    command.current_dir(dir).arg("build").arg("guest.almd").arg("--target").arg("wasm").args(args);
    if p3 {
        command.env("ALMIDE_COMPONENT_P3", "1").arg("--allow-switch").arg("ALMIDE_COMPONENT_P3");
    }
    let out = command.output().expect("build the guest");
    let (stdout, stderr) = text(&out);
    assert!(out.status.success(), "building the guest {args:?}:\n{stdout}{stderr}");
}

#[test]
fn a_guest_sees_its_arguments_environment_and_directories_as_a_module_and_as_components() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join("guest.almd"), GUEST).unwrap();
    std::fs::write(root.join("host.almd"), HOST).unwrap();
    std::fs::create_dir_all(root.join("data")).unwrap();
    std::fs::write(root.join("data/in.txt"), "tide\n").unwrap();
    build_guest(root, &["-o", "guest.wasm"], false);
    build_guest(root, &["--component", "-o", "guest.p2.wasm"], false);
    build_guest(root, &["--component", "-o", "guest.p3.wasm"], true);
    for leg in LEGS {
        let out = Command::new(almide()).current_dir(root).arg("run").arg("host.almd").args(*leg).env("WASMHOST_PROBE", "from the host").output().expect("run the host");
        let (stdout, stderr) = text(&out);
        let all = "args /data/in.txt /data/out.txt / A=1 PROBE=unset / copied";
        assert_eq!(
            stdout,
            format!(
                "core module: exited 0: {all}\n\
                 WASI 0.2 component: exited 0: {all}\n\
                 WASI 0.3 component: exited 0: {all}\n\
                 read-only: exited 1: args /data/in.txt /data/out.txt / A=1 PROBE=unset (write refused)\n\
                 out.txt there: false\n"
            ),
            "{leg:?} stderr:\n{stderr}"
        );
        assert_eq!(std::fs::read_to_string(root.join("data/in.txt")).unwrap(), "tide\n");
    }
}

fn check_with(allow: &[&str]) -> (bool, String) {
    let dir = tempfile::tempdir().unwrap();
    let allow: Vec<String> = allow.iter().map(|grant| format!("\"{grant}\"")).collect();
    let toml = format!("[package]\nname = \"host\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = [{}]\n", allow.join(", "));
    std::fs::write(dir.path().join("almide.toml"), toml).unwrap();
    std::fs::create_dir_all(dir.path().join("src")).unwrap();
    std::fs::write(
        dir.path().join("src/main.almd"),
        "import wasmhost\n\neffect fn main() -> Unit = {\n  let run = wasmhost.run(bytes.new(), wasmhost.GuestCommand {})!\n  println(\"${bytes.len(run.stdout)}\")\n}\n",
    )
    .unwrap();
    let out = Command::new(almide()).current_dir(dir.path()).arg("check").arg("src/main.almd").output().expect("run almide");
    let (stdout, stderr) = text(&out);
    (out.status.success(), format!("{stdout}{stderr}"))
}

#[test]
fn running_a_guest_is_the_wasm_capability_and_no_other_grant_implies_it() {
    let (ok, said) = check_with(&["IO", "FS", "Net", "Env", "Proc"]);
    assert!(!ok && said.contains("Wasm is not in [permissions].allow"), "{said}");
    let (ok, said) = check_with(&["IO.stdout", "Wasm"]);
    assert!(ok, "{said}");
}

#[test]
fn a_stock_build_carries_the_private_import_and_says_a_stock_runtime_refuses_it() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("host.almd"),
        "import wasmhost\n\neffect fn main() -> Unit = {\n  let run = wasmhost.run(bytes.new(), wasmhost.GuestCommand {})!\n  println(\"${bytes.len(run.stdout)}\")\n}\n",
    )
    .unwrap();
    let out = Command::new(almide()).current_dir(dir.path()).args(["build", "host.almd", "--target", "wasm", "-o", "host.wasm"]).output().expect("build");
    let (stdout, stderr) = text(&out);
    assert!(out.status.success(), "{stdout}{stderr}");
    assert!(stderr.contains("imports almide:wasmhost/run (wasmhost.*, ADR-0043): a stock WASI runtime refuses it at load"), "{stderr}");
    let artifact = std::fs::read(dir.path().join("host.wasm")).unwrap();
    assert!(artifact.windows(b"almide:wasmhost/run".len()).any(|w| w == b"almide:wasmhost/run"), "the artifact names its import");
    let out = Command::new(almide()).current_dir(dir.path()).args(["build", "host.almd", "--target", "wasm", "--component", "-o", "host.c.wasm"]).output().expect("build");
    let (stdout, stderr) = text(&out);
    assert!(!out.status.success() && stderr.contains("error[E081]: wasmhost.* (host op 158) needs the private almide:wasmhost/run capability"), "{stdout}{stderr}");
}

/// `[permissions] fs` holds a guest's directories on both legs alike: a
/// read-only one needs the read scope, a read-write one the write scope too,
/// and a refused one ends the run before the guest is compiled (these bytes
/// are no guest, so an admitted directory reaches the compile and fails
/// there). The program touches no file of its own: making the preopens is
/// what reaches FS.read and FS.write.
#[test]
fn a_preopen_is_judged_by_the_programs_fs_scope_when_it_is_made_on_both_legs() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(
        root.join("almide.toml"),
        "[package]\nname = \"host\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = [\"IO.stdout\", \"Wasm\", \"FS.read\", \"FS.write\"]\nfs = { read = [\"./data\", \"./both\"], write = [\"./out\", \"./both\"] }\n",
    )
    .unwrap();
    for d in ["src", "data", "out", "both", "elsewhere"] {
        std::fs::create_dir_all(root.join(d)).unwrap();
    }
    std::fs::write(
        root.join("src/main.almd"),
        r#"import fs
import wasmhost

local effect fn show(label: String, host: String, readonly: Bool) -> Unit = {
  let made = if readonly then fs.preopen_read(host, "/d") else fs.preopen_write(host, "/d")
  match made {
    ok(d) => match wasmhost.run(bytes.from_list([0, 1, 2, 3]), wasmhost.GuestCommand { dirs: [d] }) {
      ok(_) => println("${label}: ran"),
      err(why) => println("${label}: made; the run: ${why}"),
    },
    err(why) => println("${label}: ${why}"),
  }
}

effect fn main() -> Unit = {
  show("read-only inside the read scope", "data", true)!
  show("read-write inside the read scope only", "data", false)!
  show("read-write inside the write scope only", "out", false)!
  show("read-write inside both scopes", "both", false)!
  show("read-only outside every scope", "elsewhere", true)!
}
"#,
    )
    .unwrap();
    let want = concat!(
        "read-only inside the read scope: made; the run: wasmhost.run: not a runnable module: failed to parse WebAssembly module\n\
         read-write inside the read scope only: fs: \"data\" is outside [permissions] fs.write\n\
         read-write inside the write scope only: fs: \"out\" is outside [permissions] fs.read\n\
         read-write inside both scopes: made; the run: wasmhost.run: not a runnable module: failed to parse WebAssembly module\n\
         read-only outside every scope: fs: \"elsewhere\" is outside [permissions] fs\n"
    );
    for leg in LEGS {
        let out = Command::new(almide()).current_dir(root).arg("run").arg("src/main.almd").args(*leg).output().expect("run the host");
        let (stdout, stderr) = text(&out);
        assert_eq!(stdout, want, "{leg:?} stderr:\n{stderr}");
    }
}

/// A program that hands a guest no directory needs only `Wasm`; one that
/// makes a preopen reaches FS.read, and FS.write too for a read-write one,
/// granted like any fs call.
#[test]
fn a_preopen_charges_the_fs_capability_it_stands_for() {
    let check = |body: &str, allow: &[&str]| {
        let dir = tempfile::tempdir().unwrap();
        let places = if allow.contains(&"FS.write") {
            "fs = [\"*\"]\n"
        } else if allow.contains(&"FS.read") {
            "fs = { read = [\"*\"] }\n"
        } else {
            ""
        };
        let allow: Vec<String> = allow.iter().map(|grant| format!("\"{grant}\"")).collect();
        std::fs::write(dir.path().join("almide.toml"), format!("[package]\nname = \"host\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = [{}]\n{places}", allow.join(", "))).unwrap();
        std::fs::create_dir_all(dir.path().join("src")).unwrap();
        std::fs::write(dir.path().join("src/main.almd"), format!("import fs\nimport wasmhost\n\neffect fn main() -> Unit = {{\n  let d = {body}\n  let run = wasmhost.run(bytes.new(), wasmhost.GuestCommand {{ dirs: [d] }})!\n  println(\"${{bytes.len(run.stdout)}}\")\n}}\n")).unwrap();
        let out = Command::new(almide()).current_dir(dir.path()).arg("check").arg("src/main.almd").output().expect("run almide");
        let (stdout, stderr) = text(&out);
        (out.status.success(), format!("{stdout}{stderr}"))
    };
    let (ok, said) = check("fs.preopen_read(\"data\", \"/d\")!", &["IO.stdout", "Wasm"]);
    assert!(!ok && said.contains("FS.read is not in [permissions].allow"), "{said}");
    let (ok, said) = check("fs.preopen_read(\"data\", \"/d\")!", &["IO.stdout", "Wasm", "FS.read"]);
    assert!(ok, "{said}");
    let (ok, said) = check("fs.preopen_write(\"data\", \"/d\")!", &["IO.stdout", "Wasm", "FS.read"]);
    assert!(!ok && said.contains("FS.write is not in [permissions].allow"), "{said}");
    let (ok, said) = check("fs.preopen_write(\"data\", \"/d\")!", &["IO.stdout", "Wasm", "FS.read", "FS.write"]);
    assert!(ok, "{said}");
}
