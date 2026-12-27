use std::process::Command;

const WAITS: &str = r#"import env
effect fn slow(n: Int) -> Result[Int, String] = {
  env.sleep_ms(if n > 2 then 5000 else 1)
  ok(n)
}
effect fn all() -> Result[Int, String] = {
  let xs = fan.map([1, 2, 3, 4], (n) => slow(n))!
  println("all are back")
  ok(list.len(xs))
}
effect fn two() -> Result[Int, String] = {
  let (a, b) = fan { slow(3)!, slow(1)! }
  println("both are back")
  ok(a + b)
}
effect fn spin() -> Int = {
  var i = 0
  while i >= 0 { i = (i + 1) % 1000003 }
  println("spun")
  i
}
effect fn bounded_in() -> Result[Int, String] = {
  let v = fan.bounded(compute.h(1)) { dig(1) } ?? 8
  println("bounded gave ${v}")
  ok(v)
}
fn dig(n: Int) -> Int = {
  var i = 0
  while i >= 0 { i = (i + n) % 1000003 }
  i
}
effect fn main() -> Unit = {
  println("${fan.timeout(duration.ms(200)) { all() } ?? -1}")
  println("${fan.timeout(duration.ms(200)) { two() } ?? -2}")
  println("${fan.timeout(duration.ms(200)) { spin()! } ?? -3}")
  println("${fan.timeout(duration.ms(200)) { bounded_in() } ?? -4}")
  println("${fan.timeout(duration.s(20)) { all() } ?? -5}")
  println("${fan.bounded(compute.ms(1)) { dig(1) } ?? -6}")
}
"#;

fn run(source: &str, args: &[&str], env: &[(&str, &str)]) -> String {
    let dir = tempfile::tempdir().expect("scratch");
    std::fs::write(dir.path().join("main.almd"), source).expect("source");
    let out = Command::new(env!("CARGO_BIN_EXE_almide")).arg("run").args(args).arg("main.almd").current_dir(dir.path())
        .envs(env.iter().copied()).output().expect("almide");
    assert!(out.status.success(), "{args:?} {env:?}\n{}\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn a_deadline_ends_every_kind_of_body_that_waits() {
    let expected = "-1\n-2\n-3\n-4\nall are back\n4\n-6\n";
    assert_eq!(run(WAITS, &[], &[("ALMIDE_FORCE_METER_CODEGEN", "1")]), expected, "native");
    assert_eq!(run(WAITS, &["--target", "wasm"], &[]), expected, "wasm");
}

const OUTSIDE: &str = r#"import http
import net
import process
import fs
import io
import datetime

effect fn port_of(l: TcpListener) -> Int = net.tcp_local_port(l) ?? 0

effect fn page(port: Int) -> Result[String, String] = {
  let p = http.get("http://127.0.0.1:${port}/")!
  println("got a page")
  ok(p)
}
effect fn sleeper() -> Result[String, String] = {
  let r: Result[ProcessStatus, String] = process.output(process.ProcessCommand { cmd: "sleep", args: ["30"] })
  println("the child ended ${result.is_ok(r)}")
  ok("ran")
}
effect fn main() -> Unit = {
  let l = net.tcp_listen("127.0.0.1", 0)!
  let port = port_of(l)!
  let at = datetime.now_ms()
  println(fan.timeout(duration.ms(200)) { page(port) } ?? "no page")
  println(fan.timeout(duration.ms(200)) { page(port) ?? "caught" } ?? "no page")
  println(fan.timeout(duration.ms(200)) { sleeper() } ?? "no child")
  println(fan.timeout(duration.ms(200)) { process.exec("sleep", ["30"]) } ?? "no exec")
  println(fan.timeout(duration.s(20)) { process.exec("echo", ["hi"]) } ?? "no exec")
  println(fan.timeout(duration.ms(200)) {
    let s = net.tcp_connect("127.0.0.1", port)!
    let b = io.read(s, 10)!
    println("read some")
    "read ${bytes.len(b)}"
  } ?? "no bytes")
  let l2 = net.tcp_listen("127.0.0.1", 0)!
  println(fan.timeout(duration.ms(200)) {
    let _ = net.tcp_accept(l2)!
    "accepted"
  } ?? "nobody came")
  println(fan.timeout(duration.ms(200)) {
    io.read_line() ?? "end of input"
  } ?? "no line")
  println(io.read_line() ?? "end of input")
  println(fan.timeout(duration.ms(100)) {
    fs.write_text("before.txt", "x")!
    let _ = page(port) ?? ""
    fs.write_text("after.txt", "x")!
    "wrote both"
  } ?? "cut between")
  println("${fs.exists("before.txt")} ${fs.exists("after.txt")}")
  let took = datetime.now_ms() - at
  println(if took < 10000 then "in time" else "late ${took}")
}
"#;

#[test]
fn a_deadline_ends_a_wait_on_the_outside() {
    use std::io::Write as _;
    let dir = tempfile::tempdir().expect("scratch");
    std::fs::write(dir.path().join("main.almd"), OUTSIDE).expect("source");
    let built = Command::new(env!("CARGO_BIN_EXE_almide")).args(["build", "main.almd", "-o", "app"]).current_dir(dir.path()).output().expect("almide");
    assert!(built.status.success(), "{}", String::from_utf8_lossy(&built.stderr));
    let mut app = Command::new(dir.path().join("app")).current_dir(dir.path())
        .stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).spawn().expect("app");
    let mut keyboard = app.stdin.take().expect("stdin");
    let typed = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(2500));
        let _ = keyboard.write_all(b"hello\n");
    });
    let out = app.wait_with_output().expect("app");
    typed.join().expect("the typist");
    assert!(out.status.success());
    let expected = "no page\nno page\nno child\nno exec\nhi\n\nno bytes\nnobody came\nno line\nhello\ncut between\ntrue false\nin time\n";
    assert_eq!(String::from_utf8_lossy(&out.stdout), expected);
}
