use std::process::Command;

struct Built {
    _dir: tempfile::TempDir,
    bin: std::path::PathBuf,
}

fn build(source: &str) -> Built {
    build_with(source, &[])
}

fn build_standard(source: &str) -> Built {
    build_with(source, &["--no-verified"])
}

fn build_with(source: &str, args: &[&str]) -> Built {
    let dir = tempfile::tempdir().expect("scratch");
    let file = dir.path().join("main.almd");
    std::fs::write(&file, source).expect("source");
    let bin = dir.path().join("main.bin");
    let out = Command::new(env!("CARGO_BIN_EXE_almide")).arg("build").arg(&file).arg("-o").arg(&bin).args(args)
        .env("ALMIDE_NO_VERIFIED_OK", "1").output().expect("almide");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    Built { _dir: dir, bin }
}

impl Built {
    fn run(&self, env: &[(&str, &str)]) -> (String, String, Option<i32>) {
        let out = Command::new(&self.bin).current_dir(self._dir.path()).envs(env.iter().copied()).output().expect("run");
        let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
        (text(&out.stdout), text(&out.stderr), out.status.code())
    }

    fn agrees_with_sequential(&self) -> (String, String, Option<i32>) {
        let sequential = self.run(&[("ALMIDE_FAN_SEQUENTIAL", "1")]);
        for threads in ["1", "2", "64"] {
            assert_eq!(self.run(&[("ALMIDE_FAN_THREADS", threads)]), sequential, "ALMIDE_FAN_THREADS={threads}");
        }
        assert_eq!(self.run(&[]), sequential);
        sequential
    }
}

const PEERS: usize = 40;

fn finishes_only_if_every_request_overlaps(body: impl Fn(u16) -> String) {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let program = build(&format!("import http\n\neffect fn main() -> Unit = {{\n{}\n}}\n", body(port)));
    let peer = std::thread::spawn(move || {
        let mut open: Vec<_> = (0..PEERS).map(|_| listener.accept().expect("accept").0).collect();
        for s in &mut open {
            let mut buf = [0u8; 4096];
            let mut seen = Vec::new();
            while !seen.windows(4).any(|w| w == b"\r\n\r\n") {
                let k = s.read(&mut buf).expect("request");
                assert!(k > 0, "the request ended early");
                seen.extend_from_slice(&buf[..k]);
            }
            s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok").expect("answer");
        }
    });
    let (out, err, code) = program.run(&[("ALMIDE_HTTP_TIMEOUT_SECS", "20")]);
    assert_eq!((out.as_str(), code), ("ok\n", Some(0)), "{err}");
    peer.join().expect("peer");
}

fn arms(port: u16) -> String {
    (0..PEERS).map(|i| format!("    http.get(\"http://127.0.0.1:{port}/{i}\"),\n")).collect()
}

fn names() -> String {
    (0..PEERS).map(|i| format!("r{i}")).collect::<Vec<_>>().join(", ")
}

#[test]
fn a_map_has_more_elements_in_flight_than_cores() {
    finishes_only_if_every_request_overlaps(|port| format!(
        "  let xs = fan.map(list.range(0, {PEERS}), (i) => http.get(\"http://127.0.0.1:{port}/${{i}}\"))!\n  println(xs[{}])", PEERS - 1));
}

#[test]
fn a_settle_over_a_list_has_more_elements_in_flight_than_cores() {
    finishes_only_if_every_request_overlaps(|port| format!(
        "  let xs = fan.settle(list.range(0, {PEERS}), (i) => http.get(\"http://127.0.0.1:{port}/${{i}}\"))\n  println(xs[{}] ?? \"lost\")", PEERS - 1));
}

#[test]
fn a_settle_block_has_more_arms_in_flight_than_cores() {
    finishes_only_if_every_request_overlaps(|port| format!(
        "  let ({}) = fan.settle {{\n{}  }}\n  println(if [{}] |> list.all((r) => (r ?? \"\") == \"ok\") then \"ok\" else \"lost\")", names(), arms(port), names()));
}

#[test]
fn a_fan_block_has_more_arms_in_flight_than_cores() {
    finishes_only_if_every_request_overlaps(|port| format!(
        "  let ({}) = fan {{\n{}  }}\n  println(if [{}] |> list.all((r) => r == \"ok\") then \"ok\" else \"lost\")", names(), arms(port).replace("\"),", "\")!,"), names()));
}

#[test]
fn output_and_the_first_error_follow_list_order() {
    let program = build(
        r#"import env

effect fn job(n: Int) -> Result[Int, String] = {
  println("in ${n}")
  env.sleep_ms(60 - n * 10)
  eprintln("err ${n}")
  println("out ${n}")
  if n == 2 or n == 4 then err("bad ${n}") else ok(n)
}

effect fn main() -> Unit = {
  let r: Result[List[Int], String] = fan.map(list.range(0, 6), (n) => job(n))
  match r {
    ok(v) => println("ok ${v}"),
    err(e) => println("first ${e}"),
  }
}
"#,
    );
    let (out, _, code) = program.agrees_with_sequential();
    let want: String = (0..6).map(|n| format!("in {n}\nout {n}\n")).collect();
    assert_eq!((out, code), (want + "first bad 2\n", Some(0)));
}

#[test]
fn the_lowest_index_trap_ends_the_program() {
    let program = build(
        r#"import env

effect fn job(n: Int) -> Int = {
  println("start ${n}")
  env.sleep_ms(if n == 1 then 80 else 5)
  println("end ${100 / (n - 1)}")
  n
}

effect fn main() -> Unit = {
  let xs = fan.map([0, 1, 2, 1], (n) => job(n))!
  println("${xs}")
}
"#,
    );
    let (out, err, code) = program.agrees_with_sequential();
    assert_eq!((out.as_str(), code), ("start 0\nend -100\nstart 1\n", Some(1)));
    assert_eq!(err, "Error: division by zero\n");
}

#[test]
fn a_callback_that_writes_a_file_keeps_list_order() {
    let program = build(
        r#"import env
import fs

effect fn step(n: Int) -> Result[String, String] = {
  let before = fs.read_text("state.txt") ?? "-"
  env.sleep_ms(20 - n * 5)
  fs.write_text("state.txt", "${n}")!
  ok("${before}>${n}")
}

effect fn main() -> Unit = {
  fs.write_text("state.txt", "s")!
  println(list.join(fan.map(list.range(0, 4), (n) => step(n))!, " "))
}
"#,
    );
    assert_eq!(program.agrees_with_sequential().0, "s>0 0>1 1>2 2>3\n");
}

#[test]
fn a_nested_map_finishes_when_the_in_flight_bound_is_reached() {
    let program = build(
        r#"import env

effect fn nap(n: Int) -> Int = {
  env.sleep_ms(1)
  n
}

effect fn outer(n: Int) -> Int = {
  let ys = fan.map(list.range(0, 20), (y) => nap(y + n))!
  list.sum(ys)
}

effect fn main() -> Unit = {
  let ys = fan.map(list.range(0, 100), (n) => outer(n))!
  println("${list.sum(ys)}")
}
"#,
    );
    let (out, err, code) = program.run(&[]);
    assert_eq!((out.as_str(), code), ("118000\n", Some(0)), "{err}");
}

const SETTLES: &str = r#"import fs
import env

type Shape = | Dot(Int) | Named(String)

effect fn nap(n: Int) -> Result[Int, String] = {
  env.sleep_ms(200)
  if n == 99 then err("bad") else ok(n)
}
effect fn plain(n: Int) -> Int = {
  env.sleep_ms(200)
  n
}
effect fn blob(n: Int) -> Result[Bytes, String] = {
  env.sleep_ms(200)
  ok(bytes.from_list([n, n]))
}
effect fn shape(n: Int) -> Result[Shape, String] = {
  env.sleep_ms(200)
  ok(Dot(n))
}


type Tree = | Leaf(String) | Node(List[Tree])

effect fn grow(t: Tree, n: Int) -> Result[Tree, String] = {
  env.sleep_ms(60 - n * 10)
  println("grow ${n}")
  if n == 4 then err("no ${n}") else ok(Node([t, Leaf("n${n}")]))
}

effect fn save(n: Int) -> Result[Int, String] = {
  env.sleep_ms(20 - n * 5)
  fs.write_text("order.txt", "${n}")!
  println("save ${n}")
  ok(n)
}

fn show(r: Result[Tree, String]) -> String = match r {
  ok(Node(xs)) => "node ${list.len(xs)}",
  ok(Leaf(s)) => "leaf ${s}",
  err(e) => "err ${e}",
}

effect fn main() -> Unit = {
  let word = "w" + int.to_string(string.len("abc"))
  let t = Node([Leaf(word), Leaf("b")])
  let rs = fan.settle(list.range(0, 6), (n) => grow(t, n))
  println(list.join(list.map(rs, (r) => show(r)), ","))
  let (a, b, c) = fan.settle { grow(t, 1), grow(Leaf(word), 4), plain(3) }
  println("${show(a)} ${show(b)} ${c} ${word}")
  let (x, y, z) = fan.settle { save(1), save(2), save(3) }
  println("${x} ${y} ${z} ${fs.read_text("order.txt")!}")
  let ss = fan.settle([1, 2, 3], (n) => save(n)!)
  println("${ss} ${fs.read_text("order.txt")!}")
  let inner = fan.settle([1, 2], (n) => {
    let (p, q) = fan.settle { nap(n), nap(99) }
    ok("${p}${q}")
  })
  println("${inner}")
  match t { Node(xs) => println("${list.len(xs)}"), Leaf(s) => println(s) }
  let bs = fan.map([1, 2, 3], (n) => blob(n))!
  println("${list.map(bs, (b) => bytes.len(b))}")
}
"#;

#[test]
fn a_settle_answers_as_its_sequential_run_and_wasm_do() {
    let program = build(SETTLES);
    let (out, _, code) = program.agrees_with_sequential();
    assert_eq!(code, Some(0));
    let wasm = Command::new(env!("CARGO_BIN_EXE_almide")).args(["run", "main.almd", "--target", "wasm"])
        .current_dir(program._dir.path()).output().expect("wasm run");
    assert_eq!(String::from_utf8_lossy(&wasm.stdout), out, "{}", String::from_utf8_lossy(&wasm.stderr));
}

const BANGS: &str = r#"import env
effect fn slow(n: Int) -> Result[Int, String] = {
  env.sleep_ms(1)
  if n == 9 then err("nine") else ok(n)
}
fn pure_one(n: Int) -> Result[Int, String] = if n == 9 then err("nine") else ok(n)
effect fn main() -> Unit = {
  let a = fan.map([1, 2], (n) => slow(n)!)!
  let b = fan.map([1, 2], (n) => pure_one(n)!)!
  let c = fan.map([1, 2], (n) => ok(slow(n)! + 1))!
  let d = fan.settle([1, 9], (n) => slow(n)!)
  println("${a} ${b} ${c} ${d}")
}

"#;

const BYTES_ARMS: &str = r#"import env

effect fn blob(n: Int) -> Result[Bytes, String] = {
  env.sleep_ms(1)
  ok(bytes.from_list([n, n]))
}

effect fn main() -> Unit = {
  let (a, b) = fan { blob(1)!, blob(2)! }
  let (c, d) = fan.settle { blob(3), blob(4) }
  println("${bytes.len(a) + bytes.len(b)} ${bytes.len(c!) + bytes.len(d!)}")
}
"#;

#[test]
fn the_standard_native_route_answers_as_the_verified_one_does() {
    for source in [SETTLES, BANGS, BYTES_ARMS] {
        let verified = build(source).agrees_with_sequential();
        assert_eq!(verified.2, Some(0), "{}", verified.1);
        assert_eq!(build_standard(source).agrees_with_sequential(), verified);
    }
}
