//! An absolute path no preopen claims fails on the stock-p1 artifact, as it
//! does under wasi-libc: it is never put inside the first preopen (#5115).
//! Before, `$resolve` stripped the leading '/' of an unclaimed path and
//! handed it to fd 3, so `fs.write_text("/x.txt", ..)` with one directory
//! mounted at `/m` wrote `x.txt` into that directory. A path that is a
//! preopen's own name (`/m`) resolves to that preopen.
//!
//! The guest runs under every stock WASI host the machine has: node's
//! `node:wasi` (preopens `{ "/m": dir }`), and `wasmtime run --dir dir::/m`.
use std::path::Path;
use std::process::Command;

const PROBE: &str = r#"import fs

fn show(r: Result[Unit, String]) -> String = match r {
  ok(_) => "ok",
  err(_) => "err",
}

effect fn main() -> Unit = {
  println("write /x.txt: ${show(fs.write_text("/x.txt", "hi"))}")
  println("write /m/y.txt: ${show(fs.write_text("/m/y.txt", "yo"))}")
  println("exists /y.txt: ${fs.exists("/y.txt")}")
  println("read /y.txt: ${match fs.read_text("/y.txt") { ok(_) => "ok", err(_) => "err" }}")
  println("mkdir /z: ${show(fs.mkdir_p("/z"))}")
  println("is_dir /m: ${fs.is_dir("/m")}")
  println("list /m: ${match fs.list_dir("/m") { ok(xs) => "${xs}", err(_) => "err" }}")
}
"#;

const EXPECTED: &str = "write /x.txt: err\nwrite /m/y.txt: ok\nexists /y.txt: false\nread /y.txt: err\nmkdir /z: err\nis_dir /m: true\nlist /m: [\"y.txt\"]\n";

const NODE_RUNNER: &str = r#"import { readFileSync } from "node:fs";
import { WASI } from "node:wasi";
const [wasm, dir] = process.argv.slice(2);
const wasi = new WASI({ version: "preview1", args: ["probe"], env: {}, preopens: { "/m": dir }, returnOnExit: true });
const inst = await WebAssembly.instantiate(await WebAssembly.compile(readFileSync(wasm)), wasi.getImportObject());
process.exitCode = wasi.start(inst);
"#;

fn build(dir: &Path) -> std::path::PathBuf {
    std::fs::write(dir.join("probe.almd"), PROBE).unwrap();
    let wasm = dir.join("probe.wasm");
    let o = Command::new(env!("CARGO_BIN_EXE_almide"))
        .args(["build", "probe.almd", "--target", "wasm", "-o"])
        .arg(&wasm)
        .current_dir(dir)
        .output()
        .expect("spawn");
    assert!(o.status.success(), "build: {}", String::from_utf8_lossy(&o.stderr));
    wasm
}

/// The mounted directory holds exactly what the guest wrote under `/m`.
fn check(host: &str, out: &std::process::Output, mounted: &Path) {
    assert!(out.status.success(), "{host}: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout), EXPECTED, "{host}");
    let mut names: Vec<String> =
        std::fs::read_dir(mounted).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    assert_eq!(names, ["y.txt"], "{host}: only /m/y.txt may land in the mounted directory");
}

#[test]
fn an_unclaimed_absolute_path_fails_instead_of_landing_in_the_first_preopen() {
    let work = tempfile::tempdir().unwrap();
    let wasm = build(work.path());
    let mut ran = 0;

    let mounted = tempfile::tempdir().unwrap();
    let runner = work.path().join("run.mjs");
    std::fs::write(&runner, NODE_RUNNER).unwrap();
    if let Ok(out) = Command::new("node").arg("--no-warnings").arg(&runner).arg(&wasm).arg(mounted.path()).output() {
        check("node:wasi", &out, mounted.path());
        ran += 1;
    }

    let mounted = tempfile::tempdir().unwrap();
    if let Ok(out) =
        Command::new("wasmtime").arg("run").arg(format!("--dir={}::/m", mounted.path().display())).arg(&wasm).output()
    {
        check("wasmtime", &out, mounted.path());
        ran += 1;
    }

    if ran == 0 {
        assert!(std::env::var("CI").is_err(), "in CI a missing host is a failure: neither node nor wasmtime ran");
        eprintln!("skipped: neither node nor wasmtime is on PATH");
    }
}
