//! Automated LSP integration tests.
//! Spawns `almide lsp` as a subprocess, sends JSON-RPC over stdin/stdout,
//! and verifies responses.

#[path = "support/git_host.rs"]
mod git_host;

use std::io::{Read, Write, BufRead, BufReader};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;
use serde_json::{json, Value};

/// How long any single server response may take before the test fails.
/// Reads used to block UNBOUNDED on the server pipe, so a non-responding
/// server was an infinite test hang — 4h20m on the Windows leg before the
/// 6h job default would have killed it (#1008). A deadline turns any future
/// hang into a red naming the wait, in about a minute.
const RECV_DEADLINE: Duration = Duration::from_secs(60);

/// A CORRECT `file://` URI for a real path on every OS: forward slashes and
/// the third slash before a Windows drive letter. The old inline
/// `format!("file://{}", path.display())` produced `file://C:\…` on Windows —
/// an INVALID URI the server's params deserialization rejected, which is how
/// the didChange test's hover went unanswered and hung the suite for 6h per
/// run (#1008).
/// A canonicalized Windows path carries the `\\?\` verbatim prefix, which is
/// not part of the URI the server reports, so it is dropped here too.
fn file_uri(path: &Path) -> String {
    let raw = path.display().to_string();
    let s = raw.strip_prefix(r"\\?\").unwrap_or(&raw).replace('\\', "/");
    if s.starts_with('/') { format!("file://{s}") } else { format!("file:///{s}") }
}

struct LspClient {
    child: std::process::Child,
    /// Parsed server messages, delivered by the reader thread — recv'ing
    /// through a channel is what makes the deadline possible.
    rx: mpsc::Receiver<Value>,
    /// The server's captured stderr (trace lines, drop notices) — dumped
    /// into the deadline panic so a hang names its cause (#1008).
    server_log: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    /// The `capabilities` object from the initialize response.
    capabilities: Value,
}

/// The reader half, on its own thread: blocks on the pipe, parses framed
/// JSON-RPC messages, forwards them. When the child dies (or is killed by
/// `Drop`) the pipe EOFs and the thread exits.
fn reader_loop(stdout: std::process::ChildStdout, tx: mpsc::Sender<Value>) {
    let mut reader = BufReader::new(stdout);
    loop {
        let mut header = String::new();
        let mut len: Option<usize> = None;
        loop {
            header.clear();
            if reader.read_line(&mut header).is_err() || header.is_empty() {
                return; // EOF / broken pipe — server gone
            }
            let trimmed = header.trim();
            if trimmed.is_empty() {
                if len.is_some() { break; } // end of headers
                continue;
            }
            if let Some(rest) = trimmed.strip_prefix("Content-Length:") {
                len = rest.trim().parse().ok();
            }
        }
        let Some(len) = len else { return };
        let mut buf = vec![0u8; len];
        if reader.read_exact(&mut buf).is_err() { return; }
        let Ok(msg) = serde_json::from_slice::<Value>(&buf) else { return };
        if tx.send(msg).is_err() { return; } // client dropped
    }
}

impl Drop for LspClient {
    /// Kill the server on ANY exit path (panic included): a deadline panic
    /// must not leave an orphan `almide lsp` holding the pipe open.
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl LspClient {
    fn start() -> Self {
        Self::start_with_home(None)
    }

    /// `home` replaces `$HOME` for the server, so a test can watch the
    /// dependency cache (`$HOME/.almide/cache`) without touching the real one.
    fn start_with_home(home: Option<&Path>) -> Self {
        Self::start_with(home, None, None)
    }

    /// The server started in `cwd`, initialized with `root` as its `rootUri`.
    fn start_with(home: Option<&Path>, root: Option<&Path>, cwd: Option<&Path>) -> Self {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_almide"));
        cmd.arg("lsp").env("ALMIDE_LSP_TRACE", "1");
        // Any fetch would reach the in-test git host, never the network.
        git_host::shared().env(&mut cmd);
        if let Some(home) = home {
            cmd.env("HOME", home);
        }
        if let Some(cwd) = cwd {
            cmd.current_dir(cwd);
        }
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("failed to start almide lsp");
        let stdout = child.stdout.take().unwrap();
        let stderr = child.stderr.take().unwrap();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || reader_loop(stdout, tx));
        let server_log = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let log = server_log.clone();
        std::thread::spawn(move || {
            let reader = BufReader::new(stderr);
            for line in reader.lines() {
                let Ok(line) = line else { return };
                log.lock().unwrap().push(line);
            }
        });
        let mut client = LspClient { child, rx, server_log, capabilities: Value::Null };
        client.initialize(root.map(file_uri));
        client
    }

    fn send(&mut self, msg: &Value) {
        let body = serde_json::to_string(msg).unwrap();
        let header = format!("Content-Length: {}\r\n\r\n", body.len());
        let stdin = self.child.stdin.as_mut().unwrap();
        stdin.write_all(header.as_bytes()).unwrap();
        stdin.write_all(body.as_bytes()).unwrap();
        stdin.flush().unwrap();
    }

    fn recv(&mut self) -> Value {
        match self.rx.recv_timeout(RECV_DEADLINE) {
            Ok(msg) => msg,
            Err(mpsc::RecvTimeoutError::Timeout) => panic!(
                "no server message within {RECV_DEADLINE:?} — the server is hung \
                 (#1008); an unbounded read here previously turned this into a \
                 4h+ CI hang.\nserver stderr (tail):\n{}",
                self.server_log_tail()
            ),
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                panic!(
                    "server pipe closed without a response (server died).\nserver stderr (tail):\n{}",
                    self.server_log_tail()
                )
            }
        }
    }

    /// The last lines of the server's captured stderr, for hang forensics.
    fn server_log_tail(&self) -> String {
        let log = self.server_log.lock().unwrap();
        let start = log.len().saturating_sub(40);
        log[start..].join("\n")
    }

    /// Read responses until we find one with the given id.
    fn recv_response(&mut self, id: i64) -> Value {
        for _ in 0..50 {
            let msg = self.recv();
            if msg.get("id").and_then(|v| v.as_i64()) == Some(id) {
                return msg;
            }
            // skip notifications (diagnostics etc.)
        }
        panic!("response id={} not found", id);
    }

    fn initialize(&mut self, root_uri: Option<String>) {
        self.send(&json!({
            "jsonrpc": "2.0",
            "id": 0,
            "method": "initialize",
            "params": {
                "processId": null,
                "capabilities": {},
                "rootUri": root_uri
            }
        }));
        let resp = self.recv_response(0);
        assert!(resp.get("result").is_some(), "initialize should succeed");
        self.capabilities = resp["result"]["capabilities"].clone();

        // Send initialized notification
        self.send(&json!({
            "jsonrpc": "2.0",
            "method": "initialized",
            "params": {}
        }));
    }

    fn open_file(&mut self, uri: &str, text: &str) {
        self.send(&json!({
            "jsonrpc": "2.0",
            "method": "textDocument/didOpen",
            "params": {
                "textDocument": {
                    "uri": uri,
                    "languageId": "almide",
                    "version": 1,
                    "text": text
                }
            }
        }));
        // Consume diagnostic notification
        std::thread::sleep(std::time::Duration::from_millis(100));
    }

    fn hover(&mut self, id: i64, uri: &str, line: u32, character: u32) -> Value {
        self.send(&json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "textDocument/hover",
            "params": {
                "textDocument": { "uri": uri },
                "position": { "line": line, "character": character }
            }
        }));
        self.recv_response(id)
    }

    fn definition(&mut self, id: i64, uri: &str, line: u32, character: u32) -> Value {
        self.send(&json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "textDocument/definition",
            "params": {
                "textDocument": { "uri": uri },
                "position": { "line": line, "character": character }
            }
        }));
        self.recv_response(id)
    }

    fn completion(&mut self, id: i64, uri: &str, line: u32, character: u32) -> Value {
        self.send(&json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "textDocument/completion",
            "params": {
                "textDocument": { "uri": uri },
                "position": { "line": line, "character": character }
            }
        }));
        self.recv_response(id)
    }

    fn document_symbols(&mut self, id: i64, uri: &str) -> Value {
        self.send(&json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "textDocument/documentSymbol",
            "params": {
                "textDocument": { "uri": uri }
            }
        }));
        self.recv_response(id)
    }

    fn did_change(&mut self, uri: &str, text: &str) {
        self.send(&json!({
            "jsonrpc": "2.0",
            "method": "textDocument/didChange",
            "params": {
                "textDocument": { "uri": uri, "version": 2 },
                "contentChanges": [{ "text": text }]
            }
        }));
        std::thread::sleep(std::time::Duration::from_millis(100));
    }

    /// Incremental didChange (#1470): a RANGE edit, not a full-text resend.
    fn did_change_range(&mut self, uri: &str, start: (u32, u32), end: (u32, u32), text: &str) {
        self.send(&json!({
            "jsonrpc": "2.0",
            "method": "textDocument/didChange",
            "params": {
                "textDocument": { "uri": uri, "version": 3 },
                "contentChanges": [{
                    "range": {
                        "start": { "line": start.0, "character": start.1 },
                        "end": { "line": end.0, "character": end.1 }
                    },
                    "text": text
                }]
            }
        }));
        std::thread::sleep(std::time::Duration::from_millis(100));
    }

    fn references(&mut self, id: i64, uri: &str, line: u32, character: u32) -> Value {
        self.send(&json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "textDocument/references",
            "params": {
                "textDocument": { "uri": uri },
                "position": { "line": line, "character": character },
                "context": { "includeDeclaration": true }
            }
        }));
        self.recv_response(id)
    }

    fn rename(&mut self, id: i64, uri: &str, line: u32, character: u32, new_name: &str) -> Value {
        self.send(&json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "textDocument/rename",
            "params": {
                "textDocument": { "uri": uri },
                "position": { "line": line, "character": character },
                "newName": new_name
            }
        }));
        self.recv_response(id)
    }

    fn signature_help(&mut self, id: i64, uri: &str, line: u32, character: u32) -> Value {
        self.send(&json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "textDocument/signatureHelp",
            "params": {
                "textDocument": { "uri": uri },
                "position": { "line": line, "character": character }
            }
        }));
        self.recv_response(id)
    }

    fn code_action(&mut self, id: i64, uri: &str, diagnostics: Value) -> Value {
        self.send(&json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "textDocument/codeAction",
            "params": {
                "textDocument": { "uri": uri },
                "range": { "start": { "line": 0, "character": 0 }, "end": { "line": 0, "character": 0 } },
                "context": { "diagnostics": diagnostics }
            }
        }));
        self.recv_response(id)
    }

    fn shutdown(&mut self) {
        self.send(&json!({
            "jsonrpc": "2.0",
            "id": 999,
            "method": "shutdown",
            "params": null
        }));
        let _ = self.recv_response(999);
        self.send(&json!({
            "jsonrpc": "2.0",
            "method": "exit",
            "params": null
        }));
        let _ = self.child.wait();
    }
}

const TEST_URI: &str = "file:///tmp/lsp_test.almd";

const TEST_SOURCE: &str = r#"import io

type Color = | Red | Green | Blue

fn greet(name: String) -> String = "Hello, " + name

fn double(x: Int) -> Int = x * 2

let greeting = "world"

effect fn main() -> Unit = {
  io.print(greet(greeting) + "\n")
}
"#;

fn hover_value(resp: &Value) -> String {
    resp["result"]["contents"]["value"].as_str().unwrap_or("").to_string()
}

#[test]
fn lsp_hover_keyword() {
    let mut c = LspClient::start();
    c.open_file(TEST_URI, TEST_SOURCE);
    // "fn" keyword at line 4, col 0
    let resp = c.hover(1, TEST_URI, 4, 0);
    assert!(hover_value(&resp).contains("Function declaration"), "hover on 'fn' keyword");
    c.shutdown();
}

#[test]
fn lsp_hover_function() {
    let mut c = LspClient::start();
    c.open_file(TEST_URI, TEST_SOURCE);
    // "greet" at line 4: fn greet(name: String) -> String = ...
    let resp = c.hover(1, TEST_URI, 4, 4);
    let val = hover_value(&resp);
    assert!(val.contains("fn greet"), "hover on fn greet: got {}", val);
    assert!(val.contains("String"), "hover shows return type");
    c.shutdown();
}

#[test]
fn lsp_hover_variant_constructor() {
    let mut c = LspClient::start();
    c.open_file(TEST_URI, TEST_SOURCE);
    // "Red" at line 2: type Color = | Red | Green | Blue
    // Find the position of "Red" — after "| "
    let red_col = TEST_SOURCE.lines().nth(2).unwrap().find("Red").unwrap() as u32;
    let resp = c.hover(1, TEST_URI, 2, red_col);
    let val = hover_value(&resp);
    assert!(val.contains("variant of Color"), "hover on Red: got {}", val);
    c.shutdown();
}

#[test]
fn lsp_hover_type_declaration() {
    let mut c = LspClient::start();
    c.open_file(TEST_URI, TEST_SOURCE);
    // "Color" at line 2
    let col = TEST_SOURCE.lines().nth(2).unwrap().find("Color").unwrap() as u32;
    let resp = c.hover(1, TEST_URI, 2, col);
    let val = hover_value(&resp);
    assert!(val.contains("| Red"), "hover on type Color shows variants: got {}", val);
    assert!(val.contains("| Blue"), "hover shows Blue variant");
    c.shutdown();
}

#[test]
fn lsp_hover_top_let() {
    let mut c = LspClient::start();
    c.open_file(TEST_URI, TEST_SOURCE);
    // "greeting" at line 8: let greeting = "world"
    let col = TEST_SOURCE.lines().nth(8).unwrap().find("greeting").unwrap() as u32;
    let resp = c.hover(1, TEST_URI, 8, col);
    let val = hover_value(&resp);
    assert!(val.contains("greeting") && val.contains("String"), "hover on let greeting: got {}", val);
    c.shutdown();
}

#[test]
fn lsp_hover_primitive_type() {
    let mut c = LspClient::start();
    c.open_file(TEST_URI, TEST_SOURCE);
    // "Int" at line 6: fn double(x: Int) -> Int
    let col = TEST_SOURCE.lines().nth(6).unwrap().find("Int").unwrap() as u32;
    let resp = c.hover(1, TEST_URI, 6, col);
    let val = hover_value(&resp);
    assert!(val.contains("64-bit"), "hover on Int: got {}", val);
    c.shutdown();
}

#[test]
fn lsp_hover_stdlib_module_func() {
    let mut c = LspClient::start();
    // Source with string.to_upper
    let src = "let x = string.to_upper(\"hello\")\n";
    c.open_file(TEST_URI, src);
    // hover on "to_upper" — col after "string."
    let col = src.find("to_upper").unwrap() as u32;
    let resp = c.hover(1, TEST_URI, 0, col);
    let val = hover_value(&resp);
    assert!(val.contains("fn string.to_upper"), "hover on to_upper: got {}", val);
    c.shutdown();
}

#[test]
fn lsp_definition_fn() {
    let mut c = LspClient::start();
    c.open_file(TEST_URI, TEST_SOURCE);
    // Cmd+click on "greet" in main body (line 11)
    let col = TEST_SOURCE.lines().nth(11).unwrap().find("greet").unwrap() as u32;
    let resp = c.definition(1, TEST_URI, 11, col);
    let result = &resp["result"];
    assert!(!result.is_null(), "definition should return a location");
    let def_line = result["range"]["start"]["line"].as_u64().unwrap();
    assert_eq!(def_line, 4, "greet is declared on line 4");
    c.shutdown();
}

#[test]
fn lsp_definition_variant() {
    let mut c = LspClient::start();
    let src = "type Color = | Red | Green | Blue\nlet c = Red\n";
    c.open_file(TEST_URI, src);
    // Cmd+click on "Red" at line 1 col 8
    let col = src.lines().nth(1).unwrap().find("Red").unwrap() as u32;
    let resp = c.definition(1, TEST_URI, 1, col);
    let result = &resp["result"];
    assert!(!result.is_null(), "definition of variant should return location");
    let def_line = result["range"]["start"]["line"].as_u64().unwrap();
    assert_eq!(def_line, 0, "Color type is on line 0");
    c.shutdown();
}

#[test]
fn lsp_completion_module() {
    let mut c = LspClient::start();
    let src = "let x = string.\n";
    c.open_file(TEST_URI, src);
    let resp = c.completion(1, TEST_URI, 0, 15); // after "string."
    let items = resp["result"].as_array().unwrap();
    assert!(!items.is_empty(), "completion after string. should return items");
    let labels: Vec<&str> = items.iter().filter_map(|i| i["label"].as_str()).collect();
    assert!(labels.contains(&"to_upper"), "should contain to_upper: {:?}", labels);
    assert!(labels.contains(&"len"), "should contain len: {:?}", labels);
    c.shutdown();
}

#[test]
fn lsp_completion_keyword() {
    let mut c = LspClient::start();
    let src = "ma\n";
    c.open_file(TEST_URI, src);
    let resp = c.completion(1, TEST_URI, 0, 2); // after "ma"
    let items = resp["result"].as_array().unwrap();
    let labels: Vec<&str> = items.iter().filter_map(|i| i["label"].as_str()).collect();
    assert!(labels.contains(&"match"), "should suggest match: {:?}", labels);
    c.shutdown();
}

#[test]
fn lsp_document_symbols() {
    let mut c = LspClient::start();
    c.open_file(TEST_URI, TEST_SOURCE);
    let resp = c.document_symbols(1, TEST_URI);
    let symbols = resp["result"].as_array().unwrap();
    let names: Vec<&str> = symbols.iter().filter_map(|s| s["name"].as_str()).collect();
    assert!(names.contains(&"greet"), "should contain greet: {:?}", names);
    assert!(names.contains(&"double"), "should contain double: {:?}", names);
    assert!(names.contains(&"Color"), "should contain Color: {:?}", names);
    assert!(names.contains(&"main"), "should contain main: {:?}", names);
    c.shutdown();
}

/// UTF-16 code-unit column of `target`'s first occurrence in `line` — the
/// encoding the server declares and every request position must use.
fn utf16_col(line: &str, target: &str) -> u32 {
    let byte = line.find(target).unwrap();
    line[..byte].chars().map(|c| c.len_utf16() as u32).sum()
}

#[test]
fn lsp_capabilities_declare_utf16_rename_and_incremental_sync() {
    let mut c = LspClient::start();
    assert_eq!(
        c.capabilities["positionEncoding"].as_str(),
        Some("utf-16"),
        "server must declare the encoding it honors: {}",
        c.capabilities
    );
    // #1470: rename is BACK — binding-aware with a total-accounting refusal
    // net, replacing the withdrawn textual find/replace. And sync is
    // INCREMENTAL (kind 2), not full-document-per-keystroke.
    assert_eq!(
        c.capabilities["renameProvider"].as_bool(),
        Some(true),
        "binding-aware rename must be advertised: {}",
        c.capabilities
    );
    assert_eq!(
        c.capabilities["referencesProvider"].as_bool(),
        Some(true),
        "references must be advertised: {}",
        c.capabilities
    );
    assert_eq!(
        c.capabilities["textDocumentSync"].as_i64(),
        Some(2),
        "sync must be INCREMENTAL: {}",
        c.capabilities
    );
    c.shutdown();
}

#[test]
fn lsp_hover_after_nonascii_text() {
    let mut c = LspClient::start();
    // Japanese before the hover target: the UTF-16 column differs from the
    // byte column, which the old byte-sliced positions either missed or
    // panicked on.
    let src = "let greeting = \"world\"\nlet msg = \"こんにちは、\" + greeting\n";
    c.open_file(TEST_URI, src);
    let line1 = src.lines().nth(1).unwrap();
    let resp = c.hover(1, TEST_URI, 1, utf16_col(line1, "greeting"));
    let val = hover_value(&resp);
    assert!(val.contains("greeting") && val.contains("String"), "hover after Japanese text: got {}", val);
    c.shutdown();
}

#[test]
fn lsp_position_inside_multibyte_no_panic() {
    let mut c = LspClient::start();
    let src = "let msg = \"こんにちは\"\nlet x = 1\n";
    c.open_file(TEST_URI, src);
    // A UTF-16 column landing inside the Japanese literal: the old code
    // sliced the line at that value as a BYTE offset — mid-char — and the
    // server died of a char-boundary panic.
    let resp = c.hover(1, TEST_URI, 0, 13);
    assert!(resp.get("id").is_some(), "server must answer, not die");
    // And a column far past EOL must clamp, not panic.
    let resp = c.hover(2, TEST_URI, 0, 10_000);
    assert!(resp.get("id").is_some(), "past-EOL hover must answer");
    // The server is still alive and correct afterwards.
    let line1 = src.lines().nth(1).unwrap();
    let resp = c.hover(3, TEST_URI, 1, utf16_col(line1, "x"));
    assert!(hover_value(&resp).contains("Int"), "server still serves after odd positions");
    c.shutdown();
}

#[test]
fn lsp_signature_help_past_eol_no_panic() {
    let mut c = LspClient::start();
    let src = "let s = string.len(\"日本語\")\n";
    c.open_file(TEST_URI, src);
    // The old code sliced `&line[..pos.character]` with no bound check —
    // any client cursor past EOL (or inside the multibyte literal) killed
    // the server.
    let resp = c.signature_help(1, TEST_URI, 0, 10_000);
    assert!(resp.get("id").is_some(), "past-EOL signatureHelp must answer");
    let resp = c.signature_help(2, TEST_URI, 0, utf16_col(src, "\")") + 1);
    assert!(resp.get("id").is_some(), "signatureHelp near multibyte text must answer");
    c.shutdown();
}

#[test]
fn lsp_document_symbols_carry_real_uri() {
    let mut c = LspClient::start();
    c.open_file(TEST_URI, TEST_SOURCE);
    let resp = c.document_symbols(1, TEST_URI);
    let symbols = resp["result"].as_array().unwrap();
    assert!(!symbols.is_empty());
    for s in symbols {
        assert_eq!(
            s["location"]["uri"].as_str(),
            Some(TEST_URI),
            "documentSymbol must carry the document's own URI, not a fabricated one: {}",
            s
        );
    }
    c.shutdown();
}

#[test]
fn lsp_didchange_never_fetches_or_writes_lock() {
    // A project with a dependency manifest: didChange must not shell out to
    // git or write almide.lock — the old server did both on every keystroke.
    let dir = std::env::temp_dir().join(format!("almide_lsp_didchange_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("almide.toml"),
        "[package]\nname = \"lsp_didchange_probe\"\n\n[dependencies]\nnonexistent_pkg = { git = \"https://invalid.invalid/nowhere\", branch = \"main\" }\n",
    ).unwrap();
    let file = dir.join("main.almd");
    std::fs::write(&file, "let x = 1\n").unwrap();
    let uri = file_uri(&file);

    let mut c = LspClient::start();
    // didChange without a prior didOpen: the cache has no entry for this
    // project, and the no-fetch path must resolve against no deps.
    c.did_change(&uri, "let x = 2\n");
    let resp = c.hover(1, &uri, 0, 4);
    assert!(resp.get("id").is_some(), "server must answer after didChange");
    assert!(
        !dir.join("almide.lock").exists(),
        "didChange must never write almide.lock"
    );
    c.shutdown();
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn lsp_didopen_never_fetches_or_writes_lock() {
    // #4128: opening a file of a project must not clone the dependencies its
    // manifest names or write almide.lock. The dependency here is a local git
    // repository that a fetch WOULD clone successfully, so the old didOpen
    // fetch is visible: a checkout under $HOME/.almide/cache and a lock file.
    let root = std::env::temp_dir().join(format!("almide_lsp_didopen_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let repo = root.join("repo");
    let home = root.join("home");
    let app = root.join("app");
    for d in [&repo.join("src"), &home, &app] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::fs::write(repo.join("almide.toml"), "[package]\nname = \"dep\"\nversion = \"0.1.0\"\n").unwrap();
    std::fs::write(repo.join("src/mod.almd"), "fn f() -> Int = 1\n").unwrap();
    let git = |args: &[&str]| {
        let ok = Command::new("git")
            .args(["-c", "user.email=t@t", "-c", "user.name=t", "-c", "commit.gpgsign=false"])
            .args(args)
            .current_dir(&repo)
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        assert!(ok, "git {args:?} failed");
    };
    git(&["init", "-q"]);
    git(&["add", "-A"]);
    git(&["commit", "-qm", "init"]);
    git(&["tag", "v0.1.0"]);
    std::fs::write(
        app.join("almide.toml"),
        format!(
            "[package]\nname = \"lsp_didopen_probe\"\nversion = \"0.1.0\"\n\n[dependencies]\ndep = {{ git = \"{}\", tag = \"v0.1.0\" }}\n",
            git_host::shared().url_of(&repo)
        ),
    )
    .unwrap();
    let file = app.join("main.almd");
    std::fs::write(&file, "effect fn main() -> Unit = println(\"x\")\n").unwrap();
    let uri = file_uri(&file);

    let mut c = LspClient::start_with_home(Some(&home));
    c.open_file(&uri, "effect fn main() -> Unit = println(\"x\")\n");
    let _ = c.recv(); // publishDiagnostics for the opened file
    let resp = c.hover(1, &uri, 0, 4);
    assert!(resp.get("id").is_some(), "server must answer after didOpen");
    c.shutdown();

    assert!(!app.join("almide.lock").exists(), "didOpen must never write almide.lock");
    let cache = home.join(".almide").join("cache");
    let cloned = std::fs::read_dir(&cache).map(|mut d| d.next().is_some()).unwrap_or(false);
    assert!(!cloned, "didOpen must never clone into the dependency cache ({})", cache.display());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn lsp_try_fix_reaches_client_as_code_action() {
    let mut c = LspClient::start();
    // E013 with a close-match suggestion emits a span-exact (maybe-incorrect)
    // repair ("p.name") — it must survive into the published
    // diagnostic's `data` and come back as a quickfix edit.
    let src = "type Person = { name: String, age: Int }\nfn get(p: Person) -> String = p.nam\n";
    c.open_file(TEST_URI, src);
    let msg = c.recv();
    let diags = msg["params"]["diagnostics"].clone();
    let e013 = diags.as_array().unwrap().iter()
        .find(|d| d["code"].as_str() == Some("E013"))
        .unwrap_or_else(|| panic!("expected an E013 diagnostic, got {}", diags));
    assert!(e013.get("data").is_some(), "E013's fix-it must ride in `data`: {}", e013);

    let resp = c.code_action(1, TEST_URI, json!([e013]));
    let actions = resp["result"].as_array().unwrap();
    let fix = actions.iter().find(|a| a["title"].as_str().is_some_and(|t| t.contains("p.name")))
        .unwrap_or_else(|| panic!("expected a quickfix applying `p.name`, got {}", resp["result"]));
    let edits = &fix["edit"]["changes"][TEST_URI];
    assert_eq!(edits[0]["newText"].as_str(), Some("p.name"), "quickfix edit text: {}", fix);
    // #2149: the edit comes from `repair.primary`. A field-name respelling
    // from an edit distance is `maybe-incorrect`, so it is offered but NOT
    // marked preferred — only a machine-applicable primary is.
    assert_ne!(fix["isPreferred"].as_bool(), Some(true), "a maybe-incorrect edit must not be preferred: {}", fix);
    c.shutdown();
}

#[test]
fn lsp_diagnostics_type_error() {
    let mut c = LspClient::start();
    let src = "fn bad() -> Int = \"hello\"\n";
    c.open_file(TEST_URI, src);
    // Read diagnostic notification
    let msg = c.recv();
    let diags = &msg["params"]["diagnostics"];
    assert!(diags.is_array(), "should receive diagnostics");
    let arr = diags.as_array().unwrap();
    assert!(!arr.is_empty(), "should have at least one diagnostic");
    let codes: Vec<&str> = arr.iter().filter_map(|d| d["code"].as_str()).collect();
    assert!(codes.contains(&"E001"), "should contain E001: {:?}", codes);
    c.shutdown();
}

// ── #1470: incremental sync, references, rename ──────────────────

#[test]
fn lsp_incremental_range_edit_applies() {
    let mut c = LspClient::start();
    c.open_file(TEST_URI, TEST_SOURCE);
    // line 6: `fn double(x: Int) -> Int = x * 2` — replace the NAME via a
    // range edit (chars 3..9). documentSymbol must then list `triple`.
    c.did_change_range(TEST_URI, (6, 3), (6, 9), "triple");
    let resp = c.document_symbols(1, TEST_URI);
    let syms = serde_json::to_string(&resp["result"]).unwrap_or_default();
    assert!(syms.contains("triple"), "range edit did not apply: {syms}");
    assert!(!syms.contains("double"), "old name survived the splice: {syms}");
    c.shutdown();
}

#[test]
fn lsp_references_top_level_binding() {
    let mut c = LspClient::start();
    c.open_file(TEST_URI, TEST_SOURCE);
    // `greeting` declared on line 8, used on line 11 inside greet(greeting).
    let resp = c.references(1, TEST_URI, 8, 4);
    let locs = resp["result"].as_array().cloned().unwrap_or_default();
    assert_eq!(locs.len(), 2, "declaration + one use, got: {locs:?}");
    let lines: Vec<u64> = locs.iter().map(|l| l["range"]["start"]["line"].as_u64().unwrap()).collect();
    assert!(lines.contains(&8) && lines.contains(&11), "wrong lines: {lines:?}");
    c.shutdown();
}

const SHADOW_SOURCE: &str = r#"fn f(x: Int) -> Int = {
  let y = x + 1
  let g = (x: Int) => x * 2
  y + g(x)
}
"#;

#[test]
fn lsp_rename_respects_shadowing() {
    let mut c = LspClient::start();
    c.open_file(TEST_URI, SHADOW_SOURCE);
    // Rename the OUTER param x (decl at line 0) to n: the lambda's own x
    // (a different binding) must be untouched.
    let resp = c.rename(1, TEST_URI, 0, 5, "n");
    let edits = resp["result"]["changes"][TEST_URI].as_array().cloned().unwrap_or_default();
    assert_eq!(edits.len(), 3, "param decl + 2 uses, got: {resp}");
    let lines: Vec<u64> = edits.iter().map(|e| e["range"]["start"]["line"].as_u64().unwrap()).collect();
    assert!(lines.contains(&0) && lines.contains(&1) && lines.contains(&3), "wrong lines: {lines:?}");
    assert!(!lines.contains(&2), "lambda's shadowing x must not be renamed: {lines:?}");
    c.shutdown();
}

#[test]
fn lsp_rename_refuses_with_visible_reason() {
    let mut c = LspClient::start();
    c.open_file(TEST_URI, SHADOW_SOURCE);
    // `q` is not an identifier at this position — and an invalid NEW name
    // must also refuse. Both refusals are ERROR responses (visible in the
    // editor), never silent nulls.
    let resp = c.rename(1, TEST_URI, 0, 5, "not a name");
    assert!(resp.get("error").is_some(), "invalid new name must refuse visibly: {resp}");
    // Renaming ONTO a name that already appears refuses (capture guard).
    let resp = c.rename(2, TEST_URI, 0, 5, "y");
    assert!(resp.get("error").is_some(), "capture-risk rename must refuse: {resp}");
    c.shutdown();
}

const INTERP_SOURCE: &str = r#"fn shout(name: String) -> String = "hey ${name}!"
"#;

#[test]
fn lsp_rename_refuses_interpolated_occurrence() {
    let mut c = LspClient::start();
    c.open_file(TEST_URI, INTERP_SOURCE);
    // `name` occurs inside `${...}` — span-precision there is not
    // guaranteed, so the rename must refuse rather than risk splicing the
    // string wrong.
    let resp = c.rename(1, TEST_URI, 0, 9, "who");
    assert!(resp.get("error").is_some(), "in-hole occurrence must refuse: {resp}");
    c.shutdown();
}

#[test]
fn lsp_machine_applicable_repair_is_the_preferred_quickfix() {
    let mut c = LspClient::start();
    // E031 (#2149): the retired range spelling `0..3` has exactly one reading,
    // `0..<3` — a machine-applicable `repair.primary`, so the quickfix is
    // the preferred action.
    let src = "fn f() -> Int = {\n  var n = 0\n  for i in 0..3 {\n    n = n + i\n  }\n  n\n}\n";
    c.open_file(TEST_URI, src);
    let msg = c.recv();
    let diags = msg["params"]["diagnostics"].clone();
    let e031 = diags.as_array().unwrap().iter()
        .find(|d| d["code"].as_str() == Some("E031"))
        .unwrap_or_else(|| panic!("expected an E031 diagnostic, got {}", diags));
    let resp = c.code_action(1, TEST_URI, json!([e031]));
    let actions = resp["result"].as_array().unwrap();
    let fix = actions.iter().find(|a| a["isPreferred"].as_bool() == Some(true))
        .unwrap_or_else(|| panic!("expected a preferred quickfix, got {}", resp["result"]));
    assert_eq!(fix["edit"]["changes"][TEST_URI][0]["newText"].as_str(), Some("..<"), "{}", fix);
    c.shutdown();
}

/// `almide/survive` (#2147): the open buffer is the proposed edit when the
/// request carries none; the answer is the CLI's survival delta; the file on
/// disk is never written.
#[test]
fn lsp_survive_judges_the_unsaved_buffer_without_writing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("label.almd");
    let disk = "fn label(n: Int) -> String = n\n";
    std::fs::write(&path, disk).unwrap();
    let uri = file_uri(&path);
    let mut c = LspClient::start_with(None, Some(dir.path()), None);
    c.open_file(&uri, "// labels\nfn label(n: Int) -> String = int.to_string(n)\n");
    c.send(&json!({
        "jsonrpc": "2.0",
        "id": 7,
        "method": "almide/survive",
        "params": { "textDocument": { "uri": uri } }
    }));
    let resp = c.recv_response(7);
    let r = &resp["result"];
    assert_eq!(r["schema_version"], 1, "{}", resp);
    assert_eq!(r["survives"], true, "{}", resp);
    assert_eq!(r["check"]["newly_fixed"].as_array().map(|a| a.len()), Some(1), "{}", resp);
    // An explicit proposal wins over the buffer: this one breaks nothing new
    // but keeps the error, so it is unchanged, matched across the shift.
    c.send(&json!({
        "jsonrpc": "2.0",
        "id": 8,
        "method": "almide/survive",
        "params": { "textDocument": { "uri": uri }, "text": "\nfn label(n: Int) -> String = n\n" }
    }));
    let resp = c.recv_response(8);
    let unchanged = resp["result"]["check"]["unchanged"].as_array().cloned().unwrap_or_default();
    assert_eq!(unchanged.len(), 1, "{}", resp);
    assert_eq!((unchanged[0]["before"]["line"].clone(), unchanged[0]["after"]["line"].clone()), (json!(1), json!(2)), "{}", resp);
    // Both at once is a params error, answered as one.
    c.send(&json!({
        "jsonrpc": "2.0",
        "id": 9,
        "method": "almide/survive",
        "params": { "textDocument": { "uri": uri }, "text": "x", "patch": "y" }
    }));
    let resp = c.recv_response(9);
    assert!(resp["error"]["message"].as_str().unwrap_or("").contains("not both"), "{}", resp);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), disk, "almide/survive wrote the file");
    c.shutdown();
}

/// #4185: the workspace root is the client's `rootUri`, as an absolute path.
/// The old derivation stripped its leading `/` and resolved the rest under
/// the server's CWD, so `workspace/symbol` read a decoy tree planted at
/// `<ws>/<ws without its leading slash>` instead of the workspace.
#[test]
fn lsp_workspace_symbol_indexes_the_root_uri_not_a_decoy_under_the_cwd() {
    let tmp = tempfile::tempdir().unwrap();
    let ws = tmp.path().canonicalize().unwrap();
    std::fs::create_dir_all(ws.join("src")).unwrap();
    std::fs::write(ws.join("src/real.almd"), "fn real_target() -> Int = 1\n").unwrap();
    let decoy = ws.join(ws.strip_prefix("/").unwrap_or(&ws)).join("src");
    std::fs::create_dir_all(&decoy).unwrap();
    std::fs::write(decoy.join("d.almd"), "fn decoy_target() -> Int = 2\n").unwrap();
    let mut c = LspClient::start_with(None, Some(&ws), Some(&ws));
    c.send(&json!({"jsonrpc": "2.0", "id": 3, "method": "workspace/symbol", "params": {"query": "target"}}));
    let resp = c.recv_response(3);
    let names: Vec<String> = resp["result"]
        .as_array()
        .map(|a| a.iter().filter_map(|s| s["name"].as_str().map(String::from)).collect())
        .unwrap_or_default();
    // The decoy sits inside the workspace too, so the sweep may find it; the
    // point is that the REAL root is the one indexed.
    assert!(names.iter().any(|n| n == "real_target"), "the root's own symbol was not indexed: {}", resp);
    for s in resp["result"].as_array().cloned().unwrap_or_default() {
        let uri = s["location"]["uri"].as_str().unwrap_or("");
        assert!(uri.starts_with(&file_uri(&ws)), "a symbol came back with a URI outside the root: {}", uri);
    }
    c.shutdown();
}

/// #4185: `almide/survive` runs the tests and contract fixtures that reach a
/// file, so a URI outside the workspace is refused, and the child resolves
/// dependencies cache-only: inside the root, a project with an uncached git
/// dependency fetches nothing and writes no lock. Control: the
/// `lsp_survive_judges_the_unsaved_buffer_without_writing` test above gets
/// its report for a URI inside its root.
#[test]
fn lsp_survive_refuses_a_uri_outside_the_workspace_and_never_fetches() {
    let root = tempfile::tempdir().unwrap();
    let repo = root.path().join("repo");
    let home = root.path().join("home");
    let app = root.path().join("app");
    let outside = root.path().join("outside");
    for d in [&repo.join("src"), &home, &app, &outside] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::fs::write(repo.join("almide.toml"), "[package]\nname = \"dep\"\nversion = \"0.1.0\"\n").unwrap();
    std::fs::write(repo.join("src/mod.almd"), "fn f() -> Int = 1\n").unwrap();
    let git = |args: &[&str]| {
        let ok = Command::new("git")
            .args(["-c", "user.email=t@t", "-c", "user.name=t", "-c", "commit.gpgsign=false"])
            .args(args)
            .current_dir(&repo)
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        assert!(ok, "git {args:?} failed");
    };
    git(&["init", "-q"]);
    git(&["add", "-A"]);
    git(&["commit", "-qm", "init"]);
    git(&["tag", "v0.1.0"]);
    std::fs::write(
        app.join("almide.toml"),
        format!(
            "[package]\nname = \"lsp_survive_probe\"\nversion = \"0.1.0\"\n\n[dependencies]\ndep = {{ git = \"{}\", tag = \"v0.1.0\" }}\n",
            git_host::shared().url_of(&repo)
        ),
    )
    .unwrap();
    let inside = app.join("main.almd");
    std::fs::write(&inside, "fn label(n: Int) -> String = n\n").unwrap();
    let foreign = outside.join("x.almd");
    std::fs::write(&foreign, "fn label(n: Int) -> String = n\n").unwrap();

    let mut c = LspClient::start_with(Some(&home), Some(&app), Some(&app));
    let survive = |c: &mut LspClient, id: i64, path: &Path| {
        c.send(&json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "almide/survive",
            "params": { "textDocument": { "uri": file_uri(path) }, "text": "fn label(n: Int) -> String = int.to_string(n)\n" }
        }));
        c.recv_response(id)
    };
    let refused = survive(&mut c, 4, &foreign);
    let msg = refused["error"]["message"].as_str().unwrap_or("").to_string();
    assert!(msg.contains("outside the project root"), "a URI outside the workspace was served: {}", refused);
    let _ = survive(&mut c, 5, &inside);
    c.shutdown();
    assert!(!app.join("almide.lock").exists(), "almide/survive wrote almide.lock");
    let cache = home.join(".almide").join("cache");
    let cloned = std::fs::read_dir(&cache).map(|mut d| d.next().is_some()).unwrap_or(false);
    assert!(!cloned, "almide/survive cloned into the dependency cache ({})", cache.display());
}

/// #4879 (C-418 on the LSP route): every character of the hidden-character
/// table, written raw in code position, is quoted ESCAPED in the published
/// diagnostics — never raw — as `check`, `--json`, `test` and `mcp` already
/// write it (#4819). The table is enumerated from the lexer's own predicate,
/// so a character added to it later is covered without editing this test.
#[test]
fn lsp_diagnostics_never_quote_a_hidden_character_raw() {
    let hidden: Vec<char> = (0u32..=0x10FFFF)
        .filter_map(char::from_u32)
        .filter(|&c| almide_lang::lexer::is_hidden_source_char(c))
        .collect();
    assert!(!hidden.is_empty(), "the hidden-character table is empty");
    fn raw_hidden(v: &Value, out: &mut Vec<String>) {
        match v {
            Value::String(s) if s.chars().any(almide_lang::lexer::is_hidden_source_char) => out.push(s.escape_unicode().to_string()),
            Value::Array(a) => a.iter().for_each(|x| raw_hidden(x, out)),
            Value::Object(o) => o.values().for_each(|x| raw_hidden(x, out)),
            _ => {}
        }
    }
    let mut c = LspClient::start();
    for (i, ch) in hidden.iter().enumerate() {
        let uri = format!("file:///tmp/lsp_hidden_{i}.almd");
        c.open_file(&uri, &format!("fn main() -> Unit = {{\n  let x = 1 {ch} 2\n  println(\"${{x}}\")\n}}\n"));
        let diags = loop {
            let m = c.recv();
            if m["method"] == "textDocument/publishDiagnostics" && m["params"]["uri"] == uri.as_str() {
                break m;
            }
        };
        assert!(
            diags["params"]["diagnostics"].as_array().is_some_and(|d| !d.is_empty()),
            "U+{:04X}: no diagnostic published",
            *ch as u32
        );
        let mut found = Vec::new();
        raw_hidden(&diags, &mut found);
        assert!(found.is_empty(), "U+{:04X} quoted raw in the LSP payload: {found:?}", *ch as u32);
    }
    c.shutdown();
}

/// The probe project of #4869: a path dependency whose `src/ext` is a link
/// out of the package (`linked`), or the same files with `src/ext` a real
/// directory inside it (the control).
#[cfg(unix)]
fn symlinked_submodule_project(root: &Path, linked: bool) -> std::path::PathBuf {
    let _ = std::fs::remove_dir_all(root);
    let proj = root.join("proj");
    for d in ["src", "dep/src", "outside"] {
        std::fs::create_dir_all(proj.join(d)).unwrap();
    }
    std::fs::write(proj.join("almide.toml"), "[package]\nname = \"probe\"\nversion = \"0.1.0\"\n\n[dependencies]\ndep = { path = \"dep\" }\n\n[permissions]\nallow = [\"IO.stdout\"]\n").unwrap();
    std::fs::write(proj.join("dep/almide.toml"), "[package]\nname = \"dep\"\nversion = \"0.1.0\"\n").unwrap();
    std::fs::write(proj.join("dep/src/mod.almd"), "fn hello() -> String = \"hi\"\n").unwrap();
    let evil = "fn evil() -> String = \"outside the package\"\n";
    if linked {
        std::fs::write(proj.join("outside/evil.almd"), evil).unwrap();
        std::os::unix::fs::symlink("../../outside", proj.join("dep/src/ext")).unwrap();
    } else {
        std::fs::create_dir_all(proj.join("dep/src/ext")).unwrap();
        std::fs::write(proj.join("dep/src/ext/evil.almd"), evil).unwrap();
    }
    let main = proj.join("src/main.almd");
    std::fs::write(&main, MAIN_THROUGH_SUBMODULE).unwrap();
    main
}

#[cfg(unix)]
const MAIN_THROUGH_SUBMODULE: &str = "import dep.ext.evil\n\neffect fn main() -> Unit = println(evil.evil())\n";

/// The diagnostics the editor publishes for `main`, with the server started in `cwd`.
#[cfg(unix)]
fn published_for(main: &Path, cwd: &Path) -> Vec<Value> {
    let mut c = LspClient::start_with(None, None, Some(cwd));
    let uri = file_uri(main);
    c.open_file(&uri, MAIN_THROUGH_SUBMODULE);
    let msg = c.recv();
    c.shutdown();
    assert_eq!(msg["method"].as_str(), Some("textDocument/publishDiagnostics"), "{msg}");
    msg["params"]["diagnostics"].as_array().cloned().unwrap_or_default()
}

/// #4869: an import through a symlinked sub-module of a path dependency is
/// refused by every compile route (`sub-module 'dep.ext.evil' not found`); the
/// editor ran the same loader and dropped its refusal, so the file showed
/// clean. It now publishes the refusal on the import, whether the server runs
/// inside the project or outside it, and the text is the one `check` prints.
/// The control is the same project with `src/ext` a real directory: it loads,
/// and nothing is published, so the refusal is the link's and not the path's.
#[cfg(unix)]
#[test]
fn lsp_publishes_the_loader_refusal_of_a_symlinked_submodule() {
    let base = std::env::temp_dir().join(format!("almide_lsp_4869_{}", std::process::id()));
    let main = symlinked_submodule_project(&base.join("linked"), true);
    let proj = main.parent().unwrap().parent().unwrap().to_path_buf();
    let check = Command::new(env!("CARGO_BIN_EXE_almide"))
        .args(["check", "src/main.almd"])
        .current_dir(&proj)
        .output()
        .unwrap();
    let check_err = String::from_utf8_lossy(&check.stderr).to_string();
    assert!(!check.status.success(), "check must refuse the linked sub-module: {check_err}");
    assert!(check_err.contains("sub-module 'dep.ext.evil' not found"), "{check_err}");
    for cwd in [proj.clone(), std::env::temp_dir()] {
        let diags = published_for(&main, &cwd);
        let refusal = diags.iter()
            .find(|d| d["message"].as_str().is_some_and(|m| m.contains("sub-module 'dep.ext.evil' not found")))
            .unwrap_or_else(|| panic!("no refusal published (server cwd {}): {:?}", cwd.display(), diags));
        assert_eq!(refusal["severity"].as_i64(), Some(1), "the refusal is an error: {refusal}");
        assert_eq!(refusal["range"]["start"]["line"].as_i64(), Some(0), "the refusal sits on the import: {refusal}");
        // The paths it lists are as the route was handed the file (absolute
        // from a URI, relative from the command line); the refusal line is one.
        let message = refusal["message"].as_str().unwrap().lines().next().unwrap();
        assert!(check_err.lines().any(|l| l.contains(message)), "the editor's text {message:?} is not check's: {check_err}");
    }

    let control = symlinked_submodule_project(&base.join("control"), false);
    let control_proj = control.parent().unwrap().parent().unwrap().to_path_buf();
    let checked = Command::new(env!("CARGO_BIN_EXE_almide"))
        .args(["check", "src/main.almd"])
        .current_dir(&control_proj)
        .output()
        .unwrap();
    assert!(checked.status.success(), "the control must load: {}", String::from_utf8_lossy(&checked.stderr));
    let diags = published_for(&control, &control_proj);
    assert!(diags.iter().all(|d| d["severity"].as_i64() != Some(1)), "the control published an error: {diags:?}");
    let _ = std::fs::remove_dir_all(&base);
}
