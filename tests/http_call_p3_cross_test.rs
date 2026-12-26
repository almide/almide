use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

#[path = "support/capped_run.rs"]
mod capped_run;

fn almide_bin() -> String {
    std::env::var("ALMIDE_BIN").unwrap_or_else(|_| env!("CARGO_BIN_EXE_almide").to_string())
}

fn wasmtime_runs_p3() -> bool {
    let Ok(o) = Command::new("wasmtime").arg("--version").output() else {
        assert!(std::env::var_os("ALMIDE_EXPECT_TOOLS").is_none(), "ALMIDE_EXPECT_TOOLS: wasmtime is not on PATH");
        return false;
    };
    let v = String::from_utf8_lossy(&o.stdout).to_string();
    let major = v.split_whitespace().nth(1).and_then(|ver| ver.split('.').next()).and_then(|m| m.parse::<u32>().ok()).unwrap_or(0);
    if major < 46 {
        assert!(std::env::var_os("ALMIDE_EXPECT_TOOLS").is_none(), "ALMIDE_EXPECT_TOOLS: {} is below the p3 floor (46)", v.trim());
        eprintln!("skipping: {} is below the p3 floor (46)", v.trim());
        return false;
    }
    true
}

fn observe(mut cmd: Command, what: &str) -> (String, Option<i32>, String) {
    cmd.stdin(Stdio::null());
    let out = capped_run::output_capped(cmd, Duration::from_secs(120)).unwrap_or_else(|e| panic!("{what}: {e}"));
    (
        String::from_utf8_lossy(&out.stdout).into_owned(),
        out.status.code(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn the_call_handle_fixture_runs_alike_on_native_and_the_p3_component() {
    if !wasmtime_runs_p3() {
        return;
    }
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("spec/embedded_cross/http_call_handle_errs.almd");
    let scratch = tempfile::tempdir().expect("tempdir");
    let mut native = Command::new(almide_bin());
    native.arg("run").arg(&src);
    let native = observe(native, "almide run");
    assert!(native.0.contains("stream-limits:"), "native did not finish:\n{}\n{}", native.0, native.2);
    let wasm = scratch.path().join("calls.wasm");
    let built = Command::new(almide_bin())
        .args(["build", src.to_str().expect("utf8"), "--target", "wasm", "-o", wasm.to_str().expect("utf8")])
        .env_remove("ALMIDE_COMPONENT_P3")
        .stdin(Stdio::null())
        .output()
        .expect("almide build");
    assert!(built.status.success(), "the default build failed:\n{}", String::from_utf8_lossy(&built.stderr));
    let mut run = Command::new("wasmtime");
    run.args(["run", "-S", "http"]).arg(&wasm);
    let p3 = observe(run, "wasmtime run");
    assert_eq!((&p3.0, p3.1), (&native.0, native.1), "the p3 component diverged from native\n--- p3 stderr\n{}", p3.2);
}

const FAN_HTTP: &str = r#"import http

effect fn main() -> Unit = {
  let urls = ["http://127.0.0.1:1/a", "http://127.0.0.1:1/b"]
  println(int.to_string(list.len(fan.settle(urls, (u) => http.get(u)))))
  let r = fan.map(urls, (u) => http.get(u))
  println(match r { ok(xs) => "ok ${list.len(xs)}", err(e) => e })
}
"#;

#[test]
fn an_http_bodied_fan_mapper_runs_alike_on_native_and_the_p3_component() {
    if !wasmtime_runs_p3() {
        return;
    }
    let scratch = tempfile::tempdir().expect("tempdir");
    let src = scratch.path().join("fan_http.almd");
    std::fs::write(&src, FAN_HTTP).expect("write");
    let mut native = Command::new(almide_bin());
    native.arg("run").arg(&src);
    let native = observe(native, "almide run");
    assert_eq!(native.0.lines().count(), 2, "native: {native:?}");
    let wasm = scratch.path().join("fan_http.wasm");
    let built = Command::new(almide_bin())
        .args(["build", src.to_str().expect("utf8"), "--target", "wasm", "-o", wasm.to_str().expect("utf8")])
        .env_remove("ALMIDE_COMPONENT_P3")
        .stdin(Stdio::null())
        .output()
        .expect("almide build");
    assert!(built.status.success(), "the default build failed:\n{}", String::from_utf8_lossy(&built.stderr));
    let mut run = Command::new("wasmtime");
    run.args(["run", "-S", "http"]).arg(&wasm);
    let p3 = observe(run, "wasmtime run");
    assert_eq!((&p3.0, p3.1), (&native.0, native.1), "the p3 component diverged from native\n--- p3 stderr\n{}", p3.2);
}

const FAN_SHAPES: &str = r#"import env
import http

effect fn late(base: String) -> Result[String, String] = {
  env.sleep_ms(30)
  println("slept")
  let x = http.get("${base}/x")!
  ok(x)
}

effect fn twice_asleep() -> Result[Float, String] = {
  env.sleep_ms(10)
  env.sleep_ms(10)
  ok(2.5)
}

effect fn page(u: String, tag: String) -> Result[Int, String] = {
  let body = http.request("POST", u, tag, [("x-tag", tag)])!
  println("got ${tag} ${body}")
  if string.ends_with(body, "3") then err("no ${body}") else ok(string.len(body))
}

effect fn main() -> Unit = {
  let base = "http://127.0.0.1:PORT"
  let ns = list.range(0, 5)
  let a = fan.map(ns, (n) => {
    let body = http.get("${base}/a${n}")!
    println("a ${n} ${body}")
    ok(string.len(body) + n)
  })!
  println("${a}")
  println("${fan.settle(["${base}/c", "http://127.0.0.1:1/x", "nonsense", "${base}/binary", "${base}/large", "ftp://x/y"], (u) => http.get(u))}")
  let bad = fan.settle(["a b", "ok"], (k) => http.request("GET", "${base}/h", "", [(k, "v")]))
  println("${bad}")
  println("${fan.settle(ns, (n) => page("${base}/p${n}", "t${n}"))}")
  let big = string.repeat("x", 300000)
  println("${fan.settle(ns, (n) => string.len(http.request("POST", "${base}/big${n}", big, [])!))}")
  println("${fan.settle(ns, (n) => {
    let first = http.get("${base}/one${n}")!
    let second = http.get("${base}${first}/two")!
    println("then ${n}")
    string.len(http.get("${base}${second}/three")!)
  })}")
  let (l, r) = fan { http.get("${base}/left")!, string.len(http.get("${base}/right")!) }
  println("${l} ${r}")
  let (x, y, z) = fan { late(base)!, string.len(http.get("${base}${http.get("${base}/y")!}/again")!), twice_asleep()! }
  println("${x} ${y} ${z}")
}
"#;

fn fan_peer() -> u16 {
    use std::io::{BufRead, BufReader, Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    std::thread::spawn(move || {
        for s in listener.incoming() {
            std::thread::spawn(move || {
                let mut r = BufReader::new(s.expect("accept"));
                let (mut path, mut len, mut line) = (String::new(), 0usize, String::new());
                while r.read_line(&mut line).expect("head") > 2 {
                    if path.is_empty() {
                        path = line.split(' ').nth(1).expect("path").to_string();
                    }
                    if let Some(n) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        len = n.trim().parse().expect("length");
                    }
                    line.clear();
                }
                let mut sent = vec![0u8; len];
                r.read_exact(&mut sent).expect("body");
                let body = match path.as_str() {
                    "/binary" => b"\xffa\xc3\xa9\xe2\x82".to_vec(),
                    "/large" => vec![b'z'; 5000],
                    _ => path.into_bytes(),
                };
                let mut s = r.into_inner();
                write!(s, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).expect("answer");
                s.write_all(&body).expect("answer");
            });
        }
    });
    port
}

fn built_component(source: &str, sequential: bool) -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().expect("tempdir");
    let (src, wasm) = (dir.path().join("fan.almd"), dir.path().join("fan.wasm"));
    std::fs::write(&src, source).expect("source");
    let mut c = Command::new(almide_bin());
    c.arg("build").arg(&src).args(["--target", "wasm", "-o"]).arg(&wasm).env_remove("ALMIDE_COMPONENT_P3");
    if sequential {
        c.env("ALMIDE_FAN_SEQUENTIAL", "1");
    }
    let (_, code, err) = observe(c, "almide build");
    assert_eq!(code, Some(0), "the build failed:\n{err}");
    (dir, wasm)
}

fn component_run(wasm: &Path, vars: &[&str]) -> (String, Option<i32>, String) {
    let mut run = Command::new("wasmtime");
    run.args(["run", "-S", "http"]);
    for v in vars {
        run.args(["--env", v]);
    }
    run.arg(wasm);
    observe(run, "wasmtime run")
}

#[test]
fn a_built_fan_answers_as_its_sequential_build_and_native_do() {
    if !wasmtime_runs_p3() {
        return;
    }
    const LIMIT: &str = "ALMIDE_HTTP_MAX_RESPONSE_BYTES=4096";
    let source = FAN_SHAPES.replace("PORT", &fan_peer().to_string());
    let (dir, overlapped) = built_component(&source, false);
    let (_seq, sequential) = built_component(&source, true);
    let mut native = Command::new(almide_bin());
    native.arg("run").arg(dir.path().join("fan.almd")).env("ALMIDE_HTTP_MAX_RESPONSE_BYTES", "4096");
    let native = observe(native, "almide run");
    let sequential = component_run(&sequential, &[LIMIT]);
    let overlapped = component_run(&overlapped, &[LIMIT]);
    assert_eq!((&overlapped.0, overlapped.1), (&sequential.0, sequential.1), "{}", overlapped.2);
    assert_eq!((&overlapped.0, overlapped.1), (&native.0, native.1), "{}", native.2);
    assert!(native.0.contains("4096") && native.0.contains("no /p3"), "{}", native.0);
}

#[test]
fn a_built_fan_overlaps_its_requests() {
    if !wasmtime_runs_p3() {
        return;
    }
    use std::io::{Read, Write};
    const PEERS: usize = 40;
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let peer = std::thread::spawn(move || {
        let mut open: Vec<_> = (0..PEERS).map(|_| listener.accept().expect("accept").0).collect();
        for s in &mut open {
            let mut buf = [0u8; 4096];
            assert!(s.read(&mut buf).expect("request") > 0);
            s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok").expect("answer");
        }
    });
    let (_dir, wasm) = built_component(
        &format!("import http\n\neffect fn main() -> Unit = {{\n  let xs = fan.map(list.range(0, {PEERS}), (i) => http.get(\"http://127.0.0.1:{port}/${{i}}\"))!\n  println(\"${{list.len(xs)}}\")\n}}\n"),
        false,
    );
    let out = component_run(&wasm, &["ALMIDE_HTTP_TIMEOUT_SECS=20"]);
    assert_eq!((out.0.as_str(), out.1), ("40\n", Some(0)), "{}", out.2);
    peer.join().expect("peer");
}

#[test]
fn a_built_fan_keeps_the_http_get_timeout() {
    if !wasmtime_runs_p3() {
        return;
    }
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let source = format!("import http\n\neffect fn main() -> Unit = println(\"${{fan.settle([1, 2], (i) => http.get(\"http://127.0.0.1:{port}/${{i}}\"))}}\")\n");
    let (_a, overlapped) = built_component(&source, false);
    let (_b, sequential) = built_component(&source, true);
    let brief = ["ALMIDE_HTTP_TIMEOUT_SECS=1"];
    let (overlapped, sequential) = (component_run(&overlapped, &brief), component_run(&sequential, &brief));
    assert_eq!((&overlapped.0, overlapped.1), (&sequential.0, sequential.1), "{}", overlapped.2);
    assert!(overlapped.0.contains("err("), "{}", overlapped.0);
    drop(listener);
}

#[test]
fn a_service_that_fans_over_requests_still_builds() {
    built_component(
        "import http\n\neffect fn main() -> Unit = {\n  http.serve(18951, (req) => {\n    let xs = fan.map([1, 2], (n) => http.get(\"http://127.0.0.1:1/${n}\"))\n    match xs { ok(v) => http.response(200, list.join(v, \",\")), err(e) => http.response(500, e) }\n  })\n}\n",
        false,
    );
}
