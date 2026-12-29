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
    run_in(dir.path(), "main.almd", target, env)
}

fn run_in(dir: &std::path::Path, file: &str, target: Option<&str>, env: &[(&str, &str)]) -> (String, String, Option<i32>) {
    let mut c = Command::new(env!("CARGO_BIN_EXE_almide"));
    c.args(["run", file]).current_dir(dir).env("ALMIDE_HTTP_TIMEOUT_SECS", "20").envs(env.iter().copied());
    if let Some(t) = target {
        c.args(["--target", t]);
    }
    let out = c.output().expect("almide");
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    (text(&out.stdout), text(&out.stderr), out.status.code())
}

fn finishes_only_if_every_request_overlaps(peers: usize, body: impl Fn(u16) -> String) {
    finishes_only_if_every_request_overlaps_with(peers, "", body)
}

fn finishes_only_if_every_request_overlaps_with(peers: usize, helpers: &str, body: impl Fn(u16) -> String) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let peer = std::thread::spawn(move || {
        let mut open: Vec<_> = (0..peers).map(|_| listener.accept().expect("accept").0).collect();
        for s in &mut open {
            read_path(s);
            answer(s, "ok");
        }
    });
    let (out, err, code) = run(&format!("import http\n\n{helpers}\neffect fn main() -> Unit = {{\n{}\n}}\n", body(port)), Some("wasm"), &[]);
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
    let port = echo();
    let source = SHAPES.replace("PORT", &port.to_string());
    agree(|target, env| run(&source, target, env), "err(\"bad /b2\")");
}

fn echo() -> u16 {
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
    port
}

fn agree(leg: impl Fn(Option<&str>, &[(&str, &str)]) -> (String, String, Option<i32>), expected: &str) {
    let sequential = leg(Some("wasm"), &[("ALMIDE_FAN_SEQUENTIAL", "1")]);
    let overlapped = leg(Some("wasm"), &[]);
    let native = leg(None, &[]);
    assert_eq!(sequential.2, Some(0), "{}", sequential.1);
    assert_eq!((&overlapped.0, overlapped.2), (&sequential.0, sequential.2), "{}", overlapped.1);
    assert_eq!((&native.0, native.2), (&sequential.0, sequential.2), "{}", native.1);
    assert!(sequential.0.contains(expected), "{}", sequential.0);
}

fn finishes_only_if_both_rounds_overlap(helpers: &str, body: impl Fn(u16) -> String) {
    finishes_only_if_both_rounds_overlap_with(PEERS, helpers, body, "40 /b/a39\n");
}

fn finishes_only_if_both_rounds_overlap_with(peers: usize, helpers: &str, body: impl Fn(u16) -> String, expected: &str) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let peer = std::thread::spawn(move || {
        for _ in 0..2 {
            let mut open: Vec<_> = (0..peers).map(|_| listener.accept().expect("accept").0).collect();
            for s in &mut open {
                let path = read_path(s);
                answer(s, &path);
            }
        }
    });
    let (out, err, code) = run(&format!("import http\n\n{helpers}\neffect fn main() -> Unit = {{\n{}\n}}\n", body(port)), Some("wasm"), &[]);
    assert_eq!((out.as_str(), code), (expected, Some(0)), "{err}");
    peer.join().expect("peer");
}

const TWICE: &str = r#"effect fn twice(base: String, i: Int) -> Result[String, String] = {
  let first = http.get("${base}/a${i}")!
  let next = string.trim(first)
  let second = http.get("${base}/b${next}")!
  ok(second)
}
"#;

#[test]
fn a_map_overlaps_both_requests_of_every_element() {
    finishes_only_if_both_rounds_overlap("", |port| format!(
        "  let xs = fan.map(list.range(0, {PEERS}), (i) => {{\n    let first = http.get(\"http://127.0.0.1:{port}/a${{i}}\")!\n    let second = http.get(\"http://127.0.0.1:{port}/b${{first}}\")!\n    ok(second)\n  }})!\n  println(\"${{list.len(xs)}} ${{list.last(xs) ?? \"\"}}\")"));
}

#[test]
fn a_settle_overlaps_both_requests_behind_a_function() {
    finishes_only_if_both_rounds_overlap(TWICE, |port| format!(
        "  let xs = fan.settle(list.range(0, {PEERS}), (i) => twice(\"http://127.0.0.1:{port}\", i))\n  println(\"${{list.len(xs)}} ${{(list.last(xs) ?? err(\"\")) ?? \"\"}}\")"));
}

const MANY_WAITS: &str = r#"import http
import json

effect fn chain(base: String, n: Int) -> Result[Int, String] = {
  let a = http.get("${base}/a${n}")!
  let b = http.get("${base}/b${string.len(a)}")!
  println("chain ${n}")
  if n == 3 then err("three ${b}") else ok(string.len(a) + string.len(b))
}

effect fn pages(base: String, at: Int, last: Int) -> Result[Int, String] = {
  let page = http.get("${base}/p${at}")!
  if at >= last then ok(string.len(page)) else {
    let more = pages(base, at + 1, last)!
    ok(more + string.len(page))
  }
}

effect fn main() -> Unit = {
  let base = "http://127.0.0.1:PORT"
  let ns = list.range(0, 5)
  println("${fan.settle(ns, (n) => chain(base, n))}")
  let p: Result[List[Int], String] = fan.map(ns, (n) => chain(base, n))
  println(match p { ok(x) => "ok ${x}", err(e) => "err ${e}" })
  let q: Result[List[Int], String] = fan.map(list.range(0, 100), (n) => pages(base, n, 101))
  println(match q { ok(x) => "ok ${list.len(x)}", err(e) => "err ${e}" })
  println("${fan.settle(ns, (n) => {
    let x = http.get("${base}/x${n}")!
    println("mid ${n}")
    let y = http.get("${base}/y${n}")!
    "${x} ${y}"
  })}")
  println("${fan.settle(ns, (n) => match http.get("${base}/m${n}") {
    ok(t) => ok(http.get("${base}${t}") ?? "none"),
    err(e) => err("x ${e}"),
  })}")
  println("${fan.settle([1, 0, 2], (n) => {
    let t = http.get("${base}/q${n}")!
    let u = if n == 0 then http.get("http://127.0.0.1:1/x")! else http.get("${base}${t}")!
    let v = json.parse("[${string.len(u)}]")!
    json.stringify(v)
  })}")
  let d: Result[List[Int], String] = fan.map(ns, (n) => {
    let t = http.get("${base}/d${n}")!
    println("d ${n}")
    let e = http.get("${base}/e${n}")!
    println("e ${n}")
    ok(10 / (3 - n) + string.len(t) + string.len(e))
  })
  println(match d { ok(x) => "ok ${x}", err(e) => "err ${e}" })
}
"#;

#[test]
fn elements_that_ask_many_times_answer_as_their_sequential_run_and_native_do() {
    let source = MANY_WAITS.replace("PORT", &echo().to_string());
    let last = |text: &str| text.lines().last().unwrap_or_default().to_string();
    let sequential = run(&source, Some("wasm"), &[("ALMIDE_FAN_SEQUENTIAL", "1")]);
    let overlapped = run(&source, Some("wasm"), &[]);
    let native = run(&source, None, &[]);
    assert_eq!(sequential.2, Some(1), "{}", sequential.1);
    assert_eq!((&overlapped.0, last(&overlapped.1), overlapped.2), (&sequential.0, last(&sequential.1), sequential.2), "{}", overlapped.1);
    assert_eq!((&native.0, native.2), (&sequential.0, sequential.2), "{}", native.1);
    assert!(sequential.0.ends_with("d 3\ne 3\n") && sequential.0.contains("ok 100"), "{}", sequential.0);
}

#[test]
fn a_block_overlaps_every_request_of_its_arms() {
    let arms = PEERS / 2;
    finishes_only_if_both_rounds_overlap_with(arms, TWICE, |port| {
        let calls: String = (0..arms).map(|i| match i % 2 {
            0 => format!("    string.len(twice(\"http://127.0.0.1:{port}\", {i})!),\n"),
            _ => format!("    twice(\"http://127.0.0.1:{port}\", {i})!,\n"),
        }).collect();
        let names = (0..arms).map(|i| format!("r{i}")).collect::<Vec<_>>().join(", ");
        format!("  let ({names}) = fan {{\n{calls}  }}\n  println(\"${{r0}} ${{r{}}}\")", arms - 1)
    }, "5 /b/a19\n");
}

const NAPS: &str = r#"import env

effect fn slow(n: Int) -> Result[Int, String] = {
  env.sleep_ms(150)
  env.sleep_ms(50 * (n % 4))
  println("slow ${n}")
  env.sleep_ms(-5)
  if n == 3 then err("three") else ok(n)
}

effect fn first() -> Result[Int, String] = {
  env.sleep_ms(150)
  println("a")
  ok(1)
}

effect fn second() -> Result[String, String] = {
  println("b")
  env.sleep_ms(150)
  ok("two")
}

effect fn main() -> Unit = {
  println("${fan.settle(list.range(0, 40), (n) => slow(n))}")
  let (a, b, c) = fan { first()!, second()!, 1.0 + 2.5 }
  println("${a} ${b} ${c}")
}
"#;

#[test]
fn sleeping_elements_sleep_together_and_print_in_order() {
    let native = run(NAPS, None, &[]);
    let _ = run(NAPS, Some("wasm"), &[]);
    let started = std::time::Instant::now();
    let overlapped = run(NAPS, Some("wasm"), &[]);
    let took = started.elapsed();
    assert_eq!((&overlapped.0, overlapped.2), (&native.0, native.2), "{}", overlapped.1);
    assert!(overlapped.0.contains("slow 39\n[ok(0), ok(1), ok(2), err(\"three\")") && overlapped.0.ends_with("a\nb\n1 two 3.5\n"), "{}", overlapped.0);
    assert!(took < std::time::Duration::from_secs(5), "40 sleeps of 150 ms took {took:?}: they ran one after another");
}

const READS_AFTER: &str = r#"import env
import fs
import http

effect fn page(n: Int) -> Result[Int, String] = {
  let body = http.get("http://127.0.0.1:PORT/${n}")!
  let text = fs.read_text("main.almd")!
  let again = http.get("http://127.0.0.1:PORT/${string.len(text) - string.len(text)}${n}")!
  env.sleep_ms(n % 3)
  ok(string.len(body) + string.len(again))
}

effect fn main() -> Unit = println("${fan.settle(list.range(0, 4), (n) => page(n))}")
"#;

#[test]
fn a_function_that_reads_a_file_between_its_waits_is_accepted() {
    let source = READS_AFTER.replace("PORT", &echo().to_string());
    agree(|target, env| run(&source, target, env), "[ok(5), ok(5), ok(5), ok(5)]");
}

const WRITES_FIRST: &str = r#"import env
import fs
import http

effect fn main() -> Unit = {
  let (a, b) = fan {
    { env.sleep_ms(100)
      fs.write_text("seen.txt", "x")!
      1 },
    http.get("http://127.0.0.1:PORT/")!,
  }
  println("${a} ${b}")
}
"#;

#[test]
fn a_fan_that_writes_a_file_sends_its_requests_in_order() {
    let dir = tempfile::tempdir().expect("scratch");
    let seen = dir.path().join("seen.txt");
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let peer = std::thread::spawn(move || {
        let mut s = listener.accept().expect("accept").0;
        read_path(&mut s);
        answer(&mut s, if seen.exists() { "after the write" } else { "before the write" });
    });
    std::fs::write(dir.path().join("main.almd"), WRITES_FIRST.replace("PORT", &port.to_string())).expect("source");
    let (out, err, code) = run_in(dir.path(), "main.almd", Some("wasm"), &[]);
    assert_eq!((out.as_str(), code), ("1 after the write\n", Some(0)), "{err}");
    peer.join().expect("peer");
}

const TALKS: &str = r#"effect fn pages(base: String, i: Int) -> Result[String, String] = {
  var last = "${i}"
  var seen = 0
  for round in ["a", "b"] {
    let page = http.get("${base}/${round}${last}")!
    seen = seen + 1
    last = page
    var sum = 0
    for k in 0..<seen { sum = sum + k }
    if sum > 5 then println("never") else ()
  }
  ok(last)
}
"#;

#[test]
fn a_loop_of_requests_overlaps_every_turn() {
    finishes_only_if_both_rounds_overlap_with(PEERS, TALKS, |port| format!(
        "  let xs = fan.map(list.range(0, {PEERS}), (i) => {{\n    println(\"${{i}} starts\")\n    let last = pages(\"http://127.0.0.1:{port}\", i)!\n    println(\"${{i}} ends\")\n    ok(last)\n  }})!\n  println(\"${{list.last(xs) ?? \"\"}}\")"),
        &((0..PEERS).map(|i| format!("{i} starts\n{i} ends\n")).collect::<String>() + "/b/a39\n"));
}

const FLOWS: &str = r#"import env
import http

type Kind = | Even(Int) | Odd { n: Int, tag: String } | Zero

fn kind(n: Int) -> Kind = if n == 0 then Zero else if n % 2 == 0 then Even(n) else Odd { n: n, tag: "o${n}" }

effect fn ask(base: String, n: Int) -> Result[String, String] = {
  var got: List[String] = []
  var total = 0
  for k in 1...4 {
    let b = http.get("${base}/${n}${k}")!
    if k > n then break else ()
    if k == 2 then continue else ()
    println("${n}.${k} ${b}")
    got = got + [b]
    total = total + string.len(b) * k
  }
  let size = if n > 1 then {
    println("big ${n}")
    http.get("${base}/b${total}")!
  } else "small"
  match kind(n) {
    Even(k) => { total = total + string.len(http.get("${base}/m${k}")!) },
    Odd { n: m, tag } => {
      println("${tag} ${m}")
      total = -total
    },
    Zero => (),
  }
  var next = "/w"
  while string.len(next) < 4 {
    let hop = http.get("${base}${next}${n}")!
    env.sleep_ms(n * 3)
    eprintln("${n} at ${hop}")
    next = hop
  }
  guard n != 3 else err("three ${total}")
  println("${n} ends")
  ok("${got} ${size} ${total} ${next}")
}

effect fn main() -> Unit = {
  let base = "http://127.0.0.1:PORT"
  println("${fan.settle([0, 1, 2, 3, 4], (n) => ask(base, n))}")
  let down: Result[List[String], String] = fan.map([4, 2, 1, 0], (n) => ask(base, n))
  println(match down { ok(x) => "ok ${list.len(x)}", err(e) => "err ${e}" })
  let (a, b, c) = fan { ask(base, 1)!, string.len(ask(base, 4)!), ask(base, 2) }
  println("${a} ${b} ${c}")
}
"#;

#[test]
fn loops_branches_and_prints_between_waits_answer_as_the_sequential_run_does() {
    let source = FLOWS.replace("PORT", &uneven().to_string());
    let sequential = run(&source, Some("wasm"), &[("ALMIDE_FAN_SEQUENTIAL", "1")]);
    let overlapped = run(&source, Some("wasm"), &[]);
    assert_eq!(sequential.2, Some(0), "{}", sequential.1);
    assert_eq!(overlapped, sequential);
    assert!(sequential.0.contains("err(\"three ") && sequential.0.contains("ok 4\n") && sequential.1.contains("4 at /w4"), "{}", sequential.0);
}

fn uneven() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    std::thread::spawn(move || {
        for s in listener.incoming() {
            std::thread::spawn(move || {
                let mut s = s.expect("accept");
                let path = read_path(&mut s);
                let spread = path.bytes().map(u64::from).sum::<u64>() * 7 % 11;
                std::thread::sleep(std::time::Duration::from_millis(spread * 5));
                answer(&mut s, &path);
            });
        }
    });
    port
}

const DEEP: &str = r#"import http

effect fn down(base: String, n: Int, seen: Int) -> Result[Int, String] = {
  let page = http.get("${base}/${n}")!
  if n == 0 then ok(seen) else down(base, n - 1, seen + string.len(page))
}

effect fn sum(base: String, n: Int) -> Result[Int, String] = {
  let page = http.get("${base}/${n}")!
  if n == 0 then ok(0) else {
    let below = sum(base, n - 1)!
    ok(below + string.len(page))
  }
}

effect fn main() -> Unit = {
  let base = "http://127.0.0.1:PORT"
  println("${fan.settle([0, 1], (k) => down(base, 1500 + k, 0))} ${fan.settle([0, 1], (k) => sum(base, 1500 + k))}")
}
"#;

#[test]
fn a_deep_recursion_of_requests_grows_no_stack() {
    let (out, err, code) = run(&DEEP.replace("PORT", &echo().to_string()), Some("wasm"), &[]);
    assert_eq!((out.as_str(), code), ("[ok(6393), ok(6398)] [ok(6393), ok(6398)]\n", Some(0)), "{err}");
}

const BESIDE_A_FULL_RESPONSE: &str = r#"import http

effect fn main() -> Unit = {
  let whole = http.get_response("http://127.0.0.1:PORT/whole")!
  let xs = fan.map([1, 2, 3], (n) => http.get("http://127.0.0.1:PORT/${n}"))!
  println("${http.status(whole)} ${xs}")
}
"#;

#[test]
fn a_fan_beside_a_full_response_still_runs() {
    let source = BESIDE_A_FULL_RESPONSE.replace("PORT", &echo().to_string());
    agree(|target, env| run(&source, target, env), "200 [\"/1\", \"/2\", \"/3\"]");
}

const CLIENT: &str = r#"import http

pub effect fn fetch(url: String, tag: String) -> Result[String, String] = {
  let body = http.request("GET", "${url}?t=${tag}", "", [("x-tag", tag)])!
  println("client ${body}")
  ok(body + "!")
}
"#;

const THROUGH: &str = r#"import http
import self.client

type Page = { url: String, size: Int }

effect fn page(u: String) -> Result[Page, String] = {
  let body = http.get(u)!
  println("page ${body}")
  if string.ends_with(body, "3") then err("no ${body}") else ok(Page { url: u, size: string.len(body) })
}

effect fn named(n: Int) -> Result[Page, String] = page("http://127.0.0.1:PORT/n${n}")

effect fn main() -> Unit = {
  let us = list.map(list.range(0, 5), (i) => "http://127.0.0.1:PORT/${i}")
  let a = fan.settle(us, (u) => page(u))
  let b = fan.settle([0, 1, 3], named)
  let c = fan.map(us, (u) => client.fetch(u, "t"))!
  let (d, e) = fan { page("http://127.0.0.1:PORT/x")!, client.fetch("http://127.0.0.1:PORT/y", "q")! }
  println("${list.map(a, (p) => match p { ok(x) => x.size, err(_) => -1 })} ${list.map(b, (p) => match p { ok(x) => x.url, err(m) => m })}")
  println("${c} ${d.size} ${e}")
  println(page("http://127.0.0.1:PORT/alone")!.url)
}
"#;

#[test]
fn a_request_behind_the_programs_own_functions_answers_alike() {
    let port = echo();
    let dir = tempfile::tempdir().expect("scratch");
    std::fs::create_dir(dir.path().join("src")).expect("src");
    std::fs::write(dir.path().join("almide.toml"), "[package]\nname = \"viafn\"\nversion = \"0.1.0\"\n").expect("manifest");
    std::fs::write(dir.path().join("src/client.almd"), CLIENT).expect("client");
    std::fs::write(dir.path().join("src/main.almd"), THROUGH.replace("PORT", &port.to_string())).expect("main");
    agree(|target, env| run_in(dir.path(), "src/main.almd", target, env), "no /n3");
}

#[test]
fn a_request_behind_two_functions_overlaps() {
    finishes_only_if_every_request_overlaps_with(PEERS, HELPERS, |port| format!(
        "  let xs = fan.map(list.range(0, {PEERS}), (i) => outer({port}, i))!\n  println(xs[{}])", PEERS - 1));
}

const HELPERS: &str = r#"effect fn inner(url: String) -> Result[String, String] = {
  let body = http.get(url)!
  ok(body)
}

effect fn outer(port: Int, i: Int) -> Result[String, String] = inner("http://127.0.0.1:${port}/${i}")
"#;

const EARLY: &str = r#"import env
import fs

effect fn title(path: String) -> Result[String, String] = {
  let text = fs.read_text(path)!
  var words = 0
  for line in string.lines(text) { words = words + list.len(string.split(line, " ")) }
  if words > 0 then ok("t") else err("empty")
}

effect fn reads(base: String, i: Int) -> Result[String, String] = {
  let tag = title("main.almd")!
  let first = http.get("${base}/a${i}")!
  let again = if fs.exists("main.almd") then title("main.almd")! else "no"
  let second = http.get("${base}/b${first}${tag}${again}${env.get("NO_SUCH_NAME") ?? ""}")!
  ok(second)
}

effect fn indexed(urls: List[String], base: String, i: Int) -> Result[String, String] = {
  let first = http.get(urls[i])!
  let part = 80 / (i + 1)
  let second = http.get(urls[i] + "/${part}")!
  ok(string.replace(second, urls[i], base) + first)
}

effect fn listed(base: String, i: Int) -> Result[String, String] = {
  let names = list.filter(list.map([1, 2, 3], (n) => "${n + i}"), (s) => string.len(s) > 0)
  let first = http.get("${base}/" + list.join(names, "-"))!
  let second = http.get("${base}/" + string.reverse(first))!
  ok(second)
}

effect fn paired[T](x: T, base: String, i: Int) -> Result[(T, String), String] = {
  let first = http.get("${base}/a${i}")!
  let second = http.get("${base}/b${first}")!
  ok((x, second))
}
"#;

#[test]
fn work_that_cannot_abort_before_or_between_the_waits_does_not_hold_them() {
    let urls = |port: u16| format!("  let base = \"http://127.0.0.1:{port}\"\n  let ns = list.range(0, {PEERS})\n  let urls = list.map(ns, (n) => \"${{base}}/u${{n}}\")\n");
    for (body, expected) in [
        ("println(fan.map(ns, (i) => reads(base, i))![39])", "/b/a39tt\n"),
        ("println(\"${list.len(urls)} \" + fan.map(ns, (i) => indexed(urls, base, i))![39])", "40 /u39/2/u39\n"),
        ("println(\"${list.len(urls)} \" + fan.map(ns, (i) => listed(base, i))![39])", "40 /24-14-04/\n"),
        ("let xs = fan.map(ns, (i) => paired(i, base, i))!\n  println(\"${xs[39].0 + list.len(urls)} ${xs[39].1}\")", "79 /b/a39\n"),
        ("let xs = fan.map(ns, (i) => paired(\"s\", base, i))!\n  println(\"${xs[39].0} ${list.len(urls)} ${xs[39].1}\")", "s 40 /b/a39\n"),
    ] {
        finishes_only_if_both_rounds_overlap_with(PEERS, EARLY, |port| format!("{}  {body}", urls(port)), expected);
    }
}

const ABORTS_LATE: &str = r#"import http

effect fn nth(urls: List[String], i: Int, by: Int) -> Result[String, String] = {
  println("start ${i}")
  let first = http.get(urls[i])!
  let part = 80 / by
  let second = http.get(urls[i] + "/${part}")!
  println("end ${i}")
  ok(first + second)
}

effect fn main() -> Unit = {
  let urls = list.map([0, 1, 2], (n) => "http://127.0.0.1:PORT/${n}")
  println("${fan.settle([(0, 1), (1, -1), (2, 4)], ((i, by)) => nth(urls, i, by))}")
  println("${fan.settle(AT, ((i, by)) => nth(urls, i, by))}")
  println("not reached")
}
"#;

#[test]
fn an_abort_the_test_foresees_comes_in_its_elements_turn() {
    for (at, why) in [("[(0, 1), (1, 1), (7, 1), (2, 1)]", "index out of bounds"), ("[(2, 1), (0, 0), (1, 1)]", "division by zero"), ("[(1, 1), (-1, 1), (9, 1)]", "index out of bounds")] {
        let source = ABORTS_LATE.replace("PORT", &uneven().to_string()).replace("AT", at);
        let sequential = run(&source, Some("wasm"), &[("ALMIDE_FAN_SEQUENTIAL", "1")]);
        let overlapped = run(&source, Some("wasm"), &[]);
        assert_ne!(sequential.2, Some(0), "{}", sequential.0);
        assert!(sequential.1.contains(why), "{}", sequential.1);
        assert_eq!(overlapped, sequential, "{at}");
    }
}
