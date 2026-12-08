use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const SERVES: &str = "import http\n\neffect fn handle(req: HttpRequest) -> HttpResponse = http.response(200, \"ok\")\n\neffect fn main() -> Unit = {\n  println(\"MAIN RAN\")\n  http.serve(@PORT@, (req) => handle(req)!)!\n}\n";
const SERVES_WITH_LIMITS: &str = "import http\n\neffect fn handle(req: HttpRequest) -> HttpResponse = http.response(200, \"ok\")\n\neffect fn main() -> Unit = {\n  let limits = { ...http.serve_limits(), host: \"127.0.0.1\", max_body_bytes: 65536 }\n  http.serve_with_limits(@PORT@, (req) => handle(req)!, limits)!\n}\n";
const ONE_TEST: &str = "\ntest \"adds\" {\n  assert_eq(1 + 1, 2)\n}\n";

fn port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0").expect("bind").local_addr().expect("addr").port()
}

fn test_run(dir: &Path, args: &[&str]) -> (Option<bool>, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_almide"))
        .args(args)
        .current_dir(dir)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn almide");
    let began = Instant::now();
    loop {
        if let Some(status) = child.try_wait().expect("wait") {
            let out = child.wait_with_output().expect("output");
            return (Some(status.success()), format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)));
        }
        if began.elapsed() > Duration::from_secs(240) {
            let _ = child.kill();
            let out = child.wait_with_output().expect("output");
            return (None, format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn a_test_run_of_a_file_whose_main_serves_ends_when_its_tests_end() {
    let dir = tempfile::tempdir().expect("tempdir");
    for (what, program) in [("http.serve", SERVES), ("http.serve_with_limits", SERVES_WITH_LIMITS)] {
        for lane in [&[][..], &["--target", "wasm"][..], &["--target", "native"][..]] {
            let p = port();
            let file = dir.path().join("serves.almd");
            std::fs::write(&file, program.replace("@PORT@", &p.to_string())).expect("write");
            let mut args = vec!["test", "--allow-no-tests", "serves.almd"];
            args.extend_from_slice(lane);
            let (ended, text) = test_run(dir.path(), &args);
            assert_eq!(ended, Some(true), "{what}: `almide {}` did not end with success:\n{text}", args.join(" "));
            assert!(text.contains("0 tests in 1 file") && !text.contains("MAIN RAN"), "{what}: `almide {}`:\n{text}", args.join(" "));
            assert!(std::net::TcpListener::bind(("127.0.0.1", p)).is_ok(), "{what}: `almide {}` left port {p} listening", args.join(" "));

            std::fs::write(&file, format!("{}{ONE_TEST}", program.replace("@PORT@", &p.to_string()))).expect("write");
            let args: Vec<&str> = ["test", "serves.almd"].into_iter().chain(lane.iter().copied()).collect();
            let (ended, text) = test_run(dir.path(), &args);
            assert_eq!(ended, Some(true), "{what}: `almide {}` with a test did not end with success:\n{text}", args.join(" "));
            assert!(text.contains("1 test in 1 file"), "{what}: `almide {}` did not report its test:\n{text}", args.join(" "));
        }
    }
}
