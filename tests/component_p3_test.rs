use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn almide_bin() -> String {
    if let Ok(bin) = std::env::var("ALMIDE_BIN") {
        return bin;
    }
    let cargo_bin = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/release/almide");
    if cargo_bin.exists() {
        return cargo_bin.to_str().unwrap().to_string();
    }
    "almide".to_string()
}

fn wasmtime_available() -> bool {
    Command::new("wasmtime").arg("--version").output().is_ok_and(|o| o.status.success())
}

fn wasmtime_runs_p3() -> bool {
    let Ok(o) = Command::new("wasmtime").arg("--version").output() else {
        return false;
    };
    let v = String::from_utf8_lossy(&o.stdout).to_string();
    let major = v
        .split_whitespace()
        .nth(1)
        .and_then(|ver| ver.split('.').next())
        .and_then(|m| m.parse::<u32>().ok())
        .unwrap_or(0);
    if major < 46 {
        assert!(
            std::env::var_os("ALMIDE_EXPECT_TOOLS").is_none(),
            "ALMIDE_EXPECT_TOOLS: {} is below the p3 floor (46)",
            v.trim()
        );
        eprintln!("skipping p3 execution: {} is below the p3 floor (46)", v.trim());
        return false;
    }
    true
}

fn build_p3(src: &Path, out: &Path) -> String {
    let o = Command::new(almide_bin())
        .args([
            "build",
            src.to_str().unwrap(),
            "--target",
            "wasm",
            "--component",
            "-o",
            out.to_str().unwrap(),
        ])
        .env("ALMIDE_COMPONENT_P3", "1")
        .output()
        .expect("spawn almide");
    let stderr = String::from_utf8_lossy(&o.stderr).to_string();
    assert!(o.status.success(), "p3 build failed:\n{stderr}");
    stderr
}

fn build_core(src: &Path, out: &Path) {
    let o = Command::new(almide_bin())
        .args([
            "build",
            src.to_str().unwrap(),
            "--target",
            "wasm",
            "-o",
            out.to_str().unwrap(),
        ])
        .output()
        .expect("spawn almide");
    assert!(o.status.success(), "core build failed:\n{}", String::from_utf8_lossy(&o.stderr));
}

fn run_p3(module: &Path, stdin: &str) -> Option<(String, String, i32)> {
    if !wasmtime_runs_p3() {
        return None;
    }
    let mut child = Command::new("wasmtime")
        .args(["run", module.to_str().unwrap()])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn wasmtime");
    child
        .stdin
        .as_mut()
        .expect("stdin")
        .write_all(stdin.as_bytes())
        .expect("write stdin");
    let out = child.wait_with_output().expect("wait wasmtime");
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    Some((
        String::from_utf8_lossy(&out.stdout).to_string(),
        stderr,
        out.status.code().unwrap_or(-1),
    ))
}

fn run_core(module: &Path, stdin: &str) -> (String, String, i32) {
    let mut child = Command::new("wasmtime")
        .args(["run", module.to_str().unwrap()])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn wasmtime");
    child
        .stdin
        .as_mut()
        .expect("stdin")
        .write_all(stdin.as_bytes())
        .expect("write stdin");
    let out = child.wait_with_output().expect("wait wasmtime");
    (
        String::from_utf8_lossy(&out.stdout).to_string(),
        String::from_utf8_lossy(&out.stderr).to_string(),
        out.status.code().unwrap_or(-1),
    )
}

fn dir() -> PathBuf {
    let d = std::env::temp_dir().join("almide-component-p3");
    std::fs::create_dir_all(&d).expect("mkdir");
    d
}

const ECHO: &str = r#"import io

effect fn main() -> Unit = {
  let b = (bytes.get(io.read(io.stdin()!, 1)!, 0) ?? -1)
  let l = (io.read_line() ?? "")
  let rest = io.read_all()
  eprintln("err-side")
  println("b=${b} l=${l} rest=${rest}")
}
"#;

const ECHO_STDIN: &str = "Xline-one\nrest-of-it";

const ABORT: &str = r#"import datetime

effect fn main() -> Unit = {
  let t = datetime.now()
  if t > 0 then println("clock ok") else println("clock BAD")
  let xs: List[Int] = []
  println(int.to_string(list.get(xs, 5)!))
}
"#;

#[test]
fn p3_component_emits_and_matches_core() {
    if Command::new(almide_bin()).arg("--version").output().is_err() {
        return;
    }
    let d = dir();
    let src = d.join("echo.almd");
    std::fs::write(&src, ECHO).expect("write");
    let core = d.join("echo_core.wasm");
    let p3 = d.join("echo_p3.wasm");
    build_core(&src, &core);
    let line = build_p3(&src, &p3);
    assert!(
        line.contains("WASI 0.3 component (direct, async ABI)"),
        "the p3 build must name its leg:\n{line}"
    );
    let bytes = std::fs::read(&p3).expect("read");
    assert_eq!(&bytes[6..8], &[1, 0], "not a component-layer artifact");

    if !wasmtime_available() {
        return;
    }
    let (core_out, core_err, core_code) = run_core(&core, ECHO_STDIN);
    assert_eq!(core_out, "b=88 l=line-one rest=rest-of-it\n");
    assert_eq!(core_code, 0);
    let Some((p3_out, p3_err, p3_code)) = run_p3(&p3, ECHO_STDIN) else {
        return;
    };
    assert_eq!(p3_out, core_out, "p3 stdout diverged from the core module");
    assert_eq!(p3_err, core_err, "p3 stderr diverged from the core module");
    assert_eq!(p3_code, core_code, "p3 exit code diverged");
}

const FAN: &str = r#"effect fn dbl(x: Int) -> Result[Int, String] = ok(x * 2)

effect fn main() -> Unit = {
  let doubled = fan.map([1, 2, 3, 4], (x) => dbl(x))!
  println(doubled |> list.map((x) => int.to_string(x)) |> list.join(","))
  let first = list.find_map([9, 10], (x) => dbl(x)?) ?? -1
  println(int.to_string(first))
}
"#;

#[test]
fn p3_component_runs_fan_deterministically() {
    if Command::new(almide_bin()).arg("--version").output().is_err() {
        return;
    }
    let d = dir();
    let src = d.join("fan.almd");
    std::fs::write(&src, FAN).expect("write");
    let core = d.join("fan_core.wasm");
    let p3 = d.join("fan_p3.wasm");
    build_core(&src, &core);
    build_p3(&src, &p3);
    if !wasmtime_available() {
        return;
    }
    let (core_out, _, core_code) = run_core(&core, "");
    assert_eq!(core_out, "2,4,6,8\n18\n");
    assert_eq!(core_code, 0);
    let Some((p3_out, _, p3_code)) = run_p3(&p3, "") else {
        return;
    };
    assert_eq!(p3_out, core_out, "fan output diverged on the p3 leg");
    assert_eq!(p3_code, core_code);
}

const FS_READ: &str = r#"import fs

effect fn main() -> Unit = {
  println(if fs.exists("data.txt") then "exists" else "missing")
  println(if fs.is_file("data.txt") then "file" else "not-file")
  println(if fs.is_dir("sub") then "dir" else "not-dir")
  let t = fs.read_text("data.txt")!
  println("len=${string.len(t)}")
  println(string.trim_end(t))
  let opt = fs.read_text_if_exists("nope.txt")!
  println(opt ?? "(none)")
}
"#;

const FS_ERR: &str = r#"import fs

effect fn main() -> Unit = {
  let t = fs.read_text("missing.txt")!
  println(t)
}
"#;

const FS_ERRNO_TABLE: &str = r#"import fs

effect fn main() -> Unit = {
  println(match fs.read_text("f.txt/x") { ok(v) => "ok(${v})", err(m) => m })
  println(match fs.write_text("f.txt/y", "z") { ok(_) => "ok", err(m) => m })
  println(match fs.mkdir_p("f.txt") { ok(_) => "ok", err(m) => m })
  println(match fs.mkdir_p("f.txt") { ok(_) => "ok", err(m) => m })
  println(match fs.mkdir_p("adir") { ok(_) => "ok", err(m) => m })
  println(match fs.mkdir_p("f.txt/sub") { ok(_) => "ok", err(m) => m })
  println(match fs.read_text("nope.txt") { ok(v) => "ok(${v})", err(m) => m })
  println(match fs.write_text("adir", "z") { ok(_) => "ok", err(m) => m })
}
"#;

fn build_p3_structural(src: &Path, out: &Path) -> String {
    let o = Command::new(almide_bin())
        .args([
            "build",
            src.to_str().unwrap(),
            "--target",
            "wasm",
            "--component",
            "-o",
            out.to_str().unwrap(),
        ])
        .env("ALMIDE_COMPONENT_P3", "1")
        .env("ALMIDE_WASM_SKIP_STOCK_AUDIT", "1")
        .env("ALMIDE_DBG_FAN", "1")
        .output()
        .expect("spawn almide");
    let stderr = String::from_utf8_lossy(&o.stderr).to_string();
    assert!(o.status.success(), "p3 structural build failed:\n{stderr}");
    stderr
}

fn run_p3_dir(module: &Path, cwd: &Path) -> Option<(String, String, i32)> {
    if !wasmtime_runs_p3() {
        return None;
    }
    let out = Command::new("wasmtime")
        .args(["run", "--dir", ".", module.to_str().unwrap()])
        .current_dir(cwd)
        .stdin(Stdio::null())
        .output()
        .expect("spawn wasmtime");
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    Some((
        String::from_utf8_lossy(&out.stdout).to_string(),
        stderr,
        out.status.code().unwrap_or(-1),
    ))
}

#[test]
fn p3_component_reads_the_filesystem() {
    if Command::new(almide_bin()).arg("--version").output().is_err() {
        return;
    }
    let d = dir().join("fsread");
    std::fs::create_dir_all(d.join("sub")).expect("mkdir");
    std::fs::write(d.join("data.txt"), "hello from a file\nsecond line\n").expect("write");
    let src = d.join("rd.almd");
    std::fs::write(&src, FS_READ).expect("write");
    let p3 = d.join("rd_p3.wasm");
    let line = build_p3_structural(&src, &p3);
    assert!(
        line.contains("structural leg, WASI 0.3 component (direct, async ABI)"),
        "the forced-structural p3 build must stay on the direct leg:\n{line}"
    );
    if !wasmtime_available() {
        return;
    }
    let Some((out, err, code)) = run_p3_dir(&p3, &d) else {
        return;
    };
    assert_eq!(
        out,
        "exists\nfile\ndir\nlen=30\nhello from a file\nsecond line\n(none)\n",
        "fs read surface diverged (stderr: {err})"
    );
    assert_eq!(code, 0);

    let esrc = d.join("err.almd");
    std::fs::write(&esrc, FS_ERR).expect("write");
    let ep3 = d.join("err_p3.wasm");
    build_p3_structural(&esrc, &ep3);
    let Some((eout, eerr, ecode)) = run_p3_dir(&ep3, &d) else {
        return;
    };
    assert_eq!(eout, "");
    assert!(
        eerr.contains("No such file or directory (os error 2)"),
        "the not-found leg must carry the native error string:\n{eerr}"
    );
    assert_eq!(ecode, 1);
}

const FAN_PREFETCH: &str = r#"import fs

effect fn main() -> Unit = {
  let texts = fan.map(["f1.txt", "f2.txt", "f3.txt"], (p) => fs.read_text(p)!)!
  println(texts |> list.map((t) => string.trim_end(t)) |> list.join("|"))
}
"#;

const FAN_PREFETCH_ERR: &str = r#"import fs

effect fn main() -> Unit = {
  let texts = fan.map(["f1.txt", "gone.txt", "f3.txt"], (p) => fs.read_text(p)!)!
  println(texts |> list.join("|"))
}
"#;

#[test]
fn p3_component_fan_prefetch_reads_concurrently() {
    if Command::new(almide_bin()).arg("--version").output().is_err() {
        return;
    }
    let d = dir().join("fanpf");
    std::fs::create_dir_all(&d).expect("mkdir");
    for k in 1..=3 {
        std::fs::write(d.join(format!("f{k}.txt")), format!("file-{k} body\n")).expect("write");
    }
    let src = d.join("pf.almd");
    std::fs::write(&src, FAN_PREFETCH).expect("write");
    let p3 = d.join("pf_p3.wasm");
    let build_log = build_p3_structural(&src, &p3);
    assert!(
        build_log.contains("prefetch lowering engaged"),
        "fan.map over fs.read_text must lower through the prefetch route:
{build_log}"
    );
    let bytes = std::fs::read(&p3).expect("read");
    let hay = String::from_utf8_lossy(&bytes).into_owned();
    assert!(
        hay.contains("[async-lower][method]descriptor.open-at")
            && hay.contains("[waitable-set-wait]"),
        "the prefetch build must import the async open + waitable-set builtins"
    );
    if !wasmtime_available() {
        return;
    }
    let Some((out, err, code)) = run_p3_dir(&p3, &d) else {
        return;
    };
    assert_eq!(out, "file-1 body|file-2 body|file-3 body\n", "stderr: {err}");
    assert_eq!(code, 0);

    let esrc = d.join("pferr.almd");
    std::fs::write(&esrc, FAN_PREFETCH_ERR).expect("write");
    let ep3 = d.join("pferr_p3.wasm");
    build_p3_structural(&esrc, &ep3);
    let Some((eout, eerr, ecode)) = run_p3_dir(&ep3, &d) else {
        return;
    };
    assert_eq!(eout, "");
    assert!(
        eerr.contains("No such file or directory (os error 2)"),
        "the err leg must carry the native error string:\n{eerr}"
    );
    assert_eq!(ecode, 1);
}

const FAN_ANY: &str = r#"import fs

effect fn main() -> Unit = {
  let first = list.find_map(["gone-a.txt", "f2.txt", "f3.txt"], (p) => fs.read_text(p)?) ?? "(none)"
  println(string.trim_end(first))
  let nores = list.find_map(["gone-a.txt", "gone-b.txt"], (p) => fs.read_text(p)?) ?? "(none)"
  println("allfail=${nores}")
}
"#;

#[test]
fn p3_component_find_map_over_fs_stops_at_the_first_ok() {
    if Command::new(almide_bin()).arg("--version").output().is_err() {
        return;
    }
    let d = dir().join("fanany");
    std::fs::create_dir_all(&d).expect("mkdir");
    for k in 2..=3 {
        std::fs::write(d.join(format!("f{k}.txt")), format!("file-{k} body\n")).expect("write");
    }
    let src = d.join("anyp.almd");
    std::fs::write(&src, FAN_ANY).expect("write");
    let p3 = d.join("anyp_p3.wasm");
    let _build_log = build_p3_structural(&src, &p3);
    if !wasmtime_available() {
        return;
    }
    let Some((out, err, code)) = run_p3_dir(&p3, &d) else {
        return;
    };
    assert_eq!(
        out, "file-2 body\nallfail=(none)\n",
        "list.find_map over fs.read_text diverged (stderr: {err})"
    );
    assert_eq!(code, 0, "an outstanding subtask would trap at task exit");
}

const FS_WRITE: &str = r#"import fs

effect fn main() -> Unit = {
  let _ = fs.mkdir_p("wtmp/deep/nest")!
  let _ = fs.write_text("wtmp/deep/nest/x.txt", "written-body")!
  let _ = fs.append_text("wtmp/deep/nest/x.txt", "+tail")!
  println(fs.read_text("wtmp/deep/nest/x.txt")!)
  let _ = fs.write_bytes("wtmp/deep/nest/b.bin", bytes.from_list([72, 73, 10]))!
  println(fs.read_text("wtmp/deep/nest/b.bin")!)
  let _ = fs.remove("wtmp/deep/nest/x.txt")!
  let _ = fs.remove("wtmp/deep/nest/b.bin")!
  let _ = fs.remove("wtmp/deep/nest")!
  let _ = fs.remove_all("wtmp/deep")!
  println(if fs.exists("wtmp/deep") then "BAD-still-there" else "cleaned")
  match fs.write_text("wtmp/deep/nope.txt", "x") {
    ok(_)  => println("BAD-ghost-dir"),
    err(m) => println("werr=${m}"),
  }
  let _ = fs.remove("wtmp")!
}
"#;

#[test]
fn p3_component_writes_the_filesystem() {
    if Command::new(almide_bin()).arg("--version").output().is_err() {
        return;
    }
    let d = dir().join("fswrite");
    std::fs::create_dir_all(&d).expect("mkdir");
    let src = d.join("wr.almd");
    std::fs::write(&src, FS_WRITE).expect("write");
    let p3 = d.join("wr_p3.wasm");
    build_p3_structural(&src, &p3);
    if !wasmtime_available() {
        return;
    }
    let Some((out, err, code)) = run_p3_dir(&p3, &d) else {
        return;
    };
    assert_eq!(
        out,
        "written-body+tail
HI

cleaned
werr=fs.write_text(\"wtmp/deep/nope.txt\"): No such file or directory (os error 2)
",
        "fs write surface diverged (stderr: {err})"
    );
    assert_eq!(code, 0);
    assert!(!d.join("wtmp").exists(), "the fixture must clean up after itself");
}

#[test]
fn p3_requested_fs_builds_route_structurally_by_default() {
    if Command::new(almide_bin()).arg("--version").output().is_err() {
        return;
    }
    let d = dir().join("fsflip");
    std::fs::create_dir_all(&d).expect("mkdir");
    let src = d.join("flip.almd");
    std::fs::write(
        &src,
        "import fs

effect fn main() -> Unit = {
  println(if fs.exists(\"x\") then \"y\" else \"n\")
}
",
    )
    .expect("write");
    let o = Command::new(almide_bin())
        .args(["build", src.to_str().unwrap(), "--target", "wasm", "--component", "-o",
               d.join("flip_p3.wasm").to_str().unwrap()])
        .env("ALMIDE_COMPONENT_P3", "1")
        .output()
        .expect("spawn almide");
    let log = String::from_utf8_lossy(&o.stderr).to_string();
    assert!(o.status.success(), "build failed:\n{log}");
    assert!(
        log.contains("structural leg, WASI 0.3 component (direct, async ABI)"),
        "the p3-requested fs build must route structurally by default:\n{log}"
    );
    let o = Command::new(almide_bin())
        .args(["build", src.to_str().unwrap(), "--target", "wasm", "--component", "-o",
               d.join("flip_ad.wasm").to_str().unwrap()])
        .output()
        .expect("spawn almide");
    let log = String::from_utf8_lossy(&o.stderr).to_string();
    assert!(o.status.success(), "build failed:\n{log}");
    assert!(
        log.contains("structural leg, WASI 0.2 component (adapter)"),
        "the non-p3 fs build must take the structural leg's adapter route:\n{log}"
    );
}

#[test]
fn p3_component_abort_answers_exit_one() {
    if Command::new(almide_bin()).arg("--version").output().is_err() {
        return;
    }
    let d = dir();
    let src = d.join("abort.almd");
    std::fs::write(&src, ABORT).expect("write");
    let p3 = d.join("abort_p3.wasm");
    build_p3(&src, &p3);
    if !wasmtime_available() {
        return;
    }
    let Some((out, err, code)) = run_p3(&p3, "") else {
        return;
    };
    assert_eq!(out, "clock ok\n");
    assert!(err.contains("Error: none"), "abort message missing:\n{err}");
    assert_eq!(code, 1, "the abort must answer exit 1 on the p3 leg");
}

fn spawn_http_echo() -> std::net::SocketAddr {
    use std::io::{BufRead, BufReader, Read, Write};
    let l = std::net::TcpListener::bind("127.0.0.1:0").expect("bind echo server");
    let addr = l.local_addr().expect("local addr");
    std::thread::spawn(move || {
        for conn in l.incoming() {
            let Ok(c) = conn else { break };
            let mut r = BufReader::new(c);
            let mut line = String::new();
            if r.read_line(&mut line).is_err() || line.is_empty() {
                continue;
            }
            let method = line.split_whitespace().next().unwrap_or("").to_string();
            let mut clen = 0usize;
            let mut chunked = false;
            let mut probe = String::new();
            loop {
                let mut h = String::new();
                if r.read_line(&mut h).is_err() || h.trim().is_empty() {
                    break;
                }
                let hl = h.to_ascii_lowercase();
                if let Some(v) = hl.strip_prefix("content-length:") {
                    clen = v.trim().parse().unwrap_or(0);
                }
                if hl.starts_with("transfer-encoding:") && hl.contains("chunked") {
                    chunked = true;
                }
                if let Some(v) = hl.strip_prefix("x-probe:") {
                    probe = v.trim().to_string();
                }
            }
            let mut body = Vec::new();
            if chunked {
                loop {
                    let mut sz = String::new();
                    if r.read_line(&mut sz).is_err() {
                        break;
                    }
                    let n = usize::from_str_radix(
                        sz.trim().split(';').next().unwrap_or("0"),
                        16,
                    )
                    .unwrap_or(0);
                    if n == 0 {
                        let mut crlf = String::new();
                        let _ = r.read_line(&mut crlf);
                        break;
                    }
                    let mut chunk = vec![0u8; n + 2];
                    if r.read_exact(&mut chunk).is_err() {
                        break;
                    }
                    chunk.truncate(n);
                    body.extend_from_slice(&chunk);
                }
            } else if clen > 0 {
                body = vec![0u8; clen];
                let _ = r.read_exact(&mut body);
            }
            let resp = match method.as_str() {
                "GET" => "hello from p3".to_string(),
                "DELETE" => "gone".to_string(),
                _ if !probe.is_empty() => format!(
                    "len:{};probe:{probe};framing:{}",
                    body.len(),
                    if chunked { "chunked" } else { "cl" }
                ),
                _ => format!("len:{}", body.len()),
            };
            let mut c = r.into_inner();
            let _ = write!(
                c,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                resp.len(),
                resp
            );
        }
    });
    addr
}

fn run_p3_http(module: &Path) -> Option<(String, String, i32)> {
    if !wasmtime_runs_p3() {
        return None;
    }
    let mut child = Command::new("wasmtime")
        .args(["run", "-S", "http=y", module.to_str().unwrap()])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn wasmtime");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(120);
    loop {
        match child.try_wait().expect("try_wait") {
            Some(_) => break,
            None if std::time::Instant::now() > deadline => {
                let _ = child.kill();
                let _ = child.wait();
                panic!("p3 http component deadlocked (120s watchdog) — the async-lowered exchange regressed into a sync rendezvous");
            }
            None => std::thread::sleep(std::time::Duration::from_millis(50)),
        }
    }
    let out = child.wait_with_output().expect("wait wasmtime");
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    Some((
        String::from_utf8_lossy(&out.stdout).to_string(),
        stderr,
        out.status.code().unwrap_or(-1),
    ))
}

#[test]
fn p3_component_speaks_http() {
    let addr = spawn_http_echo();
    let probe = format!(
        r#"import http

effect fn main() -> Unit = {{
  match http.get("http://{addr}/hello") {{
    ok(b) => println("get:${{b}}"),
    err(e) => println("get-err:${{e}}"),
  }}
  match http.request("POST", "http://{addr}/echo", "tiny body", []) {{
    ok(b) => println("post:${{b}}"),
    err(e) => println("post-err:${{e}}"),
  }}
  let chunk = string.repeat("abcdefgh", 32768)
  let body = chunk + chunk + chunk + chunk + chunk + chunk + chunk + chunk
  match http.request("PUT", "http://{addr}/echo", body, []) {{
    ok(b) => println("put:${{b}}"),
    err(e) => println("put-err:${{e}}"),
  }}
  match http.request("PATCH", "http://{addr}/echo", "patch", []) {{
    ok(b) => println("patch:${{b}}"),
    err(e) => println("patch-err:${{e}}"),
  }}
  match http.request("DELETE", "http://{addr}/gone", "", []) {{
    ok(b) => println("del:${{b}}"),
    err(e) => println("del-err:${{e}}"),
  }}
}}
"#
    );
    let d = dir();
    let src = d.join("http_probe.almd");
    std::fs::write(&src, probe).expect("write probe");
    let out = d.join("http_probe.p3.wasm");
    build_p3(&src, &out);
    if !wasmtime_available() {
        eprintln!("skipping p3 http execution: wasmtime not installed");
        return;
    }
    let Some((stdout, stderr, code)) = run_p3_http(&out) else {
        return;
    };
    assert_eq!(code, 0, "p3 http probe exit code; stderr:\n{stderr}");
    assert_eq!(
        stdout,
        "get:hello from p3\npost:len:9\nput:len:2097152\npatch:len:5\ndel:gone\n",
        "p3 http probe stdout; stderr:\n{stderr}"
    );
}

#[test]
fn p3_component_reads_a_body_that_arrives_after_the_headers() {
    use std::io::{BufRead, BufReader};
    let l = std::net::TcpListener::bind("127.0.0.1:0").expect("bind late-body server");
    let addr = l.local_addr().expect("local addr");
    std::thread::spawn(move || {
        for conn in l.incoming() {
            let Ok(c) = conn else { break };
            let mut r = BufReader::new(c);
            let mut line = String::new();
            while r.read_line(&mut line).is_ok_and(|n| n > 2) {
                line.clear();
            }
            let mut c = r.into_inner();
            let body = "late body, three pieces";
            let _ = write!(c, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
            let _ = c.flush();
            for piece in [&body[..5], &body[5..11], &body[11..]] {
                std::thread::sleep(std::time::Duration::from_millis(150));
                let _ = c.write_all(piece.as_bytes());
                let _ = c.flush();
            }
        }
    });
    let program = format!(
        r#"import http

effect fn main() -> Unit = {{
  match http.get("http://{addr}/late") {{
    ok(b) => println("get:${{b}}"),
    err(e) => println("get-err:${{e}}"),
  }}
  match http.get_response("http://{addr}/late") {{
    ok(r) => println("gets:${{http.status(r)}}:" + http.body(r)),
    err(e) => println("gets err:" + e),
  }}
}}
"#
    );
    let dir = tempfile::tempdir().expect("tempdir");
    let src = dir.path().join("late_body.almd");
    std::fs::write(&src, program).expect("write probe");
    let out = dir.path().join("late_body.wasm");
    let stderr = build_p3(&src, &out);
    assert!(out.exists(), "p3 late-body build produced no artifact:\n{stderr}");
    if !wasmtime_available() {
        eprintln!("skipping p3 late-body execution: wasmtime not installed");
        return;
    }
    let Some((stdout, stderr, code)) = run_p3_http(&out) else {
        return;
    };
    assert_eq!(code, 0, "p3 late-body probe exit code; stderr:\n{stderr}");
    assert_eq!(
        stdout,
        "get:late body, three pieces\ngets:200:late body, three pieces\n",
        "p3 late-body probe stdout (an empty body = the response stream ended before the body arrived); stderr:\n{stderr}"
    );
}

#[test]
fn p3_component_speaks_framed_http() {
    let addr = spawn_http_echo();
    let dir = tempfile::tempdir().expect("tempdir");
    let src = dir.path().join("framed.almd");
    let program = format!(
        r#"import http

effect fn main() -> Unit = {{
  match http.request("POST", "http://{addr}/echo", "héllo", [("x-probe", "p3")]) {{
    ok(t) => println("req:" + t),
    err(e) => println("req err:" + e),
  }}
  match http.send(http.new_request("PUT", "http://{addr}/echo", string.repeat("x", 2048), [])) {{
    ok(r) => println("status:${{http.status(r)}}:" + http.body(r)),
    err(e) => println("status err:" + e),
  }}
  match http.get_response("http://{addr}/hello") {{
    ok(r) => println("gets:${{http.status(r)}}:" + http.body(r)),
    err(e) => println("gets err:" + e),
  }}
  match (http.get_response("http://{addr}/hello") |> result.map((r) => http.body_bytes(r))) {{
    ok(b) => println("bytes:${{bytes.len(b)}}"),
    err(e) => println("bytes err:" + e),
  }}
  match (http.send(http.new_request("DELETE", "http://{addr}/gone", "", [])) |> result.map((r) => http.body_bytes(r))) {{
    ok(b) => println("rb:${{bytes.len(b)}}"),
    err(e) => println("rb err:" + e),
  }}
  match http.request("PROPFIND", "http://{addr}/echo", "z", []) {{
    ok(t) => println("other:" + t),
    err(e) => println("other err:" + e),
  }}
}}
"#
    );
    std::fs::write(&src, program).unwrap();
    let out = dir.path().join("framed.wasm");
    let stderr = build_p3(&src, &out);
    assert!(out.exists(), "p3 framed http build produced no artifact:\n{stderr}");
    if !wasmtime_available() {
        eprintln!("skipping p3 framed http execution: wasmtime not installed");
        return;
    }
    let Some((stdout, stderr, code)) = run_p3_http(&out) else {
        return;
    };
    assert_eq!(code, 0, "p3 framed http probe exit code; stderr:\n{stderr}");
    assert_eq!(
        stdout,
        "req:len:6;probe:p3;framing:cl\nstatus:200:len:2048\ngets:200:hello from p3\nbytes:13\nrb:4\nother:len:1\n",
        "p3 framed http probe stdout; stderr:\n{stderr}"
    );
}

#[test]
fn p3_http_transport_error_leaves_the_next_exchange_intact() {
    let addr = spawn_http_echo();
    let dead = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        l.local_addr().expect("addr")
    };
    let dir = tempfile::tempdir().expect("tempdir");
    let src = dir.path().join("errs.almd");
    let program = format!(
        r#"import http

effect fn main() -> Unit = {{
  match http.get_response("http://{addr}/hello") {{
    ok(r) => println("first:${{http.status(r)}}:" + http.body(r)),
    err(e) => println("first err:" + e),
  }}
  match http.request("POST", "http://{dead}/echo", "héllo", [("x-probe", "p3")]) {{
    ok(t) => println("dead:" + t),
    err(e) => println("dead err"),
  }}
  match http.send(http.new_request("PUT", "http://{addr}/echo", string.repeat("x", 2048), [("x-probe", "again")])) {{
    ok(r) => println("after:${{http.status(r)}}:" + http.body(r)),
    err(e) => println("after err:" + e),
  }}
  match http.get("http://{dead}/hello") {{
    ok(t) => println("dead2:" + t),
    err(e) => println("dead2 err"),
  }}
  match http.get("http://{addr}/hello") {{
    ok(t) => println("last:" + t),
    err(e) => println("last err:" + e),
  }}
}}
"#
    );
    std::fs::write(&src, program).unwrap();
    let out = dir.path().join("errs.wasm");
    let stderr = build_p3(&src, &out);
    assert!(out.exists(), "p3 http err-path build produced no artifact:\n{stderr}");
    if !wasmtime_available() {
        eprintln!("skipping p3 http err-path execution: wasmtime not installed");
        return;
    }
    let Some((stdout, stderr, code)) = run_p3_http(&out) else {
        return;
    };
    assert_eq!(code, 0, "p3 http err-path probe exit code; stderr:\n{stderr}");
    assert_eq!(
        stdout,
        "first:200:hello from p3\ndead err\nafter:200:len:2048;probe:again;framing:cl\ndead2 err\nlast:hello from p3\n",
        "p3 http err-path probe stdout; stderr:\n{stderr}"
    );
}

#[test]
fn p3_component_spells_the_fs_errno_table() {
    use almide_base::fs_errno::{EEXIST, EISDIR, ENOENT, ENOTDIR};
    if Command::new(almide_bin()).arg("--version").output().is_err() {
        return;
    }
    let d = dir().join("fserrno");
    std::fs::create_dir_all(d.join("adir")).expect("mkdir");
    std::fs::write(d.join("f.txt"), "hi\n").expect("write");
    let src = d.join("errno.almd");
    std::fs::write(&src, FS_ERRNO_TABLE).expect("write");
    let p3 = d.join("errno_p3.wasm");
    build_p3_structural(&src, &p3);
    if !wasmtime_available() {
        return;
    }
    let Some((out, err, code)) = run_p3_dir(&p3, &d) else {
        return;
    };
    let expected = [
        format!("fs.read_text(\"f.txt/x\"): {}", ENOTDIR.text),
        format!("fs.write_text(\"f.txt/y\"): {}", ENOTDIR.text),
        format!("fs.mkdir_p(\"f.txt\"): {}", EEXIST.text),
        format!("fs.mkdir_p(\"f.txt\"): {}", EEXIST.text),
        "ok".to_string(),
        format!("fs.mkdir_p(\"f.txt/sub\"): {}", ENOTDIR.text),
        format!("fs.read_text(\"nope.txt\"): {}", ENOENT.text),
        format!("fs.write_text(\"adir\"): {}", EISDIR.text),
    ]
    .join("\n")
        + "\n";
    assert_eq!(out, expected, "the p3 lane's errno texts are the table's (stderr: {err})");
    assert_eq!(code, 0);
}

fn copy_builtins(component: &[u8]) -> (usize, usize) {
    use wasmparser::{CanonicalFunction, CanonicalOption, Parser, Payload};
    let (mut asy, mut sync) = (0, 0);
    for payload in Parser::new(0).parse_all(component) {
        let Payload::ComponentCanonicalSection(section) = payload.expect("parse component") else {
            continue;
        };
        for func in section {
            let options = match func.expect("canonical function") {
                CanonicalFunction::StreamRead { options, .. }
                | CanonicalFunction::StreamWrite { options, .. }
                | CanonicalFunction::FutureRead { options, .. }
                | CanonicalFunction::FutureWrite { options, .. } => options,
                _ => continue,
            };
            if options.iter().any(|o| matches!(o, CanonicalOption::Async)) {
                asy += 1;
            } else {
                sync += 1;
            }
        }
    }
    (asy, sync)
}

#[test]
fn p3_components_need_no_feature_flag() {
    if Command::new(almide_bin()).arg("--version").output().is_err() {
        return;
    }
    let addr = spawn_http_echo();
    let d = dir().join("no-flag");
    std::fs::create_dir_all(&d).expect("mkdir");
    std::fs::write(d.join("in.txt"), "fs line").expect("fixture file");
    let programs: [(&str, String); 4] = [
        ("hello", "effect fn main() -> Unit = println(\"hello\")\n".to_string()),
        (
            "fs",
            r#"import fs

effect fn main() -> Unit = {
  fs.write_text("out.txt", fs.read_text("in.txt")! + " copied")!
  println(fs.read_text("out.txt")!)
}
"#
            .to_string(),
        ),
        (
            "http",
            format!(
                "import http\n\neffect fn main() -> Unit = println(http.get(\"http://{addr}/hello\")!)\n"
            ),
        ),
        (
            "env",
            "import env\n\neffect fn main() -> Unit = {\n  env.sleep_ms(1)\n  println(\"${list.len(env.args())} ${env.get(\"P3_NO_FLAG\") ?? \"none\"}\")\n}\n"
                .to_string(),
        ),
    ];
    let mut features = wasmparser::WasmFeatures::default();
    features.remove(wasmparser::WasmFeatures::CM_MORE_ASYNC_BUILTINS);
    for (name, src) in &programs {
        let source = d.join(format!("{name}.almd"));
        std::fs::write(&source, src).expect("write program");
        let wasm = d.join(format!("{name}.p3.wasm"));
        build_p3(&source, &wasm);
        let bytes = std::fs::read(&wasm).expect("read component");
        let (asy, sync) = copy_builtins(&bytes);
        assert_eq!(sync, 0, "{name}: {sync} synchronous stream/future builtin(s) — the 🚝 gate");
        assert!(asy > 0, "{name}: the scan found no copy builtin at all (the reader is blind)");
        wasmparser::Validator::new_with_features(features)
            .validate_all(&bytes)
            .unwrap_or_else(|e| panic!("{name}: invalid without component-model-more-async-builtins: {e}"));
    }
    if !wasmtime_available() || !wasmtime_runs_p3() {
        return;
    }
    let runs: [(&str, &[&str], &str); 4] = [
        ("hello", &[], "hello\n"),
        ("fs", &["--dir", "."], "fs line copied\n"),
        ("http", &["-S", "http=y"], "hello from p3\n"),
        ("env", &[], "0 none\n"),
    ];
    for (name, flags, want) in runs {
        let out = Command::new("wasmtime")
            .arg("run")
            .args(flags)
            .arg(d.join(format!("{name}.p3.wasm")))
            .current_dir(&d)
            .stdin(Stdio::null())
            .output()
            .expect("spawn wasmtime");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{name}: `wasmtime run {}` refused it:\n{stderr}", flags.join(" "));
        assert_eq!(String::from_utf8_lossy(&out.stdout), want, "{name}: stdout (stderr: {stderr})");
    }
}

const ENV_PROBE: &str = r#"import env

effect fn main() -> Unit = {
  println(env.get("P3_PROBE_KEY") ?? "<none>")
  println(env.get("P3_PROBE") ?? "<none>")
  println(env.get("P3_PROBE_EMPTY") ?? "<none>")
  println(env.get("P3_PROBE_ABSENT") ?? "<none>")
  println(env.get("P3_PROBE_KEY") ?? "<none>")
  let a = env.args()
  println("argc=${list.len(a)}")
  for x in a {
    println("arg=[${x}]")
  }
  let t0 = datetime.monotonic_ns()
  env.sleep_ms(120)
  let dt = datetime.monotonic_ns() - t0
  println(if dt >= 120000000 then "slept" else "short: ${dt}")
  env.sleep_ms(-5)
  println("done")
}
"#;

#[test]
fn p3_component_serves_env_args_and_sleep_like_native() {
    if Command::new(almide_bin()).arg("--version").output().is_err() {
        return;
    }
    let d = dir().join("env-probe");
    std::fs::create_dir_all(&d).expect("mkdir");
    let src = d.join("env_probe.almd");
    std::fs::write(&src, ENV_PROBE).expect("write probe");
    let p3 = d.join("env_probe.p3.wasm");
    build_p3(&src, &p3);
    let vars = [("P3_PROBE_KEY", "välue ✓=x"), ("P3_PROBE_KEY_LONGER", "no"), ("P3_PROBE_EMPTY", "")];
    let args = ["one", "two words", ""];
    let native = Command::new(almide_bin())
        .arg("run")
        .arg(&src)
        .arg("--")
        .args(args)
        .envs(vars)
        .env_remove("P3_PROBE")
        .env_remove("P3_PROBE_ABSENT")
        .output()
        .expect("spawn almide run");
    let native_out = String::from_utf8_lossy(&native.stdout).to_string();
    assert!(native.status.success(), "native: {}", String::from_utf8_lossy(&native.stderr));
    assert_eq!(
        native_out,
        "välue ✓=x\n<none>\n\n<none>\nvälue ✓=x\nargc=3\narg=[one]\narg=[two words]\narg=[]\nslept\ndone\n",
        "the native oracle moved"
    );
    if !wasmtime_available() || !wasmtime_runs_p3() {
        return;
    }
    let mut run = Command::new("wasmtime");
    run.arg("run");
    for (k, v) in vars {
        run.arg("--env").arg(format!("{k}={v}"));
    }
    let out = run.arg(&p3).args(args).stdin(Stdio::null()).output().expect("spawn wasmtime");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), native.status.code(), "exit code (stderr: {stderr})");
    assert_eq!(String::from_utf8_lossy(&out.stdout), native_out, "p3 stdout diverged from native (stderr: {stderr})");
    assert_eq!(stderr, String::from_utf8_lossy(&native.stderr), "p3 stderr diverged from native");
}
