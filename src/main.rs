#[cfg(not(feature = "embedded-host"))]
compile_error!("the `almide` binary requires the `embedded-host` feature (default); only the library builds without it");

#[cfg(target_env = "musl")]
#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

mod cli;
mod cli_args;
mod compile_driver;
mod dispatch;

pub use almide::{
    ast, canonicalize, check, codegen, diagnostic, diagnostic_render, fmt,
    import_table, intern, ir, lexer, lower, mono, optimize,
    parser, project, project_fetch, native_grant, media_grant, media_owners, trust, resolve, stdlib, types,
    git_source, review,
    out, out_no_nl, err, err_no_nl, out_json_line, out_lsp_frame, relay_program_output, flush_out, stderr_is_terminal, WASM_WALL_MARKER,
};

use compile_driver::{parse_file, try_compile, register_versioned_module_names, try_compile_pending, codegen_metered};

pub(crate) static SUPPRESS_WARNINGS: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

fn warnings_suppressed() -> bool {
    SUPPRESS_WARNINGS.load(std::sync::atomic::Ordering::Relaxed)
}
use clap::Parser;
use cli_args::Cli;
use dispatch::dispatch;

fn find_rustc() -> String {
    if let Err(e) = cli::rustc_floor::require() {
        crate::err(&format!("{e}"));
        std::process::exit(1);
    }
    cli::rustc_floor::locate_rustc()
}

fn collect_almd_files(dir: &std::path::Path, out: &mut Vec<String>) {
    if let Ok(entries) = std::fs::read_dir(dir) {
        let mut entries: Vec<_> = entries.filter_map(|e| e.ok()).collect();
        entries.sort_by_key(|e| e.path());
        for entry in entries {
            let path = entry.path();
            let Ok(kind) = entry.file_type() else { continue };
            if kind.is_dir() {
                if path.file_name().and_then(|n| n.to_str()).is_some_and(cli::project_scope::is_skipped_dir) {
                    continue;
                }
                collect_almd_files(&path, out);
            } else if kind.is_file() && path.extension().map_or(false, |ext| ext == "almd") {
                out.push(path.to_string_lossy().to_string());
            }
        }
    }
}

fn warn_no_verified_deprecated(no_verified: bool) {
    if no_verified && !almide_base::env::flag("ALMIDE_NO_VERIFIED_OK") {
        err(&format!(
            "error: --no-verified (the legacy v0 codegen path) has been removed; the \
             verified renderer is byte-identical where it lowers and falls back to v0 \
             automatically, so the flag should never be needed. If a program genuinely \
             needs it, file an issue: https://github.com/almide/almide/issues"
        ));
        std::process::exit(1);
    }
}

fn resolve_file(file: Option<String>) -> String {
    file.unwrap_or_else(|| {
        if std::path::Path::new("almide.toml").exists() {
            match crate::project::parse_toml(std::path::Path::new("almide.toml")) {
                Err(e) if e.contains("hyphens") => {
                    err(&format!("error: {}", e));
                    std::process::exit(1);
                }
                _ => {}
            }
            for entry in &["src/mod.almd", "src/main.almd"] {
                if std::path::Path::new(entry).exists() {
                    return entry.to_string();
                }
            }
            err(&format!("almide.toml found but no entry point (src/mod.almd or src/main.almd)."));
            err(&format!("Create src/mod.almd (library) or src/main.almd (executable)."));
            std::process::exit(1);
        } else {
            err(&format!("No file specified and no almide.toml found."));
            err(&format!("Run 'almide init' to create a project, or specify a file."));
            std::process::exit(1);
        }
    })
}

include!(concat!(env!("OUT_DIR"), "/diagnostic_docs.rs"));

fn print_error_explanation(code: &str) {
    let code = code.to_ascii_uppercase();
    match DIAGNOSTIC_DOCS.iter().find(|(k, _)| *k == code) {
        Some((_, doc)) => out(doc),
        None => {
            err(&format!("Unknown error code: {}", code));
            std::process::exit(1);
        }
    }
}

const COMPILER_STACK_SIZE: usize = 256 * 1024 * 1024;

pub(crate) fn compiler_stack_size() -> usize {
    match almide_base::env::var("ALMIDE_COMPILER_STACK") {
        Some(v) => v.trim().parse::<usize>().ok().filter(|n| *n > 0).unwrap_or(COMPILER_STACK_SIZE),
        None => COMPILER_STACK_SIZE,
    }
}

fn main() {
    almide_base::env::inherit();
    let child = std::thread::Builder::new()
        .name("almide-main".to_string())
        .stack_size(compiler_stack_size())
        .spawn(run_main)
        .expect("failed to spawn the compiler driver thread");
    if child.join().is_err() {
        std::process::exit(101);
    }
}

fn run_main() {
    cli::PhaseTimer::start();
    crate::diagnostic_render::init_color();
    let raw_args: Vec<std::ffi::OsString> = std::env::args_os().collect();
    let legacy = raw_args.get(1).and_then(|a| a.to_str()).is_some_and(|a| {
        !a.starts_with('-') && (a.ends_with(".almd") || a.ends_with(".json"))
    });
    if legacy {
        let mut new_args = vec![raw_args[0].clone(), "emit".into()];
        new_args.extend_from_slice(&raw_args[1..]);
        let cli = Cli::parse_from(new_args);
        dispatch(cli);
        return;
    }

    let cli = parse_cli(&raw_args);
    dispatch(cli);
}

fn parse_cli(raw_args: &[std::ffi::OsString]) -> Cli {
    match Cli::try_parse_from(raw_args) {
        Ok(cli) => cli,
        Err(e) => {
            use clap::error::ErrorKind;
            let informational = matches!(
                e.kind(),
                ErrorKind::DisplayHelp | ErrorKind::DisplayVersion | ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand
            );
            if informational || !cli::envelope::requested(raw_args) {
                e.exit();
            }
            cli::envelope::fail_now(e.to_string().trim());
        }
    }
}
