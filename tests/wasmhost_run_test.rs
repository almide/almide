//! `wasmhost.run` (ADR-0043, #5135): an Almide program runs a WebAssembly
//! guest on native. The module is native-only, so these build and run real
//! programs instead of going through a cross-target runner:
//!
//! - spec/native_only/wasmhost_run.almd: hand-written WASI 0.1 guests, for
//!   the ways a run ends (exit, deadline, fuel, trap), captured and inherited
//!   output, stdin, and bytes that are not a guest;
//! - guests this compiler builds from Almide: a core module, a WASI 0.2
//!   component and a WASI 0.3 component, given arguments, an environment and
//!   a directory, read-write and read-only;
//! - the `Wasm` capability: a manifest that does not grant it refuses the
//!   program.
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

#[test]
fn a_guest_ends_by_exit_deadline_fuel_or_trap_and_its_output_is_kept_or_passed_on() {
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/spec/native_only/wasmhost_run.almd");
    let out = Command::new(almide()).arg("run").arg(file).output().expect("run almide");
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
         hello from guest\n\
         inherited: exited 3; out []; err []\n",
        "stderr:\n{stderr}"
    );
    assert!(out.status.success(), "stderr:\n{stderr}");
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
  let dir = wasmhost.GuestDir { host: "data", guest: "/data", readonly: readonly }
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
    let out = Command::new(almide()).current_dir(root).arg("run").arg("host.almd").env("WASMHOST_PROBE", "from the host").output().expect("run the host");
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
        "stderr:\n{stderr}"
    );
    assert_eq!(std::fs::read_to_string(root.join("data/in.txt")).unwrap(), "tide\n");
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
