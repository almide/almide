use std::process::Command;

struct Built {
    _dir: tempfile::TempDir,
    bin: std::path::PathBuf,
}

fn build(source: &str) -> Built {
    let dir = tempfile::tempdir().expect("scratch");
    let file = dir.path().join("main.almd");
    std::fs::write(&file, source).expect("source");
    let bin = dir.path().join("main.bin");
    let out = Command::new(env!("CARGO_BIN_EXE_almide")).arg("build").arg(&file).arg("-o").arg(&bin).output().expect("almide");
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

#[test]
fn every_element_is_in_flight_at_once_beyond_the_core_count() {
    use std::io::{Read, Write};
    const N: usize = 40;
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let program = build(&format!(
        r#"import http

effect fn main() -> Unit = {{
  let urls = list.map(list.range(0, {N}), (i) => "http://127.0.0.1:{port}/${{i}}")
  let xs = fan.map(urls, (u) => http.get(u))!
  println("${{list.len(xs)}}")
}}
"#
    ));
    let peer = std::thread::spawn(move || {
        let mut open: Vec<_> = (0..N).map(|_| listener.accept().expect("accept").0).collect();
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
    assert_eq!((out.as_str(), code), ("40\n", Some(0)), "{err}");
    peer.join().expect("peer");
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
