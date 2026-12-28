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
    let ir = almide::wasm_leg::lower_to_ir("main.almd", WAITS).expect("front");
    let out = almide_interp::Interpreter::new(&ir).run_main();
    assert!(matches!(out.status, almide_interp::RunStatus::Ok), "{:?}\n{}", out.status, out.stdout);
    assert_eq!(out.stdout, expected, "the interpreter");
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

const TYPED_SLOWLY: &str = r#"import io
effect fn main() -> Unit = {
  println(fan.timeout(duration.ms(300)) { io.read_line() ?? "end" } ?? "no line")
  println(io.read_line() ?? "end")
  println(fan.timeout(duration.ms(300)) { io.read_all() } ?? "no text")
  println(io.read_all())
}
"#;

fn types(dir: &std::path::Path, program: &std::path::Path, args: &[&str], keys: &'static [(u64, &'static str)]) -> String {
    use std::io::Write as _;
    let mut app = Command::new(program).args(args).current_dir(dir)
        .stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).spawn().expect("app");
    let mut keyboard = app.stdin.take().expect("stdin");
    let typed = std::thread::spawn(move || {
        for (after, text) in keys {
            std::thread::sleep(std::time::Duration::from_millis(*after));
            let _ = keyboard.write_all(text.as_bytes());
        }
    });
    let out = app.wait_with_output().expect("app");
    typed.join().expect("the typist");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn on_every_route(source: &str, keys: &'static [(u64, &'static str)], expected: &str) {
    let almide = std::path::Path::new(env!("CARGO_BIN_EXE_almide"));
    for (name, value) in [("ALMIDE_FORCE_METER_CODEGEN", "0"), ("ALMIDE_FORCE_METER_CODEGEN", "1")] {
        let dir = tempfile::tempdir().expect("scratch");
        std::fs::write(dir.path().join("main.almd"), source).expect("source");
        let built = Command::new(almide).args(["build", "main.almd", "-o", "app"]).env(name, value).current_dir(dir.path()).output().expect("almide");
        assert!(built.status.success(), "{}", String::from_utf8_lossy(&built.stderr));
        assert_eq!(types(dir.path(), &dir.path().join("app"), &[], keys), expected, "native, {name}={value}");
    }
    let dir = tempfile::tempdir().expect("scratch");
    std::fs::write(dir.path().join("main.almd"), source).expect("source");
    assert_eq!(types(dir.path(), almide, &["run", "--target", "wasm", "main.almd"], keys), expected, "wasm");
}

#[test]
fn a_deadline_ends_a_wait_on_the_outside() {
    let expected = "no page\nno page\nno child\nno exec\nhi\n\nno bytes\nnobody came\nno line\nhello\ncut between\ntrue false\nin time\n";
    on_every_route(OUTSIDE, &[(4000, "hello\n")], expected);
}

#[test]
fn a_read_the_deadline_ended_loses_no_input() {
    on_every_route(TYPED_SLOWLY, &[(100, "hel"), (2000, "lo\na\nb"), (1500, "c\n")], "no line\nhello\nno text\na\nbc\n\n");
}

const THREE_FILES: &str = r#"import fs
effect fn main() -> Unit = {
  println(fan.timeout(duration.s(20)) {
    fs.write_text("a.txt", "1")!
    println("one")
    fs.write_text("b.txt", "2")!
    println("two")
    fs.write_text("c.txt", "3")!
    "all"
  } ?? "cut")
}
"#;

#[test]
fn a_replayed_cut_falls_before_the_same_operation_on_every_route() {
    for (at, expected) in [("1", "cut\n"), ("2", "one\ncut\n"), ("3", "one\ntwo\ncut\n"), ("4", "one\ntwo\nall\n")] {
        let cut = ("ALMIDE_OMEGA", at);
        assert_eq!(run(THREE_FILES, &[], &[cut]), expected, "native, {at}");
        assert_eq!(run(THREE_FILES, &[], &[cut, ("ALMIDE_FORCE_METER_CODEGEN", "1")]), expected, "native, the standard codegen, {at}");
        assert_eq!(run(THREE_FILES, &["--target", "wasm"], &[cut]), expected, "wasm, {at}");
    }
}

const FILES: &str = r#"import fs
effect fn main() -> Unit = {
  println(fan.timeout(duration.s(20)) {
    fs.write_text("note.txt", "kept")!
    fs.read_text("note.txt")!
  } ?? "no file")
}
"#;

#[test]
fn a_stock_module_refuses_only_the_waits_it_cannot_end() {
    let dir = tempfile::tempdir().expect("scratch");
    for (name, source, ships) in [("files", FILES, true), ("typed", TYPED_SLOWLY, false), ("outside", OUTSIDE, false)] {
        std::fs::write(dir.path().join(format!("{name}.almd")), source).expect("source");
        let out = Command::new(env!("CARGO_BIN_EXE_almide")).args(["build", &format!("{name}.almd"), "--target", "wasm"]).current_dir(dir.path()).output().expect("almide");
        assert_eq!(out.status.success(), ships, "{name}: {}", String::from_utf8_lossy(&out.stderr));
    }
}

#[test]
fn a_server_inside_a_deadline_is_refused_and_a_deadline_inside_a_server_is_not() {
    let handler = r#"(req) => http.response(200, "hi")"#;
    let slow = r#"(req) => http.response(200, fan.timeout(duration.s(1)) { http.get("http://127.0.0.1:9/")! } ?? "slow")"#;
    let inside = |call: String| format!("import http\neffect fn main() -> Unit = fan.timeout(duration.s(5)) {{ {call} }} ?? ()\n");
    let cases = [
        (inside(format!("http.serve(8080, {handler})")), Some("http.serve ")),
        (inside(format!("http.serve_with_limits(8080, {handler}, http.serve_limits())")), Some("http.serve_with_limits ")),
        (inside(format!("http.serve_keep_alive(8080, {handler}, http.serve_limits(), 1000)")), Some("http.serve_keep_alive ")),
        (format!("import http\neffect fn main() -> Unit = http.serve(8080, {slow})\n"), None),
    ];
    let dir = tempfile::tempdir().expect("scratch");
    for (source, refused) in cases {
        std::fs::write(dir.path().join("main.almd"), &source).expect("source");
        let out = Command::new(env!("CARGO_BIN_EXE_almide")).args(["check", "main.almd"]).current_dir(dir.path()).output().expect("almide");
        let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        assert_eq!(out.status.success(), refused.is_none(), "{source}\n{said}");
        if let Some(name) = refused {
            assert!(said.contains(&format!("error[E144]: {name}")), "{said}");
        }
    }
}

const HANGS_UP: &str = r#"import net
import io
effect fn main() -> Unit = {
  let l = net.tcp_listen("127.0.0.1", 0)!
  let mine = net.tcp_connect("127.0.0.1", net.tcp_local_port(l)!)!
  let theirs = net.tcp_accept(l)!
  println(fan.timeout(duration.ms(100)) { "got ${bytes.len(io.read(mine, 5)!)}" } ?? "cut")
  println("their side reads ${bytes.len(io.read(theirs, 5)!)}")
  let again = net.tcp_connect("127.0.0.1", net.tcp_local_port(l)!)!
  let _ = net.tcp_accept(l)!
  println("the listener goes on")
}
"#;

#[test]
fn a_cut_read_hangs_up_and_a_cut_accept_does_not_stop_the_listener() {
    on_every_route(HANGS_UP, &[], "cut\ntheir side reads 0\nthe listener goes on\n");
}

const LEAVES: &str = r#"import process
effect fn leaves() -> Result[String, String] = {
  println("leaving")
  process.exit(7)
}
effect fn main() -> Unit = println(fan.timeout(duration.s(60)) { leaves() } ?? "cut")
"#;

#[test]
fn a_body_inside_a_deadline_may_exit_the_program() {
    let dir = tempfile::tempdir().expect("scratch");
    std::fs::write(dir.path().join("main.almd"), LEAVES).expect("source");
    for args in [&["run", "main.almd"][..], &["run", "--target", "wasm", "main.almd"]] {
        let out = Command::new(env!("CARGO_BIN_EXE_almide")).args(args).current_dir(dir.path()).output().expect("almide");
        assert_eq!((out.status.code(), String::from_utf8_lossy(&out.stdout).as_ref()), (Some(7), "leaving\n"), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
    }
}
