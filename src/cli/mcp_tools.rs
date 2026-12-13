use serde_json::{json, Value};

struct CliRun {
    exit_code: i32,
    stdout: String,
    stderr: String,
}

fn run_cli(args: &[String], cwd: Option<&std::path::Path>) -> Result<CliRun, String> {
    run_cli_with_stdin(args, cwd, None)
}

fn run_cli_with_stdin(args: &[String], cwd: Option<&std::path::Path>, stdin: Option<&str>) -> Result<CliRun, String> {
    use std::io::Write;
    let exe = std::env::current_exe()
        .map_err(|e| format!("cannot locate the almide binary: {}", e))?;
    let mut cmd = std::process::Command::new(exe);
    cmd.arg("--raw-json");
    if let Some(allowed) = almide_base::env::lock_allowances() {
        cmd.arg("--lock-switches");
        for name in allowed {
            cmd.arg("--allow-switch").arg(name);
        }
    }
    cmd.args(args)
        .env("ALMIDE_DEPS_CACHE_ONLY", "1")
        .stdin(if stdin.is_some() { std::process::Stdio::piped() } else { std::process::Stdio::null() })
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("failed to run `almide {}`: {}", args.join(" "), e))?;
    if let Some(text) = stdin {
        let mut pipe = child.stdin.take().expect("piped stdin");
        let text = text.to_string();
        std::thread::spawn(move || {
            let _ = pipe.write_all(text.as_bytes());
        });
    }
    let out = child
        .wait_with_output()
        .map_err(|e| format!("failed to run `almide {}`: {}", args.join(" "), e))?;
    Ok(CliRun {
        exit_code: out.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    })
}

fn split_json_lines(text: &str) -> (Vec<Value>, Vec<&str>) {
    let mut parsed = Vec::new();
    let mut other = Vec::new();
    for line in text.lines() {
        if line.trim().is_empty() {
            continue;
        }
        match serde_json::from_str::<Value>(line) {
            Ok(v) if v.is_object() => parsed.push(v),
            _ => other.push(line),
        }
    }
    (parsed, other)
}

fn arg_str(args: &Value, key: &str) -> Option<String> {
    args.get(key)?.as_str().map(|s| s.to_string())
}

fn require_str(args: &Value, key: &str) -> Result<String, String> {
    arg_str(args, key).ok_or_else(|| format!("missing required argument `{}` (string)", key))
}

fn arg_strs(args: &Value, key: &str) -> Vec<String> {
    args.get(key)
        .and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect())
        .unwrap_or_default()
}

fn tail(text: &str, limit: usize) -> (String, bool) {
    if text.len() <= limit {
        return (text.to_string(), false);
    }
    let start = text.len() - limit;
    let cut = text
        .char_indices()
        .map(|(i, _)| i)
        .find(|i| *i >= start)
        .unwrap_or(text.len());
    (text[cut..].to_string(), true)
}

fn count_level(diags: &[Value], level: &str) -> usize {
    diags
        .iter()
        .filter(|d| d.get("level").and_then(|l| l.as_str()) == Some(level))
        .count()
}

fn with_stderr(obj: &mut Value, run: &CliRun) {
    if !run.stderr.trim().is_empty() {
        let (text, truncated) = tail(run.stderr.trim_end(), 4000);
        obj["stderr_unstructured"] = json!(text);
        if truncated {
            obj["stderr_truncated"] = json!(true);
        }
    }
}

struct Place {
    root: std::path::PathBuf,
    cwd: std::path::PathBuf,
}

fn place(args: &Value) -> Result<Place, String> {
    let root = std::env::current_dir()
        .and_then(|d| d.canonicalize())
        .map_err(|e| format!("cannot resolve the server's project root: {}", e))?;
    let cwd = match arg_str(args, "cwd") {
        None => root.clone(),
        Some(c) => super::project_scope::confined(&root, &root, &c, "cwd")?,
    };
    Ok(Place { root, cwd })
}

fn path_arg(pl: &Place, p: &str, key: &str) -> Result<String, String> {
    super::project_scope::confined(&pl.root, &pl.cwd, p, key)?;
    Ok(p.to_string())
}

fn flag_eq(flag: &str, value: &str) -> String {
    format!("{}={}", flag, value)
}

fn tool_check(args: &Value) -> Result<Value, String> {
    let file = require_str(args, "file")?;
    let pl = place(args)?;
    let target = path_arg(&pl, &file, "file")?;
    let mut argv: Vec<String> = vec!["check".into(), "--json".into()];
    match arg_str(args, "target").as_deref() {
        None => {}
        Some("wasm") => argv.extend(["--target".to_string(), "wasm".to_string()]),
        Some(other) => return Err(format!("almide_check: unknown target `{other}` (the one target it checks is `wasm`)")),
    }
    argv.extend(["--".to_string(), target]);
    let run = run_cli(&argv, Some(&pl.cwd))?;
    let (diagnostics, unparsed) = split_json_lines(&run.stdout);
    let errors = count_level(&diagnostics, "error");
    let warnings = count_level(&diagnostics, "warning");
    let mut obj = json!({
        "file": file,
        "ok": errors == 0 && run.exit_code == 0,
        "errors": errors,
        "warnings": warnings,
        "diagnostics": diagnostics,
        "exit_code": run.exit_code,
    });
    if !unparsed.is_empty() {
        obj["stdout_unstructured"] = json!(unparsed.join("\n"));
    }
    with_stderr(&mut obj, &run);
    Ok(obj)
}

fn tool_test(args: &Value) -> Result<Value, String> {
    let pl = place(args)?;
    let mut argv: Vec<String> = vec!["test".into(), "--json".into()];
    if let Some(filter) = arg_str(args, "run") {
        argv.push(flag_eq("--run", &filter));
    }
    if let Some(path) = arg_str(args, "path") {
        argv.push("--".into());
        argv.push(path_arg(&pl, &path, "path")?);
    }
    let run = run_cli(&argv, Some(&pl.cwd))?;
    let (rows, other) = split_json_lines(&run.stdout);
    let files: Vec<Value> = rows.into_iter().filter(|v| v.get("file").is_some()).collect();
    let passed = files.iter().filter(|v| v.get("status").and_then(|s| s.as_str()) == Some("pass")).count();
    let failed = files.len() - passed;
    let raw = format!("{}\n{}", other.join("\n"), run.stderr);
    let (raw, truncated) = tail(raw.trim(), 8000);
    Ok(json!({
        "ok": failed == 0 && run.exit_code == 0,
        "files_passed": passed,
        "files_failed": failed,
        "files": files,
        "exit_code": run.exit_code,
        "runner_output_unstructured": raw,
        "runner_output_truncated": truncated,
        "note": "per-file status is structured; per-test expected/found is not (#1313) — read runner_output_unstructured for failure detail",
    }))
}

fn tool_api(args: &Value) -> Result<Value, String> {
    let target = require_str(args, "target")?;
    let pl = place(args)?;
    let mut argv: Vec<String> = vec!["query".into()];
    if target == "@stdlib" {
        argv.push("stdlib".into());
        argv.push("--json".into());
        if let Some(modules) = arg_str(args, "modules") {
            argv.push(flag_eq("--modules", &modules));
        }
    } else {
        argv.push("outline".into());
        argv.push("--json".into());
        if let Some(filter) = arg_str(args, "filter") {
            argv.push(flag_eq("--filter", &filter));
        }
        argv.push("--".into());
        argv.push(match target.strip_prefix("@stdlib/") {
            Some(m) if !m.is_empty() && m.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.') => target.clone(),
            Some(_) => return Err(format!("`{}` is not a stdlib module name", target)),
            None => path_arg(&pl, &target, "target")?,
        });
    }
    let run = run_cli(&argv, Some(&pl.cwd))?;
    if run.exit_code != 0 {
        return Err(format!(
            "{}\n(hint: a file target must type-check first — call almide_check on it)",
            run.stderr.trim()
        ));
    }
    let outline: Value = serde_json::from_str(run.stdout.trim())
        .map_err(|e| format!("almide query emitted output this server could not parse as JSON: {}", e))?;
    Ok(json!({ "target": target, "outline": outline }))
}

fn tool_explain(args: &Value) -> Result<Value, String> {
    let code = require_str(args, "code")?;
    if code.is_empty() || !code.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err(format!("`{}` is not a diagnostic code (e.g. E042)", code));
    }
    let pl = place(args)?;
    let run = run_cli(&["explain".into(), "--".into(), code.clone()], Some(&pl.cwd))?;
    if run.exit_code != 0 {
        return Err(run.stderr.trim().to_string());
    }
    Ok(json!({ "code": code.to_uppercase(), "doc": run.stdout }))
}

fn tool_fmt_check(args: &Value) -> Result<Value, String> {
    let pl = place(args)?;
    let mut argv: Vec<String> = vec!["fmt".into(), "--check".into(), "--json".into(), "--".into()];
    for p in arg_strs(args, "paths") {
        argv.push(path_arg(&pl, &p, "paths")?);
    }
    let run = run_cli(&argv, Some(&pl.cwd))?;
    let report: Value = serde_json::from_str(run.stdout.trim()).map_err(|_| {
        format!(
            "almide fmt produced no JSON report (exit {}): {}",
            run.exit_code,
            run.stderr.trim()
        )
    })?;
    let mut obj = json!({ "report": report, "exit_code": run.exit_code });
    with_stderr(&mut obj, &run);
    Ok(obj)
}

fn tool_survive(args: &Value) -> Result<Value, String> {
    let file = require_str(args, "file")?;
    let edit = require_str(args, "edit")?;
    let pl = place(args)?;
    let mut argv: Vec<String> = vec!["apply".into(), "--with".into(), "-".into(), "--dry-run".into(), "--json".into()];
    if let Some(kind) = arg_str(args, "kind") {
        if !matches!(kind.as_str(), "auto" | "patch" | "text") {
            return Err(format!("`kind` = `{}` is not one of auto, patch, text", kind));
        }
        argv.push(flag_eq("--as", &kind));
    }
    argv.push("--".into());
    argv.push(path_arg(&pl, &file, "file")?);
    let run = run_cli_with_stdin(&argv, Some(&pl.cwd), Some(&edit))?;
    let report: Value = serde_json::from_str(run.stdout.trim()).map_err(|_| {
        format!("almide apply --dry-run produced no JSON report (exit {}): {}", run.exit_code, run.stderr.trim())
    })?;
    if let Some(e) = report.get("error").and_then(|e| e.as_str()) {
        return Err(e.to_string());
    }
    Ok(report)
}

/// Dispatch a `tools/call`. `Err` becomes an MCP tool error (`isError: true`),
/// which is what an agent should see for "the compiler said no" — as opposed to
/// a protocol error, which means the request itself was malformed.
pub fn call(name: &str, args: &Value) -> Result<Value, String> {
    match name {
        "almide_check" => tool_check(args),
        "almide_test" => tool_test(args),
        "almide_api" => tool_api(args),
        "almide_explain" => tool_explain(args),
        "almide_fmt_check" => tool_fmt_check(args),
        "almide_survive" => tool_survive(args),
        _ => Err(format!(
            "unknown tool `{}` — call tools/list for the catalog",
            name
        )),
    }
}

fn obj_schema(props: Value, required: Value) -> Value {
    json!({ "type": "object", "properties": props, "required": required })
}

fn read_only() -> Value {
    json!({ "readOnlyHint": true, "idempotentHint": true, "openWorldHint": false })
}

fn cwd_prop() -> Value {
    json!({ "type": "string", "description": "Directory to run in, inside the project root (defaults to the server's cwd, which is the root). Use the project root so almide.toml is found." })
}

fn tool_check_def() -> Value {
    json!({
        "name": "almide_check",
        "title": "Type-check an Almide file",
        "description": "Type-check one .almd file and return the compiler's structured diagnostics: {level, code, message, hint, here, try, try_replace, file, line, col, end_col}. `try` is a copy-pasteable fix snippet and `try_replace` is the span it replaces. Nothing is written. Runs `almide check --json`.",
        "inputSchema": obj_schema(
            json!({
                "file": { "type": "string", "description": "Path to the .almd file to check" },
                "target": { "type": "string", "enum": ["wasm"], "description": "Also judge this compile target: `wasm` reports what the wasm target refuses (E081 unavailable fn, E082 shape) at check time" },
                "cwd": cwd_prop(),
            }),
            json!(["file"]),
        ),
        "annotations": read_only(),
    })
}

fn tool_test_def() -> Value {
    json!({
        "name": "almide_test",
        "title": "Run Almide tests",
        "description": "Run the .almd test blocks under a path and return per-file pass/fail plus the runner's raw output for failures. COMPILES AND EXECUTES the tests (writes build artifacts under target/, never edits sources) and can take minutes on a cold cache. Runs `almide test --json`.",
        "inputSchema": obj_schema(
            json!({
                "path": { "type": "string", "description": "File or directory (default: recursive from cwd)" },
                "run": { "type": "string", "description": "Only run tests whose name matches this substring" },
                "cwd": cwd_prop(),
            }),
            json!([]),
        ),
        "annotations": json!({ "readOnlyHint": false, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false }),
    })
}

fn tool_api_def() -> Value {
    json!({
        "name": "almide_api",
        "title": "List the API surface of a module",
        "description": "List every public declaration with its exact signature — use this instead of guessing a stdlib name or grepping. `target` is a .almd path, `@stdlib/<module>` (e.g. @stdlib/string), or `@stdlib` for a snapshot of the core modules. Runs `almide query outline --json` / `almide query stdlib --json`.",
        "inputSchema": obj_schema(
            json!({
                "target": { "type": "string", "description": "A .almd file path, `@stdlib/<module>`, or `@stdlib`" },
                "filter": { "type": "string", "description": "Keep only names containing this substring (file / single-module targets)" },
                "modules": { "type": "string", "description": "Comma-separated module list for the `@stdlib` snapshot (default: string,list,int,option,result,map,set)" },
                "cwd": cwd_prop(),
            }),
            json!(["target"]),
        ),
        "annotations": read_only(),
    })
}

fn tool_explain_def() -> Value {
    json!({
        "name": "almide_explain",
        "title": "Explain a diagnostic code",
        "description": "Return the reference page for a diagnostic code (e.g. E042) — what it means, why it fires, and the sanctioned fix. Pair it with the `code` field of an almide_check diagnostic. Runs `almide explain <CODE>`.",
        "inputSchema": obj_schema(
            json!({ "code": { "type": "string", "description": "Diagnostic code, e.g. E001" } }),
            json!(["code"]),
        ),
        "annotations": read_only(),
    })
}

fn tool_fmt_check_def() -> Value {
    json!({
        "name": "almide_fmt_check",
        "title": "Check formatting",
        "description": "Report which .almd files are not canonically formatted. Read-only: it never rewrites a file — run `almide fmt <path>` in a shell to apply. Runs `almide fmt --check --json`.",
        "inputSchema": obj_schema(
            json!({
                "paths": { "type": "array", "items": { "type": "string" }, "description": "Files or directories (default: src/**/*.almd)" },
                "cwd": cwd_prop(),
            }),
            json!([]),
        ),
        "annotations": read_only(),
    })
}

fn tool_survive_def() -> Value {
    json!({
        "name": "almide_survive",
        "title": "Judge an edit before writing it",
        "description": "Apply a proposed edit IN MEMORY and report what it would change: check diagnostics, the tests that reach the file, and its contract fixtures, each bucketed {unchanged, newly_broken, newly_fixed, removed}, plus `survives` (no newly broken error, test or contract, no removed test or contract, and no test hollowed to assertions that read nothing). `edit` is a unified diff or the file's full new text. The file is never written; like almide_test it compiles and runs tests (build artifacts under the system temp dir). Runs `almide apply --with - --dry-run --json`.",
        "inputSchema": obj_schema(
            json!({
                "file": { "type": "string", "description": "The .almd file the edit is to" },
                "edit": { "type": "string", "description": "A unified diff against the file, or the file's complete new text" },
                "kind": { "type": "string", "enum": ["auto", "patch", "text"], "description": "How to read `edit` (default auto: a diff if it starts `--- ` or `@@ `)" },
                "cwd": cwd_prop(),
            }),
            json!(["file", "edit"]),
        ),
        "annotations": json!({ "readOnlyHint": false, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false }),
    })
}

/// The `tools/list` catalog. Six tools, each one a surface the CLI already
/// answers in a machine-readable form.
pub fn catalog() -> Value {
    json!([
        tool_check_def(),
        tool_test_def(),
        tool_api_def(),
        tool_explain_def(),
        tool_fmt_check_def(),
        tool_survive_def(),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_entries_are_well_formed() {
        let tools = catalog();
        let tools = tools.as_array().expect("catalog is an array");
        assert_eq!(tools.len(), 6, "keep the tool count small and deliberate");
        for t in tools {
            let name = t["name"].as_str().expect("name");
            assert!(name.starts_with("almide_"), "{} is not namespaced", name);
            assert!(!t["description"].as_str().unwrap_or("").is_empty());
            assert_eq!(t["inputSchema"]["type"], "object", "{}", name);
            assert!(t["inputSchema"]["properties"].is_object(), "{}", name);
            assert!(t["annotations"].is_object(), "{}", name);
        }
    }

    #[test]
    fn only_the_tools_that_run_tests_declare_a_side_effect() {
        let tools = catalog();
        for t in tools.as_array().unwrap() {
            let read_only = t["annotations"]["readOnlyHint"].as_bool().unwrap_or(false);
            let expect_read_only = t["name"] != "almide_test" && t["name"] != "almide_survive";
            assert_eq!(read_only, expect_read_only, "{}", t["name"]);
        }
    }

    #[test]
    fn unknown_tool_is_a_tool_error_not_a_panic() {
        let e = call("almide_deploy", &json!({})).unwrap_err();
        assert!(e.contains("unknown tool"), "{}", e);
    }

    #[test]
    fn missing_required_argument_is_reported_by_name() {
        let e = call("almide_check", &json!({})).unwrap_err();
        assert!(e.contains("`file`"), "{}", e);
    }

    #[test]
    fn non_json_lines_are_kept_apart_from_parsed_ones() {
        let (parsed, other) = split_json_lines("{\"a\":1}\nplain text\n\n{\"b\":2}\n");
        assert_eq!(parsed.len(), 2);
        assert_eq!(other, vec!["plain text"]);
    }

    #[test]
    fn tail_keeps_the_end_and_flags_the_cut() {
        let (text, truncated) = tail("abcdef", 3);
        assert_eq!((text.as_str(), truncated), ("def", true));
        let (text, truncated) = tail("ab", 3);
        assert_eq!((text.as_str(), truncated), ("ab", false));
    }
}
