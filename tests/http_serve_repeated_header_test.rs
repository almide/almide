#![cfg(unix)]
#![allow(dead_code)]

include!("http_serve_test_parts/driver.rs");

const PROGRAM: &str = r#"import env
import http

fn cookies(req: HttpRequest) -> HttpResponse = http.with_headers(
  200,
  http.path(req),
  [("Set-Cookie", "a=1; Expires=Wed, 21 Oct 2026 07:28:00 GMT"), ("X-A", "1"), ("set-cookie", "b=2")],
)

effect fn main() -> Unit = {
  let port = int.parse(list.first(env.args()) ?? "") ?? 0
  eprintln("ready")
  http.serve(port, (req) => cookies(req))!
}
"#;

#[cfg_attr(debug_assertions, ignore = "serve net is release-only (CI: release-shape job)")]
#[test]
fn every_set_cookie_of_an_answer_reaches_the_client_on_native_and_the_embedded_lane() {
    let dir = tempfile::tempdir().expect("a directory");
    let file = dir.path().join("cookies.almd");
    std::fs::write(&file, PROGRAM).expect("write");
    for wasm in [false, true] {
        let server = run_fixture(&file, wasm, &[]);
        let raw = ask(server.port, b"GET /x HTTP/1.1\r\nHost: t\r\nConnection: close\r\n\r\n");
        let answer = String::from_utf8(raw).expect("text");
        let sent: Vec<&str> = answer.split("\r\n").filter(|l| l.to_ascii_lowercase().starts_with("set-cookie:")).collect();
        assert_eq!(sent, ["Set-Cookie: a=1; Expires=Wed, 21 Oct 2026 07:28:00 GMT", "set-cookie: b=2"], "wasm={wasm}: {answer}");
        assert_eq!(server.stop().0, Some(0), "wasm={wasm}");
    }
}
