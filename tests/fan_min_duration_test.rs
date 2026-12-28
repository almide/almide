use std::process::{Command, Output};

fn almide(dir: &std::path::Path, args: &[&str], env: &[(&str, &str)]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_almide")).args(args).current_dir(dir).envs(env.iter().copied())
        .stdin(std::process::Stdio::null()).output().expect("almide")
}

fn in_a_folder(source: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("scratch");
    let (imports, rest): (Vec<&str>, Vec<&str>) = source.lines().partition(|l| l.starts_with("import "));
    std::fs::write(dir.path().join("main.almd"), [imports, rest].concat().join("\n") + "\n").expect("source");
    dir
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn run(source: &str, wasm: bool, env: &[(&str, &str)]) -> String {
    let dir = in_a_folder(source);
    let args: &[&str] = if wasm { &["run", "--target", "wasm", "main.almd"] } else { &["run", "main.almd"] };
    let out = almide(dir.path(), args, env);
    assert!(out.status.success(), "{args:?} {env:?}\n{}\n{}", text(&out.stdout), text(&out.stderr));
    text(&out.stdout)
}

const STANDARD_CODEGEN: (&str, &str) = ("ALMIDE_FORCE_METER_CODEGEN", "1");

fn on_both_native_routes(source: &str, env: &[(&str, &str)]) -> String {
    let verified = run(source, false, env);
    assert_eq!(run(source, false, &[env, &[STANDARD_CODEGEN]].concat()), verified, "the standard codegen, {env:?}");
    verified
}

const WAIT: &str = r#"import env
effect fn wait(name: String, ms: Int) -> Result[String, String] = {
  println("${name} starts")
  env.sleep_ms(ms)
  println("${name} is back")
  ok(name)
}
"#;

const FASTEST: &str = r#"import fs
import datetime
effect fn writes(path: String) -> Result[String, String] = {
  fs.write_text(path, "x")!
  env.sleep_ms(20000)
  fs.write_text(path + ".late", "x")!
  ok("writes")
}
fn spin(n: Int) -> Int = {
  var x = n
  while x >= 0 { x = (x + 1) % 1000003 }
  x
}
effect fn main() -> Unit = {
  let at = datetime.now_ms()
  println(fan.min(duration.s(60)) { wait("a", 50), wait("b", 20000) } ?? "none")
  println(fan.min(duration.s(60)) { wait("a", 20000), wait("b", 50) } ?? "none")
  println(fan.min(duration.s(60)) { writes("kept.txt"), wait("c", 300) } ?? "none")
  println(fan.min(duration.s(60)) { int.to_string(spin(0)), wait("d", 50) } ?? "none")
  println(fan.min(duration.s(60), [20000, 20001, 60, 20002], (m) => wait("m${m}", m)) ?? "none")
  println(fan.min(duration.s(60)) {
    fan.min(duration.s(50)) { wait("f", 20000), wait("g", 20000) },
    fan.timeout(duration.s(50)) { wait("h", 20000) },
    wait("i", 80),
  } ?? "none")
  env.sleep_ms(50)
  println("${fs.exists("kept.txt")} ${fs.exists("kept.txt.late")}")
  println(if datetime.now_ms() - at < 15000 then "in time" else "late")
}
"#;

#[test]
fn the_fastest_arm_wins_wherever_it_is_written() {
    let expected = "a starts\na is back\na\nb starts\nb is back\nb\nc starts\nc is back\nc\nd starts\nd is back\nd\n\
                    m60 starts\nm60 is back\nm60\ni starts\ni is back\ni\ntrue false\nin time\n";
    assert_eq!(on_both_native_routes(&format!("{WAIT}{FASTEST}"), &[]), expected);
}

const LIST_INSIDE: &str = r#"import datetime
effect fn all() -> Result[String, String] = {
  let xs = fan.map([1, 2, 3], (i) => wait("e${i}", 20000))!
  ok(list.join(xs, ","))
}
effect fn main() -> Unit = {
  let at = datetime.now_ms()
  println(fan.min(duration.s(60)) { all(), wait("b", 50) } ?? "none")
  println(if datetime.now_ms() - at < 15000 then "in time" else "late")
}
"#;

#[test]
fn a_winner_ends_the_elements_of_a_fan_inside_an_arm() {
    assert_eq!(run(&format!("{WAIT}{LIST_INSIDE}"), false, &[STANDARD_CODEGEN]), "b starts\nb is back\nb\nin time\n");
}

const OUTSIDE: &str = r#"import http
import net
import process
import io
import datetime
effect fn accepts(l: TcpListener) -> Result[String, String] = {
  let _ = net.tcp_accept(l)!
  ok("accepted")
}
effect fn reads(port: Int) -> Result[String, String] = {
  let s = net.tcp_connect("127.0.0.1", port)!
  let b = io.read(s, 10)!
  ok("read ${bytes.len(b)}")
}
effect fn sleeper() -> Result[String, String] = {
  let _ = process.output(process.ProcessCommand { cmd: "sleep", args: ["30"] })!
  ok("ran")
}
effect fn handled(port: Int) -> Result[String, String] = {
  let c = http.start(http.new_request("GET", "http://127.0.0.1:${port}/", "", []), { total_ms: 60000, idle_ms: 60000 })!
  let r = http.wait(c)!
  ok(http.body(r))
}
effect fn main() -> Unit = {
  let l = net.tcp_listen("127.0.0.1", 0)!
  let port = net.tcp_local_port(l)!
  let quiet = net.tcp_listen("127.0.0.1", 0)!
  let at = datetime.now_ms()
  println(fan.min(duration.s(60)) { http.get("http://127.0.0.1:${port}/"), wait("get", 100) } ?? "none")
  println(fan.min(duration.s(60)) { reads(port), wait("read", 100) } ?? "none")
  println(fan.min(duration.s(60)) { accepts(quiet), wait("accept", 100) } ?? "none")
  println(fan.min(duration.s(60)) { sleeper(), wait("child", 100) } ?? "none")
  println(fan.min(duration.s(60)) { process.exec("sleep", ["30"]), wait("exec", 100) } ?? "none")
  println(fan.min(duration.s(60)) { handled(port), wait("handle", 100) } ?? "none")
  println(if datetime.now_ms() - at < 15000 then "in time" else "late")
}
"#;

#[test]
fn a_winner_ends_every_kind_of_wait_the_losers_are_in() {
    let won = |n: &str| format!("{n} starts\n{n} is back\n{n}\n");
    let expected: String = ["get", "read", "accept", "child", "exec", "handle"].map(won).concat() + "in time\n";
    assert_eq!(run(&format!("{WAIT}{OUTSIDE}"), false, &[STANDARD_CODEGEN]), expected);
}

const TYPED: &str = r#"import io
effect fn main() -> Unit = {
  println("ready")
  println(fan.min(duration.s(60)) { ok(io.read_line() ?? "end"), wait("sleep", 200) } ?? "none")
  println(io.read_line() ?? "end")
}
"#;

#[test]
fn a_line_a_loser_was_reading_is_not_lost() {
    use std::io::{BufRead as _, Read as _, Write as _};
    let dir = in_a_folder(&format!("{WAIT}{TYPED}"));
    let built = almide(dir.path(), &["build", "main.almd", "-o", "app"], &[]);
    assert!(built.status.success(), "{}", text(&built.stderr));
    let mut app = Command::new(dir.path().join("app")).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).spawn().expect("app");
    let mut keyboard = app.stdin.take().expect("stdin");
    let mut shown = std::io::BufReader::new(app.stdout.take().expect("stdout"));
    let mut ready = String::new();
    shown.read_line(&mut ready).expect("the first line");
    keyboard.write_all(b"hel").expect("typed");
    std::thread::sleep(std::time::Duration::from_millis(2000));
    keyboard.write_all(b"lo\n").expect("typed");
    drop(keyboard);
    let mut rest = String::new();
    shown.read_to_string(&mut rest).expect("the rest");
    assert!(app.wait().expect("app").success());
    assert_eq!(ready + &rest, "ready\nsleep starts\nsleep is back\nsleep\nhello\n");
}

const SHARED: &str = r#"
effect fn main() -> Unit = {
  println(fan.min(duration.ms(2000)) {
    { let _ = wait("a", 1200)!
      err("a is down") },
    wait("b", 1200),
  } ?? "none")
}
"#;

#[test]
fn arms_tried_in_order_share_one_deadline() {
    let source = format!("{WAIT}{SHARED}");
    assert_eq!(on_both_native_routes(&source, &[]), "b starts\nb is back\nb\n", "at once");
    assert_eq!(on_both_native_routes(&source, &[("ALMIDE_FAN_SEQUENTIAL", "1")]), "none\n", "in order");
    assert_eq!(run(&source, true, &[]), "none\n", "wasm, in order");
}

const REPLAYED: &str = r#"
effect fn main() -> Unit = {
  println(fan.min(duration.s(60)) { wait("a", 1), wait("b", 300), wait("c", 600) } ?? "none")
}
"#;

#[test]
fn a_recorded_winner_wins_again_on_every_route() {
    let source = format!("{WAIT}{REPLAYED}");
    let dir = in_a_folder(&source);
    for args in [&["run", "main.almd"][..], &["run", "main.almd", "--target", "wasm"]] {
        let out = almide(dir.path(), args, &[("ALMIDE_OMEGA_RECORD", "1")]);
        if args.len() == 2 {
            assert!(text(&out.stderr).ends_with("\n__ALMD_OMEGA 0\n"), "{}", text(&out.stderr));
        }
        assert_eq!(text(&out.stdout), "a starts\na is back\na\n");
    }
    for (omega, winner) in [("0", "a"), ("1", "b"), ("2", "c")] {
        let expected = format!("{winner} starts\n{winner} is back\n{winner}\n");
        assert_eq!(on_both_native_routes(&source, &[("ALMIDE_OMEGA", omega)]), expected, "{omega}");
        assert_eq!(run(&source, true, &[("ALMIDE_OMEGA", omega)]), expected, "wasm, {omega}");
    }
    for wasm in [false, true] {
        assert_eq!(run(&source, wasm, &[("ALMIDE_OMEGA", &i64::MAX.to_string())]), "none\n", "wasm {wasm}, nobody");
    }
}

const ENDS: &str = r#"import process
fn at(xs: List[Int], i: Int) -> Int = xs[i]
effect fn traps(ms: Int) -> Result[String, String] = {
  println("trap starts")
  env.sleep_ms(ms)
  ok("${at([1], 5)}")
}
effect fn leaves(ms: Int) -> Result[String, String] = {
  println("exit starts")
  env.sleep_ms(ms)
  process.exit(7)
}
"#;

#[test]
fn an_arm_that_ends_the_program_first_ends_it() {
    for (arm, code, shown, said) in [("traps(1)", 1, "before\ntrap starts\n", "Error: index out of bounds\n"), ("leaves(1)", 7, "before\nexit starts\n", "")] {
        let main = format!("effect fn main() -> Unit = {{\n  println(\"before\")\n  println(fan.min(duration.s(60)) {{ {arm}, wait(\"b\", 20000) }} ?? \"none\")\n}}\n");
        let dir = in_a_folder(&format!("{WAIT}{ENDS}{main}"));
        for args in [&["run", "main.almd"][..], &["run", "--target", "wasm", "main.almd"]] {
            let out = almide(dir.path(), args, &[]);
            assert_eq!((out.status.code(), text(&out.stdout).as_str(), text(&out.stderr).as_str()), (Some(code), shown, said), "{args:?} {arm}");
        }
    }
}

#[test]
fn an_arm_that_would_end_the_program_after_the_winner_does_not() {
    let main = "effect fn main() -> Unit = {\n  println(fan.min(duration.s(60)) { traps(3000), leaves(3000), wait(\"b\", 50) } ?? \"none\")\n}\n";
    assert_eq!(on_both_native_routes(&format!("{WAIT}{ENDS}{main}"), &[]), "b starts\nb is back\nb\n");
}

const ABORTS_IN_A_LIST: &str = r#"
effect fn main() -> Unit = {
  println(fan.min(duration.s(60)) {
    { let xs = fan.map([0, 1, 2, 3], (i) => { env.sleep_ms(200)
        ok("${at([1], i + 5)}") })!
      ok(list.join(xs, ",")) },
    { env.sleep_ms(200)
      ok("b") },
  } ?? "none")
}
"#;

#[test]
fn elements_that_abort_as_another_arm_wins_never_hang() {
    let dir = in_a_folder(&format!("{WAIT}{ENDS}{ABORTS_IN_A_LIST}"));
    let built = almide(dir.path(), &["build", "main.almd", "-o", "app"], &[STANDARD_CODEGEN]);
    assert!(built.status.success(), "{}", text(&built.stderr));
    for _ in 0..20 {
        let out = Command::new(dir.path().join("app")).output().expect("app");
        let said = (out.status.code(), text(&out.stdout), text(&out.stderr));
        let won = (Some(0), "b\n".to_string(), String::new());
        let ended = (Some(1), String::new(), "Error: index out of bounds\n".to_string());
        assert!(said == won || said == ended, "{said:?}");
    }
}

#[test]
fn an_arm_may_do_io_only_on_the_real_clock() {
    let main = |clock: &str| format!("{WAIT}effect fn main() -> Unit = println(fan.min({clock}) {{ wait(\"a\", 1), wait(\"b\", 1) }} ?? \"none\")\n");
    let dir = in_a_folder(&main("compute.ms(5)"));
    let out = almide(dir.path(), &["check", "main.almd"], &[]);
    let said = text(&out.stdout) + &text(&out.stderr);
    assert!(!out.status.success() && said.contains("error[E006]") && said.contains("give it duration.ms(...)"), "{said}");
    let dir = in_a_folder(&main("duration.s(5)"));
    let out = almide(dir.path(), &["check", "main.almd"], &[]);
    let said = text(&out.stdout) + &text(&out.stderr);
    assert!(out.status.success() && !said.contains("E143"), "{said}");
}

#[test]
fn an_arm_that_holds_a_function_value_is_noted_and_still_answers() {
    let main = "effect fn pick(f: effect (Int) -> String) -> Result[String, String] =\n  fan.min(duration.s(60)) { f(1), wait(\"b\", 1) }\neffect fn main() -> Unit = println(pick((n) => wait(\"f${n}\", n)) ?? \"none\")\n";
    let dir = in_a_folder(&format!("{WAIT}{main}"));
    let out = almide(dir.path(), &["check", "main.almd"], &[]);
    let said = text(&out.stdout) + &text(&out.stderr);
    assert!(out.status.success() && said.contains("E143"), "{said}");
    for wasm in [false, true] {
        assert_eq!(run(&format!("{WAIT}{main}"), wasm, &[STANDARD_CODEGEN]), "f1 starts\nf1 is back\nf1\n", "wasm {wasm}");
    }
}

#[test]
fn a_server_inside_an_arm_is_refused() {
    let dir = in_a_folder("import http\neffect fn main() -> Unit = fan.min(duration.s(5)) { http.serve(8080, (req) => http.response(200, \"hi\")) } ?? ()\n");
    let out = almide(dir.path(), &["check", "main.almd"], &[]);
    let said = text(&out.stdout) + &text(&out.stderr);
    assert!(!out.status.success() && said.contains("error[E144]: http.serve cannot run inside a fan.min region"), "{said}");
}

#[test]
fn a_stock_module_that_cannot_hold_an_arms_output_is_refused() {
    let dir = in_a_folder(&format!("{WAIT}{REPLAYED}"));
    let out = almide(dir.path(), &["build", "main.almd", "--target", "wasm"], &[]);
    assert!(!out.status.success() && text(&out.stderr).contains("error[E082]"), "{}", text(&out.stderr));
}
