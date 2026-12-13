//! A URL cannot carry the separator the runtime appends `[permissions.except]`
//! net with: one in the URL made the first exception unreadable, and a name
//! resolving to the excepted address was dialled.
use std::io::{Read, Write};
use std::process::Command;

#[test]
fn a_separator_in_the_url_does_not_lift_an_exception() {
    let server = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = server.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for s in server.incoming().flatten() {
            let mut s = s;
            let _ = s.read(&mut [0u8; 1024]);
            let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 7\r\nConnection: close\r\n\r\nREACHED");
        }
    });
    let run = |except: &str, target: &str| {
        let dir = tempfile::tempdir().expect("scratch");
        std::fs::create_dir_all(dir.path().join("src")).expect("mkdir");
        std::fs::write(
            dir.path().join("almide.toml"),
            format!("[package]\nname = \"t\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = [\"IO.stdout\", \"Net.fetch\"]\nnet = [\"*\"]\n{except}"),
        )
        .expect("manifest");
        std::fs::write(
            dir.path().join("src/main.almd"),
            format!(
                r#"import http

effect fn say(r: Result[HttpCall, String]) -> Unit = match r {{
  ok(c) => match http.wait(c) {{
    ok(a) => println(http.body(a)),
    err(_) => println("refused"),
  }},
  err(_) => println("refused"),
}}

effect fn main() -> Unit = {{
  for tail in ["", "\u{{1e}}", "\u{{1e}}x", "\u{{1e}}\u{{1e}}", "\u{{1f}}\u{{1e}}"] {{
    let url = "http://localhost:{port}/m${{tail}}"
    match http.get(url) {{
      ok(b) => println(b),
      err(_) => println("refused"),
    }}
    say(http.start(http.new_request("GET", url, "", []), {{ total_ms: 5000, idle_ms: 5000 }}))!
  }}
}}
"#
            ),
        )
        .expect("main");
        let out = Command::new(env!("CARGO_BIN_EXE_almide")).args(["run", "--target", target, "src/main.almd"]).current_dir(dir.path()).output().expect("run");
        (String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned())
    };
    for target in ["rust", "wasm"] {
        // The control: without the exception the plain URL is reached.
        let (open, err) = run("", target);
        assert!(open.starts_with("REACHED\nREACHED\n"), "{target}: {open}{err}");
        let (shut, err) = run("\n[permissions.except]\nnet = [\"127.0.0.1\"]\n", target);
        assert_eq!(shut, "refused\n".repeat(10), "{target}: {err}");
    }
}
