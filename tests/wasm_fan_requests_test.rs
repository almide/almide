use std::io::{Read, Write};
use std::process::Command;

const PEERS: usize = 40;
const ARMS: usize = 16;

const SHAPES: &str = r#"import http

type Page = { url: String, size: Int }

effect fn page(u: String, tag: String) -> Result[Page, String] = {
  let body = http.request("GET", u, "", [("x-tag", tag)])!
  println("got ${tag} ${body}")
  if string.ends_with(body, "3") then err("no ${body}") else ok(Page { url: u, size: string.len(body) })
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
  let b: Result[List[String], String] = fan.map(ns, (n) => {
    let body = http.request("GET", "${base}/b${n}", "", [("x", "y")])!
    println("b ${n}")
    if n == 2 or n == 4 then err("bad ${body}") else ok(body)
  })
  println("${b}")
  let c = fan.settle(["${base}/c", "http://127.0.0.1:1/x", "nonsense"], (u) => http.get(u))
  println("${c}")
  let d = fan.settle(ns, (n) => string.len(http.get("${base}/d${n}")!))
  println("${d}")
  let (e, f, g) = fan.settle { http.get("${base}/e")!, http.get("http://127.0.0.1:1/f"), string.len(http.get("${base}/gg") ?? "") }
  println("${e} ${f} ${g}")
  let r = fan { left: http.get("${base}/left")!, right: string.len(http.get("${base}/right")!), plain: 1 + 2 }
  println("${r.left} ${r.right} ${r.plain}")
  let empty = fan.map(list.take(ns, 0), (n) => http.get("${base}/${n}"))!
  println("${empty}")
  let h = fan.settle(ns, (n) => page("${base}/p${n}", "t${n}"))
  println("${list.map(h, (p) => match p { ok(x) => "${x.url} ${x.size}", err(m) => m })}")
}
"#;

fn read_path(s: &mut std::net::TcpStream) -> String {
    let mut buf = [0u8; 4096];
    let mut seen = Vec::new();
    while !seen.windows(4).any(|w| w == b"\r\n\r\n") {
        let k = s.read(&mut buf).expect("request");
        assert!(k > 0, "the request ended early");
        seen.extend_from_slice(&buf[..k]);
    }
    String::from_utf8_lossy(&seen).split(' ').nth(1).expect("path").to_string()
}

fn answer(s: &mut std::net::TcpStream, body: &str) {
    write!(s, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).expect("answer");
}

fn run(source: &str, target: Option<&str>, env: &[(&str, &str)]) -> (String, String, Option<i32>) {
    let dir = tempfile::tempdir().expect("scratch");
    std::fs::write(dir.path().join("main.almd"), source).expect("source");
    let mut c = Command::new(env!("CARGO_BIN_EXE_almide"));
    c.args(["run", "main.almd"]).current_dir(dir.path()).env("ALMIDE_HTTP_TIMEOUT_SECS", "20").envs(env.iter().copied());
    if let Some(t) = target {
        c.args(["--target", t]);
    }
    let out = c.output().expect("almide");
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    (text(&out.stdout), text(&out.stderr), out.status.code())
}

fn finishes_only_if_every_request_overlaps(peers: usize, body: impl Fn(u16) -> String) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let peer = std::thread::spawn(move || {
        let mut open: Vec<_> = (0..peers).map(|_| listener.accept().expect("accept").0).collect();
        for s in &mut open {
            read_path(s);
            answer(s, "ok");
        }
    });
    let (out, err, code) = run(&format!("import http\n\neffect fn main() -> Unit = {{\n{}\n}}\n", body(port)), Some("wasm"), &[]);
    assert_eq!((out.as_str(), code), ("ok\n", Some(0)), "{err}");
    peer.join().expect("peer");
}

#[test]
fn a_map_overlaps_its_requests() {
    finishes_only_if_every_request_overlaps(PEERS, |port| format!(
        "  let xs = fan.map(list.range(0, {PEERS}), (i) => http.get(\"http://127.0.0.1:{port}/${{i}}\"))!\n  println(xs[{}])", PEERS - 1));
}

#[test]
fn a_settle_overlaps_its_requests() {
    finishes_only_if_every_request_overlaps(PEERS, |port| format!(
        "  let xs = fan.settle(list.range(0, {PEERS}), (i) => http.get(\"http://127.0.0.1:{port}/${{i}}\"))\n  println(xs[{}] ?? \"lost\")", PEERS - 1));
}

#[test]
fn a_block_overlaps_its_requests() {
    finishes_only_if_every_request_overlaps(ARMS, |port| {
        let names = (0..ARMS).map(|i| format!("r{i}")).collect::<Vec<_>>().join(", ");
        let arms: String = (0..ARMS).map(|i| format!("    http.get(\"http://127.0.0.1:{port}/{i}\")!,\n")).collect();
        format!("  let ({names}) = fan {{\n{arms}  }}\n  println(if [{names}] |> list.all((r) => r == \"ok\") then \"ok\" else \"lost\")")
    });
}

#[test]
fn every_shape_answers_as_its_sequential_run_and_native_do() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    std::thread::spawn(move || {
        for s in listener.incoming() {
            std::thread::spawn(move || {
                let mut s = s.expect("accept");
                let path = read_path(&mut s);
                answer(&mut s, &path);
            });
        }
    });
    let source = SHAPES.replace("PORT", &port.to_string());
    let sequential = run(&source, Some("wasm"), &[("ALMIDE_FAN_SEQUENTIAL", "1")]);
    let overlapped = run(&source, Some("wasm"), &[]);
    let native = run(&source, None, &[]);
    assert_eq!(sequential.2, Some(0), "{}", sequential.1);
    assert_eq!((&overlapped.0, overlapped.2), (&sequential.0, sequential.2), "{}", overlapped.1);
    assert_eq!((&native.0, native.2), (&sequential.0, sequential.2), "{}", native.1);
    assert!(sequential.0.contains("err(\"bad /b2\")"), "{}", sequential.0);
}
