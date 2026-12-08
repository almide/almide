//! `almide mcp` end-to-end: drive the REAL binary over stdio and assert the
//! shapes an agent depends on.
//!
//! Everything here spawns `CARGO_BIN_EXE_almide`, so a protocol regression, a
//! stray `println!` on the protocol stream, or a tool that stops returning
//! structured data fails the suite rather than silently degrading an agent's
//! feedback into text it has to guess at.
//!
//! `almide_test` is deliberately NOT exercised here: it compiles and executes
//! the tests through cargo, which belongs in `almide test`, not in a unit-suite
//! gate. Its wiring (argv, parsing, counting) is covered by the unit tests in
//! `src/cli/mcp_tools.rs`.

#[path = "support/git_host.rs"]
mod git_host;

use std::io::Write;
use std::process::{Command, Stdio};
use serde_json::{json, Value};

fn almide() -> &'static str {
    env!("CARGO_BIN_EXE_almide")
}

/// Send every request as one line, close stdin, collect the response lines.
///
/// EOF is the server's exit condition, so this cannot hang on a missing
/// response the way a framed, long-lived client can.
fn mcp_session(requests: &[Value]) -> Vec<Value> {
    mcp_session_with(None, None, requests)
}

/// [`mcp_session`] with the server started in `dir`: the directory it serves,
/// which every path argument must stay under (#4178).
fn mcp_session_in(dir: &std::path::Path, requests: &[Value]) -> Vec<Value> {
    mcp_session_with(Some(dir), None, requests)
}

fn mcp_session_with(dir: Option<&std::path::Path>, home: Option<&std::path::Path>, requests: &[Value]) -> Vec<Value> {
    let mut cmd = Command::new(almide());
    git_host::shared().env(&mut cmd);
    if let Some(d) = dir {
        cmd.current_dir(d);
    }
    if let Some(h) = home {
        cmd.env("HOME", h);
    }
    let mut child = cmd
        .arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn almide mcp");
    {
        let stdin = child.stdin.as_mut().expect("stdin");
        for r in requests {
            writeln!(stdin, "{}", r).expect("write request");
        }
    }
    let out = child.wait_with_output().expect("wait for almide mcp");
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    stdout
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            serde_json::from_str(l).unwrap_or_else(|e| {
                panic!("non-JSON line on the MCP stdout stream ({}): {:?}", e, l)
            })
        })
        .collect()
}

fn init() -> Value {
    json!({"jsonrpc":"2.0","id":1,"method":"initialize",
           "params":{"protocolVersion":"2025-06-18","capabilities":{},
                     "clientInfo":{"name":"mcp_test","version":"1"}}})
}

fn call(id: i64, name: &str, arguments: Value) -> Value {
    json!({"jsonrpc":"2.0","id":id,"method":"tools/call",
           "params":{"name":name,"arguments":arguments}})
}

/// The tool's payload: `content[0].text` is a JSON document by construction —
/// that IS the structured result, and parsing it here is the same step a client
/// takes.
fn payload(response: &Value) -> Value {
    assert_eq!(response["result"]["isError"], false, "tool reported an error: {}", response);
    let text = response["result"]["content"][0]["text"].as_str().expect("text content");
    serde_json::from_str(text).expect("tool payload is JSON")
}

fn write_temp(dir: &std::path::Path, name: &str, source: &str) -> String {
    let path = dir.join(name);
    std::fs::write(&path, source).expect("write fixture");
    path.to_string_lossy().to_string()
}

#[test]
fn initialize_reports_tools_capability_and_server_identity() {
    let responses = mcp_session(&[init()]);
    let r = &responses[0];
    assert_eq!(r["jsonrpc"], "2.0");
    assert_eq!(r["result"]["serverInfo"]["name"], "almide");
    assert_eq!(r["result"]["serverInfo"]["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(r["result"]["protocolVersion"], "2025-06-18");
    assert!(r["result"]["capabilities"]["tools"].is_object());
}

#[test]
fn tools_list_is_the_six_named_tools_and_only_the_test_runners_declare_a_side_effect() {
    let responses = mcp_session(&[init(), json!({"jsonrpc":"2.0","id":2,"method":"tools/list"})]);
    let tools = responses[1]["result"]["tools"].as_array().expect("tools");
    let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(
        names,
        vec!["almide_check", "almide_test", "almide_api", "almide_explain", "almide_fmt_check", "almide_survive"]
    );
    for t in tools {
        assert!(t["inputSchema"]["properties"].is_object(), "{}", t["name"]);
        let read_only = t["annotations"]["readOnlyHint"].as_bool().unwrap_or(false);
        assert_eq!(read_only, t["name"] != "almide_test" && t["name"] != "almide_survive", "{}", t["name"]);
    }
}

/// `almide_survive` (#2147): the edit reaches the CLI over stdin, the report
/// comes back verbatim, and the file on disk is untouched.
#[test]
fn survive_reports_the_delta_of_an_edit_without_writing_it() {
    let dir = tempfile::tempdir().unwrap();
    let before = "fn label(n: Int) -> String = n\n";
    let file = write_temp(dir.path(), "label.almd", before);
    let responses = mcp_session_in(dir.path(), &[
        init(),
        call(2, "almide_survive", json!({
            "file": file,
            "edit": "fn label(n: Int) -> String = int.to_string(n)\n",
        })),
    ]);
    let report = payload(&responses[1]);
    assert_eq!(report["schema_version"], 1, "{}", report);
    assert_eq!(report["survives"], true, "{}", report);
    assert_eq!(report["edit"]["kind"], "full_text", "{}", report);
    let fixed = report["check"]["newly_fixed"].as_array().expect("newly_fixed");
    assert_eq!(fixed.len(), 1, "{}", report);
    assert_eq!(fixed[0]["before"]["code"], "E001", "{}", report);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), before, "almide_survive wrote the file");
}

#[test]
fn check_returns_structured_diagnostics_with_a_fix_snippet() {
    let dir = tempfile::tempdir().unwrap();
    let file = write_temp(
        dir.path(),
        "bad.almd",
        "fn add(a: Int, b: Int) -> Int = a + b\n\nfn main() -> Unit = {\n  print(add(1, 2))\n}\n",
    );
    let responses = mcp_session_in(dir.path(), &[init(), call(2, "almide_check", json!({"file": file}))]);
    let out = payload(&responses[1]);
    assert_eq!(out["ok"], false);
    assert!(out["errors"].as_u64().unwrap() >= 1, "{}", out);
    let d = &out["diagnostics"][0];
    // `print` is not a function in Almide; the diagnostic must arrive as
    // fields — code, position, and an applicable suggestion — not as prose.
    assert_eq!(d["code"], "E002");
    assert_eq!(d["level"], "error");
    assert_eq!(d["line"], 4);
    assert_eq!(d["try"], "println");
    assert!(d["try_replace"]["line"].is_number(), "{}", d);
}

#[test]
fn check_on_a_clean_file_is_ok_with_no_diagnostics() {
    let dir = tempfile::tempdir().unwrap();
    let file = write_temp(dir.path(), "ok.almd", "fn add(a: Int, b: Int) -> Int = a + b\n");
    let responses = mcp_session_in(dir.path(), &[init(), call(2, "almide_check", json!({"file": file}))]);
    let out = payload(&responses[1]);
    assert_eq!(out["ok"], true, "{}", out);
    assert_eq!(out["errors"], 0);
    assert_eq!(out["diagnostics"].as_array().unwrap().len(), 0);
}

/// A file where no top-level declaration parses used to leave `check --json`
/// with nothing on stdout and a human-formatted error on stderr — the most
/// common LLM mistake was the one class the structured flag did not cover.
#[test]
fn json_check_reports_a_total_parse_failure_as_json() {
    let dir = tempfile::tempdir().unwrap();
    // Missing `=` before the body: the whole file fails to parse.
    let file = write_temp(dir.path(), "syntax.almd", "fn greet(n: String) -> String {\n  n\n}\n");
    let out = Command::new(almide())
        .args(["check", &file, "--json"])
        .output()
        .expect("almide check --json");
    let stdout = String::from_utf8_lossy(&out.stdout);
    // #4590: one envelope line; the rows are its `diagnostics` array.
    let envelope: Value = serde_json::from_str(stdout.trim())
        .unwrap_or_else(|e| panic!("no JSON envelope emitted ({e}); stderr: {}", String::from_utf8_lossy(&out.stderr)));
    assert_eq!(envelope["ok"], false, "{envelope}");
    let d: Value = envelope["diagnostics"][0].clone();
    assert!(d.is_object(), "no diagnostic row emitted: {envelope}");
    assert_eq!(d["level"], "error");
    assert_eq!(d["line"], 1);
    assert!(d["message"].as_str().unwrap().contains("Missing '='"), "{}", d);
    // Unchanged gate: a file that did not parse still exits 1, so a harness
    // that reads the exit code does not silently flip to success.
    assert_eq!(out.status.code(), Some(1));

    // Same file through MCP: structured, and honestly marked not-ok.
    let responses = mcp_session_in(dir.path(), &[init(), call(2, "almide_check", json!({"file": file}))]);
    let payload = payload(&responses[1]);
    assert_eq!(payload["ok"], false);
    assert_eq!(payload["diagnostics"][0]["line"], 1);
}

#[test]
fn api_lists_stdlib_signatures() {
    let responses = mcp_session(&[
        init(),
        call(2, "almide_api", json!({"target": "@stdlib/string", "filter": "trim"})),
    ]);
    let out = payload(&responses[1]);
    assert_eq!(out["outline"]["module"], "string");
    assert_eq!(out["outline"]["source"], "stdlib");
    let fns = out["outline"]["functions"].as_array().expect("functions");
    let names: Vec<&str> = fns.iter().map(|f| f["name"].as_str().unwrap()).collect();
    assert!(names.contains(&"trim"), "{:?}", names);
    let trim = fns.iter().find(|f| f["name"] == "trim").unwrap();
    assert_eq!(trim["ret"], "String");
    assert_eq!(trim["params"][0]["ty"], "String");
}

#[test]
fn api_on_a_broken_file_is_a_tool_error_that_says_what_to_do() {
    let dir = tempfile::tempdir().unwrap();
    let file = write_temp(dir.path(), "broken.almd", "fn f() -> Int = \"nope\"\n");
    let responses = mcp_session_in(dir.path(), &[init(), call(2, "almide_api", json!({"target": file}))]);
    assert_eq!(responses[1]["result"]["isError"], true);
    let text = responses[1]["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("almide_check"), "{}", text);
}

#[test]
fn explain_returns_the_reference_page() {
    let responses = mcp_session(&[init(), call(2, "almide_explain", json!({"code": "e001"}))]);
    let out = payload(&responses[1]);
    assert_eq!(out["code"], "E001");
    assert!(out["doc"].as_str().unwrap().contains("E001"), "{}", out["doc"]);
}

#[test]
fn fmt_check_json_reports_drift_and_keeps_the_gate_exit_code() {
    let dir = tempfile::tempdir().unwrap();
    let messy = write_temp(dir.path(), "messy.almd", "fn f(a: Int) -> Int =     a  +  1\n");
    let tidy = write_temp(dir.path(), "tidy.almd", "fn f(a: Int) -> Int = a + 1\n");

    let out = Command::new(almide()).args(["fmt", "--check", "--json", &messy]).output().unwrap();
    let report: Value = serde_json::from_str::<Value>(String::from_utf8_lossy(&out.stdout).trim()).unwrap()["result"].clone();
    assert_eq!(report["ok"], false);
    assert_eq!(report["checked"], 1);
    assert_eq!(report["unformatted"].as_array().unwrap().len(), 1);
    assert_eq!(out.status.code(), Some(1), "--json keeps --check's gate semantics");
    // The gate must not have rewritten the file it was only asked to inspect.
    assert_eq!(std::fs::read_to_string(&messy).unwrap(), "fn f(a: Int) -> Int =     a  +  1\n");

    let out = Command::new(almide()).args(["fmt", "--check", "--json", &tidy]).output().unwrap();
    let report: Value = serde_json::from_str::<Value>(String::from_utf8_lossy(&out.stdout).trim()).unwrap()["result"].clone();
    assert_eq!(report["ok"], true);
    assert_eq!(out.status.code(), Some(0));

    // Same answer through MCP.
    let responses = mcp_session_in(dir.path(), &[init(), call(2, "almide_fmt_check", json!({"paths": [messy]}))]);
    let out = payload(&responses[1]);
    assert_eq!(out["report"]["ok"], false);
    assert_eq!(out["exit_code"], 1);
}

#[test]
fn protocol_errors_are_distinguished_from_tool_errors() {
    let responses = mcp_session(&[
        init(),
        json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
        json!({"jsonrpc":"2.0","id":2,"method":"resources/list"}),
        call(3, "almide_deploy", json!({})),
        json!({"jsonrpc":"2.0","id":4,"method":"ping"}),
    ]);
    // The notification produced no response, so ids run 1, 2, 3, 4 over four
    // response lines.
    assert_eq!(responses.len(), 4, "{:?}", responses);
    assert_eq!(responses[1]["error"]["code"], -32601, "unadvertised method");
    assert_eq!(responses[2]["result"]["isError"], true, "unknown tool is a tool error");
    assert_eq!(responses[3]["result"], json!({}), "ping");
}

/// The error text of a tool call that must fail.
fn tool_error(response: &Value) -> String {
    assert_eq!(response["result"]["isError"], true, "expected a tool error: {}", response);
    response["result"]["content"][0]["text"].as_str().expect("text content").to_string()
}

/// #4178: `"path": "--update-snapshots"` reached `almide test` as the flag
/// and rewrote the failing test's expected snapshot. A tool argument is a
/// path, never a flag: the call is refused and the file stays byte-identical.
/// Control: the same tool with a real path runs and reports the mismatch.
#[test]
fn a_flag_shaped_test_path_is_refused_and_the_snapshot_is_untouched() {
    let dir = tempfile::tempdir().unwrap();
    let source = "import testing\ntest \"snap\" { testing.assert_snapshot(\"actual\", \"expected\") }\n";
    let file = write_temp(dir.path(), "snap_test.almd", source);
    let responses = mcp_session_in(dir.path(), &[
        init(),
        call(2, "almide_test", json!({"path": "--update-snapshots"})),
        call(3, "almide_test", json!({"path": "--no-check"})),
        call(4, "almide_test", json!({"path": "snap_test.almd", "run": "--update-snapshots"})),
        call(5, "almide_test", json!({"path": "snap_test.almd"})),
    ]);
    for r in &responses[1..3] {
        assert!(tool_error(r).contains("never a flag"), "{}", r);
    }
    assert_eq!(std::fs::read_to_string(&file).unwrap(), source, "a tool argument rewrote the snapshot");
    // A flag-shaped `run` filter is the filter's VALUE: no test matches it.
    let filtered = payload(&responses[3]);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), source, "a `run` filter rewrote the snapshot: {}", filtered);
    let ran = payload(&responses[4]);
    assert_eq!(ran["ok"], false, "{}", ran);
    assert_eq!(ran["files_failed"], 1, "{}", ran);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), source);
}

/// #4178: paths are confined to the project the server serves. `..`, an
/// absolute path elsewhere, a symlink out of the root and a `cwd` outside it
/// are all refused before the child runs, so neither a file's first token
/// nor its existence leaks. Control: a path inside the root is checked.
#[test]
fn paths_outside_the_project_root_are_refused() {
    let outer = tempfile::tempdir().unwrap();
    let project = outer.path().join("project");
    let outside = outer.path().join("outside");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    let secret = write_temp(&outside, "env.almd", "AWS_SECRET = hunter2\n");
    write_temp(&project, "ok.almd", "fn add(a: Int, b: Int) -> Int = a + b\n");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&outside, project.join("link")).unwrap();
    let responses = mcp_session_in(&project, &[
        init(),
        call(2, "almide_check", json!({"file": "../outside/env.almd"})),
        call(3, "almide_check", json!({"file": secret})),
        call(4, "almide_check", json!({"file": "ok.almd", "cwd": outside.to_string_lossy()})),
        call(5, "almide_check", json!({"file": "../outside/missing.almd"})),
        call(6, "almide_fmt_check", json!({"paths": ["ok.almd", "../outside"]})),
        call(7, "almide_api", json!({"target": "../outside/env.almd"})),
        call(8, "almide_check", json!({"file": "ok.almd"})),
        call(9, "almide_check", json!({"file": "link/env.almd"})),
    ]);
    for r in responses[1..7].iter().chain(responses.get(8)) {
        let e = tool_error(r);
        assert!(e.contains("outside the project root"), "{}", e);
        assert!(!e.contains("AWS_SECRET") && !e.contains("hunter2"), "the refusal leaked the file: {}", e);
    }
    let ok = payload(&responses[7]);
    assert_eq!(ok["ok"], true, "{}", ok);
}

/// #4179: `almide_check` is annotated read-only and offline, so its child
/// resolves dependencies from the cache only: a git dependency that is not
/// cached is an error, nothing is cloned under `$HOME/.almide/cache`, and
/// `almide.lock` is not written. Control: a plain `almide check` in the same
/// project fetches the dependency and writes the lock.
#[test]
fn check_never_fetches_or_writes_the_lock() {
    let root = tempfile::tempdir().unwrap();
    let repo = root.path().join("repo");
    let home = root.path().join("home");
    let app = root.path().join("app");
    for d in [&repo.join("src"), &home, &app] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::fs::write(repo.join("almide.toml"), "[package]\nname = \"dep\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = [\"IO.stdout\"]\n").unwrap();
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
            "[package]\nname = \"mcp_offline_probe\"\nversion = \"0.1.0\"\n\n[dependencies]\ndep = {{ git = \"{}\", tag = \"v0.1.0\" }}\n\n[permissions]\nallow = [\"IO.stdout\"]\n",
            git_host::shared().url_of(&repo)
        ),
    )
    .unwrap();
    std::fs::write(app.join("main.almd"), "effect fn main() -> Unit = println(\"x\")\n").unwrap();
    let cache = home.join(".almide").join("cache");
    let cloned = || std::fs::read_dir(&cache).map(|mut d| d.next().is_some()).unwrap_or(false);

    let responses = mcp_session_with(Some(&app), Some(&home), &[
        init(),
        call(2, "almide_check", json!({"file": "main.almd"})),
    ]);
    let text = responses[1]["result"]["content"][0]["text"].as_str().unwrap_or_default().to_string();
    assert!(!app.join("almide.lock").exists(), "almide_check wrote almide.lock: {}", text);
    assert!(!cloned(), "almide_check cloned into the dependency cache: {}", text);
    assert!(text.contains("not fetched yet"), "an uncached dependency must be reported, not fetched: {}", text);

    let mut cmd = Command::new(almide());
    cmd.args(["check", "main.almd"]).current_dir(&app).env("HOME", &home);
    let control = git_host::shared().env(&mut cmd).output().expect("run almide check");
    assert!(
        app.join("almide.lock").exists() && cloned(),
        "control: a plain `almide check` must fetch and lock (stderr: {})",
        String::from_utf8_lossy(&control.stderr)
    );
}
