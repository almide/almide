#![recursion_limit = "512"]

//! Re-export map: `almide::module::*` paths resolve to the actual crates.
//! No stub files — just module aliases.

pub use almide_base::intern;
pub use almide_base::diagnostic;

pub mod diagnostic_render;

pub use almide_lang::ast;
pub use almide_lang::lexer;
pub use almide_lang::parser;
pub use almide_lang::stdlib_info;
pub use almide_lang::time_units;

pub use almide_ir as ir;

pub use almide_codegen as codegen;

pub use almide_frontend::check;
pub use almide_frontend::canonicalize;
pub use almide_frontend::lower;
pub use almide_frontend::ir_link;
pub use almide_frontend::import_table;
pub use almide_frontend::stdlib;
pub use almide_frontend::media_owners;
pub use almide_frontend::lint_shebang;

pub use almide_optimize::optimize;
pub use almide_optimize::mono;

pub use almide_wasi as wasi;

pub use almide_interp as interp;

pub use almide_tools::fmt;
pub use almide_tools::regroup;
pub use almide_tools::interface;
pub use almide_tools::almdi;

pub mod types {
    pub use almide_lang::types::*;
    pub use almide_frontend::types::{TypeEnv, TypeMap};
}

pub mod project;
pub mod cargo_cfg;
pub mod wasm_leg;
pub mod wasm_route;
pub mod serve_export;
pub mod project_fetch;
mod published_locks;
pub mod ledger;
pub mod native_grant;
pub mod certificate_gate_native;
pub mod media_grant;
pub mod trust;
pub mod git_source;
pub mod package_tree;
pub mod package_evidence;
pub mod review;
pub mod review_signature;
pub mod review_trust;
pub mod review_unsafe;
#[cfg(any(unix, windows))]
pub mod sumlog;
pub mod fetch;
pub mod resolve;
pub mod source_overlay;
pub mod effect_value_gate;
pub mod certificate_gate;

pub const WASM_WALL_MARKER: &str = "wall: ";

pub fn out(s: &str) { println!("{}", sink_text(s)); }
pub fn out_no_nl(s: &str) { print!("{}", sink_text(s)); }
pub fn err(s: &str) { eprintln!("{}", sink_text(s)); }
pub fn err_no_nl(s: &str) { eprint!("{}", sink_text(s)); }

fn sink_text(s: &str) -> std::borrow::Cow<'_, str> {
    let escaped = almide_base::echo::visible(s);
    if matches!(escaped, std::borrow::Cow::Borrowed(_)) {
        return escaped;
    }
    if serde_json::from_str::<serde_json::Value>(s).is_ok() {
        return almide_base::echo::json_visible(s);
    }
    escaped
}

/// One JSON document as a line on stdout (`--json`, MCP), every hidden
/// character inside its strings written as its JSON `\uXXXX` escape
/// (`echo::json_visible`), so the document still parses to what it said. An
/// error writing it (the client closed the pipe) is returned, not a panic.
pub fn out_json_line(json: &str) -> std::io::Result<()> {
    use std::io::Write as _;
    let mut o = std::io::stdout().lock();
    writeln!(o, "{}", almide_base::echo::json_visible(json))?;
    o.flush()
}

/// One LSP base-protocol frame on stdout: the header and the JSON body, the
/// body passed through `echo::json_visible` before its length is taken.
pub fn out_lsp_frame(json: &str) -> std::io::Result<()> {
    use std::io::Write as _;
    let body = almide_base::echo::json_visible(json);
    let mut o = std::io::stdout().lock();
    write!(o, "Content-Length: {}\r\n\r\n{}", body.len(), body)?;
    o.flush()
}

/// Flush the sink's stdout (a prompt written with [`out_no_nl`]).
pub fn flush_out() {
    use std::io::Write as _;
    let _ = std::io::stdout().flush();
    let _ = std::io::stderr().flush();
}

/// Is the sink's stderr a terminal (the renderer colours only then)?
pub fn stderr_is_terminal() -> bool {
    use std::io::IsTerminal as _;
    std::io::stderr().is_terminal()
}

/// The byte-exact relay of what a USER PROGRAM wrote — `almide run --target
/// wasm` replaying the embedded host's captured stdout and stderr. That is
/// the program's output, which every target writes unchanged (the
/// cross-target contracts compare it byte for byte), not text the compiler
/// echoes; it is the one write that does not pass `echo::visible`.
pub fn relay_program_output(stdout: &str, stderr: &str) {
    use std::io::Write as _;
    print!("{stdout}");
    eprint!("{stderr}");
    let _ = std::io::stdout().flush();
}
