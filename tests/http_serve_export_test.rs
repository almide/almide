#![cfg(unix)]

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

fn almide_bin() -> String {
    if let Ok(bin) = std::env::var("ALMIDE_BIN") {
        return bin;
    }
    let cargo_bin = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/release/almide");
    if cargo_bin.exists() {
        return cargo_bin.to_str().expect("utf8 path").to_string();
    }
    "almide".to_string()
}

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("spec/serve_cross/http_serve_export.almd")
}

fn wasmtime_serves_p3() -> bool {
    let major = Command::new("wasmtime")
        .arg("--version")
        .output()
        .ok()
        .and_then(|o| String::from_utf8_lossy(&o.stdout).split_whitespace().nth(1).map(str::to_string))
        .and_then(|v| v.split('.').next().and_then(|m| m.parse::<u32>().ok()))
        .unwrap_or(0);
    if major < 46 {
        assert!(std::env::var_os("ALMIDE_EXPECT_TOOLS").is_none(), "ALMIDE_EXPECT_TOOLS: no wasmtime at the p3 floor (46)");
        eprintln!("skipping the serve export's execution: no wasmtime at the p3 floor (46)");
        return false;
    }
    true
}

include!("http_serve_test_parts/ports.rs");

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("almide-serve-export-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("scratch dir");
    dir
}

fn build_export(dir: &Path) -> PathBuf {
    let out = dir.join("app.wasm");
    let r = Command::new(almide_bin())
        .arg("build")
        .arg(fixture())
        .args(["--target", "wasm", "-o"])
        .arg(&out)
        .output()
        .expect("almide build runs");
    assert!(r.status.success(), "almide build --target wasm failed:\n{}", String::from_utf8_lossy(&r.stderr));
    out
}

fn spawn(mut c: Command, log: &Path) -> Child {
    let file = std::fs::File::create(log).expect("log file");
    c.process_group(0)
        .stdin(Stdio::null())
        .stdout(file.try_clone().expect("log handle"))
        .stderr(file);
    c.spawn().expect("server starts")
}

fn kill_group(child: &mut Child) {
    let _ = Command::new("kill").args(["-9", "--", &format!("-{}", child.id())]).status();
    let _ = child.kill();
    let _ = child.wait();
}

fn serve_artifact(dir: &Path, wasm: &Path, flags: &[String]) -> (u16, Child) {
    let port = free_port();
    let mut wc = Command::new("wasmtime");
    wc.arg("serve").arg("--addr").arg(format!("127.0.0.1:{port}")).args(flags).arg(wasm);
    (port, spawn(wc, &dir.join("wasmtime.log")))
}

fn serve_native(dir: &Path) -> (u16, Child) {
    let port = free_port();
    let mut nc = Command::new(almide_bin());
    nc.arg("run").arg(fixture()).arg("--").arg(port.to_string());
    (port, spawn(nc, &dir.join("native.log")))
}

fn ask(port: u16, raw: &[u8]) -> Vec<u8> {
    let deadline = Instant::now() + Duration::from_secs(300);
    let mut conn = loop {
        match TcpStream::connect(("127.0.0.1", port)) {
            Ok(c) => break c,
            Err(e) => {
                assert!(Instant::now() < deadline, "server on {port} never accepted: {e}");
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    };
    conn.set_read_timeout(Some(Duration::from_secs(60))).expect("timeout");
    let _ = conn.write_all(raw);
    let mut out = Vec::new();
    let _ = conn.read_to_end(&mut out);
    out
}

fn request(method: &str, target: &str, headers: &[(&str, &str)], body: &[u8]) -> Vec<u8> {
    let mut head = format!("{method} {target} HTTP/1.1\r\nHost: t\r\nConnection: close\r\n");
    for (k, v) in headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    if !body.is_empty() {
        head.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    head.push_str("\r\n");
    let mut raw = head.into_bytes();
    raw.extend_from_slice(body);
    raw
}

#[derive(Debug, PartialEq, Eq)]
struct Observed {
    status: u16,
    headers: BTreeMap<String, Vec<String>>,
    body: Vec<u8>,
}

const HOST_FIELDS: &[&str] = &["date", "connection", "keep-alive", "transfer-encoding", "content-length"];

fn observe(raw: &[u8]) -> Result<Observed, String> {
    let mut raw = raw;
    while raw.starts_with(b"HTTP/1.1 100") {
        let cut = raw.windows(4).position(|w| w == b"\r\n\r\n").ok_or("an interim head without its end")?;
        raw = &raw[cut + 4..];
    }
    let cut = raw.windows(4).position(|w| w == b"\r\n\r\n").ok_or("no end of the response head")?;
    let head = std::str::from_utf8(&raw[..cut]).map_err(|e| format!("the head is not UTF-8: {e}"))?;
    let rest = &raw[cut + 4..];
    let mut lines = head.split("\r\n");
    let status_line = lines.next().unwrap_or_default();
    let status = status_line
        .split(' ')
        .nth(1)
        .and_then(|c| c.parse::<u16>().ok())
        .ok_or_else(|| format!("no status code in {status_line:?}"))?;
    let mut headers: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let (mut length, mut chunked) = (None, false);
    for line in lines {
        let (name, value) = line.split_once(':').ok_or_else(|| format!("a header line without a colon: {line:?}"))?;
        let name = name.to_ascii_lowercase();
        let value = value.trim_matches([' ', '\t']).to_string();
        match name.as_str() {
            "content-length" => length = value.parse::<usize>().ok(),
            "transfer-encoding" => chunked |= value.to_ascii_lowercase().contains("chunked"),
            _ => {}
        }
        if !HOST_FIELDS.contains(&name.as_str()) {
            headers.entry(name).or_default().push(value);
        }
    }
    let body = if chunked {
        dechunk(rest)?
    } else if let Some(n) = length {
        rest.get(..n).ok_or_else(|| format!("content-length {n} but {} body bytes", rest.len()))?.to_vec()
    } else {
        rest.to_vec()
    };
    Ok(Observed { status, headers, body })
}

fn dechunk(mut rest: &[u8]) -> Result<Vec<u8>, String> {
    let mut body = Vec::new();
    loop {
        let eol = rest.windows(2).position(|w| w == b"\r\n").ok_or("a chunk size line without CRLF")?;
        let size = std::str::from_utf8(&rest[..eol]).map_err(|e| format!("chunk size: {e}"))?;
        let n = usize::from_str_radix(size.split(';').next().unwrap_or_default().trim(), 16)
            .map_err(|e| format!("chunk size {size:?}: {e}"))?;
        rest = &rest[eol + 2..];
        if n == 0 {
            return Ok(body);
        }
        body.extend_from_slice(rest.get(..n).ok_or("a chunk shorter than its size")?);
        rest = rest.get(n..).and_then(|r| r.strip_prefix(b"\r\n")).ok_or("a chunk without its CRLF")?;
    }
}

fn script() -> Vec<Vec<u8>> {
    vec![
        request("GET", "/hello", &[], b""),
        request("POST", "/echo", &[("X-Token", "abc")], "日本語 ok".as_bytes()),
        request("GET", "/echo", &[], b""),
        request("GET", "/teapot", &[], b""),
        request("GET", "/fail", &[], b""),
        request("GET", "/missing?x=1&y=%E7%8C%AB", &[], b""),
        request("DELETE", "/hello", &[], b""),
        request("PUT", "/echo", &[], b"a\xffb\xe3\x81c\xf0\x9f\x98\x80"),
        request("GET", "/s42", &[], b""),
        request("GET", "/s103", &[], b""),
        request("GET", "/hname", &[], b""),
        request("GET", "/hctl", &[], b""),
        request("GET", "/hframe", &[], b""),
    ]
}

const REFUSED_AT: &[(usize, &str)] = &[
    (8, "response status 42 is not a final status code"),
    (9, "response status 103 is not a final status code"),
    (10, "response header name \"a b\" is not a token"),
    (11, "response header X-C has a control character in its value"),
];

const FRAMED_AT: usize = 12;

#[test]
fn the_stock_serve_export_answers_what_native_answers_under_wasmtime_serve() {
    let dir = scratch("replay");
    let wasm = build_export(&dir);
    let bytes = std::fs::read(&wasm).expect("read the artifact");
    let has = |s: &[u8]| bytes.windows(s.len()).any(|w| w == s);
    assert!(has(b"wasi:http/handler@0.3.0"), "the artifact exports no wasi:http/handler@0.3.0");
    assert!(!has(b"wasi:filesystem"), "the serve export imports wasi:filesystem");
    assert!(!has(b"wasi:cli/run"), "the serve export still carries wasi:cli/run");
    if !wasmtime_serves_p3() {
        return;
    }

    let (wport, mut served) = serve_artifact(&dir, &wasm, &[]);
    let (nport, mut native) = serve_native(&dir);

    let script = script();
    let answers: Vec<(Vec<u8>, Vec<u8>)> = script.iter().map(|r| (ask(nport, r), ask(wport, r))).collect();
    let big = vec![b'a'; (1 << 20) + 1];
    let over_body = ask(wport, &request("POST", "/echo", &[], &big));
    let at_limit = ask(wport, &request("POST", "/echo", &[], &big[..1 << 20]));
    let long = format!("/{}", "x".repeat(8200));
    let over_line = ask(wport, &request("GET", &long, &[], b""));
    let under_line = ask(wport, &request("GET", &long[..8100], &[], b""));
    let concurrent: Vec<Vec<u8>> = std::thread::scope(|s| {
        let hs: Vec<_> = (0..16).map(|_| s.spawn(|| ask(wport, &request("GET", "/hello", &[], b"")))).collect();
        hs.into_iter().map(|h| h.join().expect("a concurrent request")).collect()
    });
    let trapped = ask(wport, &request("GET", "/trap", &[], b""));
    let after_trap = ask(wport, &request("GET", "/hello", &[], b""));
    kill_group(&mut served);
    kill_group(&mut native);
    let log = std::fs::read_to_string(dir.join("wasmtime.log")).unwrap_or_default();

    let first = observe(&answers[0].0).expect("native answered /hello");
    assert_eq!((first.status, first.body.as_slice()), (200, b"hello from almide".as_slice()));
    for (i, (n, w)) in answers.iter().enumerate() {
        let (on, ow) = (observe(n), observe(w));
        assert!(
            on.is_ok() && on == ow,
            "request {i} answered differently:\nnative: {on:?}\nexport: {ow:?}\nnative raw: {:?}\nexport raw: {:?}\nwasmtime log:\n{log}",
            String::from_utf8_lossy(n),
            String::from_utf8_lossy(w)
        );
    }
    for (i, _why) in REFUSED_AT {
        for (leg, raw) in [("native", &answers[*i].0), ("export", &answers[*i].1)] {
            let o = observe(raw).unwrap_or_else(|e| panic!("{leg} {i}: {e}"));
            assert_eq!((o.status, String::from_utf8_lossy(&o.body).into_owned()), (500, "Internal Server Error".to_string()), "{leg} {i}\n{log}");
        }
    }
    for (leg, raw) in [("native", &answers[FRAMED_AT].0), ("export", &answers[FRAMED_AT].1)] {
        let o = observe(raw).unwrap_or_else(|e| panic!("{leg}: {e}"));
        assert_eq!((o.status, o.body.as_slice()), (200, b"hello".as_slice()), "{leg}\n{log}");
        assert_eq!(o.headers.keys().collect::<Vec<_>>(), ["content-type", "x-content-type-options", "x-kept"], "{leg}: {:?}", String::from_utf8_lossy(raw));
    }
    let refused = |raw: &[u8], status: u16, reason: &str| {
        let o = observe(raw).unwrap_or_else(|e| panic!("{e}: {:?}\n{log}", String::from_utf8_lossy(raw)));
        assert_eq!((o.status, o.body.as_slice()), (status, reason.as_bytes()), "{log}");
        assert_eq!(o.headers.get("content-type").map(Vec::as_slice), Some(["text/plain".to_string()].as_slice()));
    };
    refused(&over_body, 413, "Content Too Large");
    refused(&over_line, 414, "URI Too Long");
    let ok_status = |raw: &[u8]| observe(raw).map(|o| o.status).unwrap_or(0);
    assert_eq!(ok_status(&at_limit), 201, "a body of exactly 1 MiB is admitted");
    assert_eq!(ok_status(&under_line), 404, "a request line under 8 KiB reaches the handler");
    for c in &concurrent {
        let o = observe(c).unwrap_or_else(|e| panic!("{e}\n{log}"));
        assert_eq!((o.status, o.body.as_slice()), (200, b"hello from almide".as_slice()), "{log}");
    }
    assert_eq!(ok_status(&trapped), 500, "a trap answers the host's 500");
    assert_eq!(ok_status(&after_trap), 200, "the host serves on with a fresh instance");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_431_limits_answer_at_natives_boundaries_under_wasmtime_serve() {
    let dir = scratch("h431");
    let wasm = build_export(&dir);
    if !wasmtime_serves_p3() {
        return;
    }
    let (wport, mut served) = serve_artifact(&dir, &wasm, &[]);
    let (nport, mut native) = serve_native(&dir);
    let fields = |n: usize| (0..n).map(|k| (format!("X-H{k}"), "v".to_string())).collect::<Vec<_>>();
    let big = |line: usize| vec![("X-Big".to_string(), "a".repeat(line - "X-Big: \r\n".len()))];
    let cases = [
        ("100 fields", fields(98), 200),
        ("101 fields", fields(99), 431),
        ("an 8192-byte header line", big(8192), 200),
        ("an 8193-byte header line", big(8193), 431),
    ];
    let answers: Vec<(Vec<u8>, Vec<u8>)> = cases
        .iter()
        .map(|(_, h, _)| {
            let h: Vec<(&str, &str)> = h.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
            let raw = request("GET", "/hello", &h, b"");
            (ask(nport, &raw), ask(wport, &raw))
        })
        .collect();
    kill_group(&mut served);
    kill_group(&mut native);
    let log = std::fs::read_to_string(dir.join("wasmtime.log")).unwrap_or_default();
    for ((name, _, status), (n, w)) in cases.iter().zip(&answers) {
        let (on, ow) = (observe(n), observe(w));
        let on = on.unwrap_or_else(|e| panic!("{name}: native: {e}: {:?}", String::from_utf8_lossy(n)));
        assert_eq!(on.status, *status, "{name}: native answered {on:?}");
        if *name == "101 fields" {
            let ow = ow.unwrap_or_else(|e| panic!("{name}: export: {e}: {:?}\n{log}", String::from_utf8_lossy(w)));
            assert_eq!(on.body, b"Request Header Fields Too Large", "{name}: native's reason");
            assert_eq!((ow.status, ow.body.as_slice(), ow.headers.is_empty()), (431, b"".as_slice(), true), "{name}: the host's answer changed: {ow:?}\n{log}");
            continue;
        }
        assert!(
            Ok(&on) == ow.as_ref(),
            "{name} answered differently:\nnative: {on:?}\nexport: {ow:?}\nexport raw: {:?}\nwasmtime log:\n{log}",
            String::from_utf8_lossy(w)
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_reused_instance_answers_many_requests_in_constant_heap() {
    const REQUESTS: usize = 200;
    let dir = scratch("arena");
    let wasm = build_export(&dir);
    if !wasmtime_serves_p3() {
        return;
    }
    let mut flags = vec!["-W".to_string(), format!("max-memory-size={}", 2 << 20)];
    let help = Command::new("wasmtime").args(["serve", "--help"]).output().map(|o| o.stdout).unwrap_or_default();
    if String::from_utf8_lossy(&help).contains("--max-instance-reuse-count") {
        flags.extend(["--max-instance-reuse-count".to_string(), REQUESTS.to_string()]);
    }
    let (wport, mut served) = serve_artifact(&dir, &wasm, &flags);
    let body: Vec<u8> = (0..4096).map(|k| b'a' + (k % 26) as u8).collect();
    let mut want = b"POST ".to_vec();
    want.extend_from_slice(&body);
    let failed: Vec<(usize, Result<Observed, String>)> = (0..REQUESTS)
        .map(|k| (k, observe(&ask(wport, &request("POST", "/echo", &[], &body)))))
        .filter(|(_, o)| !matches!(o, Ok(o) if o.status == 201 && o.body == want))
        .collect();
    kill_group(&mut served);
    let log = std::fs::read_to_string(dir.join("wasmtime.log")).unwrap_or_default();
    assert!(
        failed.is_empty(),
        "{} of {REQUESTS} requests failed under a 2 MiB memory ceiling, the first: {:?}\nwasmtime log:\n{log}",
        failed.len(),
        failed.first().map(|(k, o)| (k, o.as_ref().map(|o| o.status)))
    );
    let _ = std::fs::remove_dir_all(&dir);
}

const ABORT_REUSE_APP: &str = r#"import http

effect fn app(req: HttpRequest) -> HttpResponse = {
  let xs = [10, 20, 30]
  match http.path(req) {
    "/abort" => {
      let big = list.range(0, 20000) |> list.map((i) => "${i}")
      http.response(200, "big ${list.len(big)} ${xs[9]}")
    },
    _ => http.response(200, "ok ${string.len(http.body(req))}"),
  }
}

effect fn main() -> Unit = http.serve(8080, app)!
"#;

#[test]
fn aborting_requests_leave_nothing_a_later_request_on_the_reuse_path_sees() {
    const ROUNDS: usize = 5;
    const SERVED: usize = 40;
    let dir = scratch("abort-reuse");
    let src = dir.join("app.almd");
    std::fs::write(&src, ABORT_REUSE_APP).expect("write the app");
    let wasm = dir.join("app.wasm");
    let r = Command::new(almide_bin())
        .arg("build")
        .arg(&src)
        .args(["--target", "wasm", "-o"])
        .arg(&wasm)
        .output()
        .expect("almide build runs");
    assert!(r.status.success(), "the build failed:\n{}", String::from_utf8_lossy(&r.stderr));
    if !wasmtime_serves_p3() {
        return;
    }
    let mut flags = vec!["-W".to_string(), format!("max-memory-size={}", 2 << 20)];
    let help = Command::new("wasmtime").args(["serve", "--help"]).output().map(|o| o.stdout).unwrap_or_default();
    if String::from_utf8_lossy(&help).contains("--max-instance-reuse-count") {
        flags.extend(["--max-instance-reuse-count".to_string(), "250".to_string()]);
    }
    let (port, mut served) = serve_artifact(&dir, &wasm, &flags);
    let body: Vec<u8> = (0..4096).map(|k| b'a' + (k % 26) as u8).collect();
    let mut failed = Vec::new();
    for round in 0..ROUNDS {
        for k in 0..=SERVED {
            let (raw, want) = if k < SERVED {
                (request("POST", "/ok", &[], &body), (200, b"ok 4096".as_slice()))
            } else {
                (request("GET", "/abort", &[], b""), (500, b"".as_slice()))
            };
            let o = observe(&ask(port, &raw));
            let good = matches!(&o, Ok(o) if o.status == want.0 && (want.0 != 200 || o.body == want.1));
            if !good {
                failed.push((round, k, o.map(|o| o.status)));
            }
        }
    }
    std::thread::sleep(Duration::from_millis(500));
    kill_group(&mut served);
    let log = std::fs::read_to_string(dir.join("wasmtime.log")).unwrap_or_default();
    assert!(failed.is_empty(), "{} answer(s) wrong, the first (round, request, status): {:?}\nwasmtime log:\n{log}", failed.len(), failed.first());
    let discarded = log.lines().filter(|l| l.starts_with("worker failed")).count();
    assert_eq!(discarded, ROUNDS, "each abort's worker is discarded:\n{log}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_server_that_is_not_serve_shaped_or_reads_files_is_refused_for_stock_wasm() {
    let dir = scratch("shape");
    let cases = [
        (
            "unshaped.almd",
            "import http\n\neffect fn app(req: HttpRequest) -> HttpResponse = http.response(200, \"x\")\n\neffect fn main() -> Unit = {\n  println(\"ready\")\n  http.serve(8080, app)!\n}\n",
            "main` is not run",
        ),
        (
            "files.almd",
            "import fs\nimport http\n\neffect fn app(req: HttpRequest) -> HttpResponse = http.response(200, fs.read_text(\"x\")!)\n\neffect fn main() -> Unit = http.serve(8080, app)!\n",
            "wasi:filesystem",
        ),
    ];
    for (name, src, reason) in cases {
        let path = dir.join(name);
        std::fs::write(&path, src).expect("write the program");
        let r = Command::new(almide_bin())
            .arg("build")
            .arg(&path)
            .args(["--target", "wasm", "-o"])
            .arg(dir.join("out.wasm"))
            .output()
            .expect("almide build runs");
        let err = String::from_utf8_lossy(&r.stderr);
        assert!(!r.status.success(), "{name} built for stock wasm:\n{err}");
        assert!(err.contains("error[E081]") && err.contains(reason), "{name}: expected E081 naming {reason:?}:\n{err}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_stock_serve_export_sends_a_bytes_body_exactly() {
    const APP: &str = r#"import env
import http

effect fn app(req: HttpRequest) -> HttpResponse = match http.path(req) {
  "/raw" => http.response(200, bytes.from_list([0, 255, 104, 105, 192, 128, 10])),
  "/text" => http.response(200, "héllo"),
  _ => http.response(404, "no"),
}

effect fn main() -> Unit = {
  let port = env.args() |> list.get(0) ?? "0"
  http.serve(int.parse(port) ?? 0, app)!
}
"#;
    let dir = scratch("bytes-body");
    let src = dir.join("bytes_body.almd");
    std::fs::write(&src, APP).expect("write the app");
    let wasm = dir.join("app.wasm");
    let r = Command::new(almide_bin()).arg("build").arg(&src).args(["--target", "wasm", "-o"]).arg(&wasm).output().expect("almide build runs");
    assert!(r.status.success(), "almide build --target wasm failed:\n{}", String::from_utf8_lossy(&r.stderr));
    if !wasmtime_serves_p3() {
        return;
    }
    let (wport, mut served) = serve_artifact(&dir, &wasm, &[]);
    let nport = free_port();
    let mut nc = Command::new(almide_bin());
    nc.arg("run").arg(&src).arg("--").arg(nport.to_string());
    let mut native = spawn(nc, &dir.join("native.log"));
    let got: Vec<(Observed, Observed)> = ["/raw", "/text"]
        .iter()
        .map(|p| {
            let req = request("GET", p, &[], b"");
            (observe(&ask(nport, &req)).expect("native answer"), observe(&ask(wport, &req)).expect("stock answer"))
        })
        .collect();
    kill_group(&mut served);
    kill_group(&mut native);
    assert_eq!(got[0].0.body, vec![0u8, 255, 104, 105, 192, 128, 10], "native's raw body");
    assert_eq!(got[1].0.body, "héllo".as_bytes(), "native's text body");
    for (n, w) in &got {
        assert_eq!(n, w, "stock and native answer differently");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_request_body_reaches_the_handler_byte_for_byte_on_every_lane() {
    const APP: &str = r#"import env
import http

effect fn app(req: HttpRequest) -> HttpResponse = match http.path(req) {
  "/echo" => http.response(200, http.body_bytes(req)),
  "/text" => http.response(200, http.body(req)),
  "/header" => http.response(200, http.header(req, "X-Last") ?? "none"),
  _ => http.response(404, "no"),
}

effect fn main() -> Unit = {
  let port = env.args() |> list.get(0) ?? "0"
  http.serve(int.parse(port) ?? 0, app)!
}
"#;
    let every: Vec<u8> = (0..=255u8).collect();
    let high_first: Vec<u8> = (128..=255u8).chain(0..128u8).collect();
    let same_length = vec![b'a', 0xF0, 0x9F, 0x98, b'b'];
    let large: Vec<u8> = (0..200_000u32).map(|n| (n % 251) as u8).collect();
    let text = "héllo 日本語".as_bytes().to_vec();
    let bodies = [every.clone(), high_first, same_length, large, vec![0xFF], text.clone(), b"plain".to_vec(), Vec::new()];
    let mut chunked = b"POST /echo HTTP/1.1\r\nHost: t\r\nConnection: close\r\nTransfer-Encoding: chunked\r\n\r\n".to_vec();
    for part in every.chunks(100) {
        chunked.extend_from_slice(format!("{:x}\r\n", part.len()).as_bytes());
        chunked.extend_from_slice(part);
        chunked.extend_from_slice(b"\r\n");
    }
    chunked.extend_from_slice(b"0\r\n\r\n");

    let dir = scratch("request-bytes");
    let src = dir.join("request_bytes.almd");
    std::fs::write(&src, APP).expect("write the app");
    let mut lanes = Vec::new();
    for (lane, flags) in [("native", &[][..]), ("embedded", &["--target", "wasm"][..])] {
        let port = free_port();
        let mut c = Command::new(almide_bin());
        c.arg("run").arg(&src).args(flags).arg("--").arg(port.to_string());
        lanes.push((lane, port, spawn(c, &dir.join(format!("{lane}.log")))));
    }
    let wasm = dir.join("app.wasm");
    let r = Command::new(almide_bin()).arg("build").arg(&src).args(["--target", "wasm", "-o"]).arg(&wasm).output().expect("almide build runs");
    assert!(r.status.success(), "almide build --target wasm failed:\n{}", String::from_utf8_lossy(&r.stderr));
    if wasmtime_serves_p3() {
        let (port, served) = serve_artifact(&dir, &wasm, &[]);
        lanes.push(("component", port, served));
    }
    let mut wrong = Vec::new();
    for (lane, port, _) in &lanes {
        let body_of = |raw: &[u8]| observe(&ask(*port, raw)).map(|o| o.body);
        for (n, body) in bodies.iter().enumerate() {
            let got = body_of(&request("POST", "/echo", &[("X-Last", "kept")], body));
            if got.as_ref() != Ok(body) {
                let head = got.as_ref().map(|b| String::from_utf8_lossy(&b[..b.len().min(60)]).into_owned());
                wrong.push(format!("{lane}: body {n} of {} bytes came back changed, starting {head:?}", body.len()));
            }
            let lossy = String::from_utf8_lossy(body).into_owned().into_bytes();
            if body_of(&request("POST", "/text", &[], body)) != Ok(lossy) {
                wrong.push(format!("{lane}: http.body of body {n} is not its lossy text"));
            }
        }
        if body_of(&chunked).as_ref() != Ok(&every) {
            wrong.push(format!("{lane}: a chunked body came back changed"));
        }
        if body_of(&request("POST", "/header", &[("X-Last", "kept")], &every)) != Ok(b"kept".to_vec()) {
            wrong.push(format!("{lane}: the last header is lost beside a raw body"));
        }
    }
    for (_, _, child) in &mut lanes {
        kill_group(child);
    }
    if !wrong.is_empty() {
        for (lane, port, _) in &lanes {
            let log = std::fs::read_to_string(dir.join(format!("{lane}.log"))).unwrap_or_default();
            wrong.push(format!("{lane} on port {port} logged:\n{}", &log[log.len().saturating_sub(2000)..]));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_fan_in_a_served_handler_overlaps_its_waits_and_leaves_no_call_behind() {
    const APP: &str = r#"import env
import http

effect fn two(n: Int) -> Result[String, String] = {
  let a = http.get("http://127.0.0.1:PEER/a${n}")!
  let b = http.get("http://127.0.0.1:PEER/b${n}")!
  ok(a + b)
}
effect fn answer(path: String) -> Result[String, String] = match path {
  "/map" => ok(list.join(fan.map([1, 2, 3], (n) => two(n))!, ",")),
  "/arms" => {
    let (a, b, c) = fan { http.get("http://127.0.0.1:PEER/x")!, two(7)!, two(8)! }
    ok(a + b + c)
  },
  "/left" => {
    let _ = http.start(http.new_request("GET", "http://127.0.0.1:PEER/held", "", []), http.HttpLimits { total_ms: 0, idle_ms: 0 })!
    ok("left")
  },
  _ => ok("hi"),
}
effect fn main() -> Unit = http.serve(8080, (req) => http.response(200, answer(http.path(req))!))
"#;
    if !wasmtime_serves_p3() {
        return;
    }
    let dir = scratch("fan");
    let peer = std::net::TcpListener::bind("127.0.0.1:0").expect("a peer");
    let at = peer.local_addr().expect("address").port().to_string();
    let (src, wasm) = (dir.join("app.almd"), dir.join("app.wasm"));
    std::fs::write(&src, APP.replace("PEER", &at)).expect("source");
    let built = Command::new(almide_bin()).arg("build").arg(&src).args(["--target", "wasm", "-o"]).arg(&wasm).output().expect("build");
    assert!(built.status.success(), "{}", String::from_utf8_lossy(&built.stderr));
    std::thread::spawn(move || {
        let path_of = |conn: &mut TcpStream| {
            let mut head = Vec::new();
            let mut byte = [0u8; 1];
            while !head.ends_with(b"\r\n\r\n") && conn.read(&mut byte).is_ok_and(|n| n == 1) {
                head.push(byte[0]);
            }
            String::from_utf8_lossy(&head).split(' ').nth(1).unwrap_or_default().to_string()
        };
        let mut together: Vec<(TcpStream, String)> = Vec::new();
        let mut held = Vec::new();
        for conn in peer.incoming() {
            let mut conn = conn.expect("a connection");
            let path = path_of(&mut conn);
            if path.is_empty() || path == "/held" {
                held.push(conn);
                continue;
            }
            together.push((conn, path));
            let two = together.iter().all(|(_, p)| p == "/b7" || p == "/b8");
            if together.len() == if two { 2 } else { 3 } {
                for (mut conn, path) in together.drain(..) {
                    let _ = write!(conn, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{path}", path.len());
                }
            }
        }
    });
    let (port, mut server) = serve_artifact(&dir, &wasm, &[]);
    let body = |path: &str| observe(&ask(port, &request("GET", path, &[], b""))).map(|o| (o.status, String::from_utf8_lossy(&o.body).into_owned()));
    let got: Vec<_> = (0..3).flat_map(|_| ["/map", "/left", "/arms"].map(&body)).collect();
    kill_group(&mut server);
    let want = [Ok((200, "/a1/b1,/a2/b2,/a3/b3".to_string())), Ok((200, "left".to_string())), Ok((200, "/x/a7/b7/a8/b8".to_string()))];
    assert_eq!(got, want.iter().cycle().take(9).cloned().collect::<Vec<_>>());
}
