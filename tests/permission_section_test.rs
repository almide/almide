//! ADR-0042: a wasm artifact states the `[permissions]` its build checked, in
//! one custom section, `almide.permissions`. These build real programs, read
//! the section back, and hold it to the manifest; a program the check refuses
//! yields no artifact, and a program with no manifest carries no section.
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::{Value, json};

const SECTION: &str = "almide.permissions";

fn almide() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_almide"))
}

fn out(o: &Output) -> String {
    format!("exit={:?}\nstdout:\n{}\nstderr:\n{}", o.status.code(), String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
}

fn build(dir: &Path, args: &[&str]) -> Output {
    Command::new(almide()).arg("build").args(args).current_dir(dir).output().expect("spawn almide build")
}

/// The payloads of every top-level section named [`SECTION`].
fn sections(bytes: &[u8]) -> Vec<Vec<u8>> {
    let mut found = Vec::new();
    let mut depth = 0usize;
    for payload in wasmparser::Parser::new(0).parse_all(bytes) {
        match payload.expect("a wasm binary") {
            wasmparser::Payload::ModuleSection { .. } | wasmparser::Payload::ComponentSection { .. } => depth += 1,
            wasmparser::Payload::End(_) => depth = depth.saturating_sub(1),
            wasmparser::Payload::CustomSection(r) if depth == 0 && r.name() == SECTION => found.push(r.data().to_vec()),
            _ => {}
        }
    }
    found
}

fn declaration(wasm: &Path) -> Value {
    let bytes = std::fs::read(wasm).expect("read the artifact");
    wasmparser::validate(&bytes).expect("the artifact validates with the section");
    let found = sections(&bytes);
    assert_eq!(found.len(), 1, "one {SECTION} section");
    serde_json::from_slice(&found[0]).expect("the payload is JSON")
}

fn sha256(path: &Path) -> String {
    use sha2::Digest;
    let digest = sha2::Sha256::digest(std::fs::read(path).expect("read manifest"));
    format!("sha256:{}", digest.iter().map(|b| format!("{b:02x}")).collect::<String>())
}

const MANIFEST: &str = r#"[package]
name = "p"
version = "0.1.0"

[permissions]
allow = ["IO.stdout", "FS.read", "Env.read"]
fs = { read = ["./data"] }
env = ["GREETING"]
"#;

const PROGRAM: &str = r#"import env
import fs
effect fn main() -> Unit = {
  let g = env.get("GREETING") ?? "hello"
  let t = fs.read_text("data/in.txt")!
  println("${g} ${t}")
}
"#;

fn project(dir: &Path, manifest: &str, program: &str) {
    std::fs::create_dir_all(dir.join("data")).expect("mkdir data");
    std::fs::write(dir.join("almide.toml"), manifest).expect("write manifest");
    std::fs::write(dir.join("p.almd"), program).expect("write program");
}

fn table(allow: &[&str], read: &[&str], env: &[&str]) -> Value {
    json!({
        "allow": allow, "fs": { "read": read, "write": [] }, "net": [], "env": env,
        "proc": [], "kv": [], "native": []
    })
}

#[test]
fn a_core_module_states_the_tables_its_check_passed() {
    let td = tempfile::tempdir().expect("tempdir");
    project(td.path(), MANIFEST, PROGRAM);
    let b = build(td.path(), &["p.almd", "--target", "wasm", "-o", "p.wasm"]);
    assert!(b.status.success(), "{}", out(&b));
    let d = declaration(&td.path().join("p.wasm"));
    assert_eq!(d["format"], json!(1));
    assert_eq!(d["almide"], json!(env!("CARGO_PKG_VERSION")));
    assert_eq!(d["manifest"], json!(sha256(&td.path().join("almide.toml"))));
    assert_eq!(d["program"], table(&["Env.read", "FS.read", "IO.stdout"], &["./data"], &["GREETING"]));
    assert_eq!(d["packages"], json!([]));
    assert_eq!(d["except"], json!({ "fs": [], "net": [], "env": [] }));
}

#[test]
fn a_component_states_them_at_its_top_level() {
    let td = tempfile::tempdir().expect("tempdir");
    let manifest = "[package]\nname = \"p\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = [\"IO.stdout\"]\n";
    project(td.path(), manifest, "fn main() -> Unit = println(\"hi\")\n");
    let b = build(td.path(), &["p.almd", "--target", "wasm", "--component", "-o", "p.wasm"]);
    assert!(b.status.success(), "{}", out(&b));
    let bytes = std::fs::read(td.path().join("p.wasm")).expect("read");
    assert_eq!(&bytes[4..8], &[0x0d, 0x00, 0x01, 0x00], "a component");
    assert_eq!(declaration(&td.path().join("p.wasm"))["program"], table(&["IO.stdout"], &[], &[]));
}

#[test]
fn a_network_place_is_stated_as_a_host_reads_it() {
    let td = tempfile::tempdir().expect("tempdir");
    let manifest = "[package]\nname = \"p\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = [\"IO.stdout\", \"Net.fetch\"]\nnet = [\"https://API.Example.com\", \"db.example:5432\"]\n";
    let program = "import http\neffect fn main() -> Unit = {\n  let r = http.get(\"https://api.example.com/x\")!\n  println(r)\n}\n";
    project(td.path(), manifest, program);
    let b = build(td.path(), &["p.almd", "--target", "wasm", "-o", "p.wasm"]);
    assert!(b.status.success(), "{}", out(&b));
    assert_eq!(declaration(&td.path().join("p.wasm"))["program"]["net"], json!(["api.example.com:443", "db.example:5432"]));
}

#[test]
fn a_program_the_check_refuses_yields_no_artifact() {
    let td = tempfile::tempdir().expect("tempdir");
    // The program reads a file and an environment variable; the table grants
    // only printing.
    let manifest = "[package]\nname = \"p\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = [\"IO.stdout\"]\n";
    project(td.path(), manifest, PROGRAM);
    let b = build(td.path(), &["p.almd", "--target", "wasm", "-o", "p.wasm"]);
    assert!(!b.status.success(), "a program reaching past its table was built:\n{}", out(&b));
    assert!(String::from_utf8_lossy(&b.stderr).contains("capability violation"), "{}", out(&b));
    assert!(!td.path().join("p.wasm").exists(), "a refused program left an artifact");
}

#[test]
fn a_program_with_no_manifest_carries_no_section() {
    let td = tempfile::tempdir().expect("tempdir");
    std::fs::write(td.path().join("p.almd"), "fn main() -> Unit = println(\"hi\")\n").expect("write");
    let b = build(td.path(), &["p.almd", "--target", "wasm", "-o", "p.wasm"]);
    assert!(b.status.success(), "{}", out(&b));
    assert!(sections(&std::fs::read(td.path().join("p.wasm")).expect("read")).is_empty(), "an unchecked program stated permissions");
}

#[test]
fn verify_pins_the_artifact_with_its_section() {
    let td = tempfile::tempdir().expect("tempdir");
    // A program with no place list: with one, `almide verify` makes a module
    // other than the build's whether or not the section is there.
    let manifest = "[package]\nname = \"p\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = [\"IO.stdout\"]\n";
    project(td.path(), manifest, "fn main() -> Unit = println(\"hi\")\n");
    let b = build(td.path(), &["p.almd", "--target", "wasm"]);
    assert!(b.status.success(), "{}", out(&b));
    let v = Command::new(almide())
        .args(["verify", "p.almd", "--emit", "p.bundle"])
        .current_dir(td.path())
        .output()
        .expect("spawn almide verify");
    // The bundle names the artifact by its hash only when the file on disk is
    // byte for byte the module the build makes now, section included.
    let bundle = std::fs::read_to_string(td.path().join("p.bundle")).unwrap_or_default();
    assert!(!String::from_utf8_lossy(&v.stderr).contains("is not the module"), "{}", out(&v));
    assert!(bundle.lines().any(|l| l.starts_with("artifact sha256 ")), "the bundle does not pin the artifact:\n{bundle}\n{}", out(&v));
    assert!(sections(&std::fs::read(td.path().join("p.wasm")).expect("read")).len() == 1, "the pinned artifact has no section");
}
