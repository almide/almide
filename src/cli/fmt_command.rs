use crate::{parse_file, fmt, out, out_no_nl, err};

fn load_dep_info_for_fmt() -> (Vec<String>, std::collections::HashMap<String, String>) {
    let toml_path = std::path::Path::new("almide.toml");
    if !toml_path.exists() {
        return (vec![], std::collections::HashMap::new());
    }
    let project = match crate::project::parse_toml(toml_path) {
        Ok(p) => p,
        Err(_) => return (vec![], std::collections::HashMap::new()),
    };
    let dep_names: Vec<String> = project.dependencies.iter().map(|d| d.name.clone()).collect();

    let mut submodules = std::collections::HashMap::new();
    let cached = crate::project_fetch::resolve_cached_deps(&project).unwrap_or_default();
    for dep in &project.dependencies {
        if let Some(fd) = cached.iter().find(|f| f.pkg_id.name == dep.name) {
            scan_submodules(&fd.package_dir, &dep.name, &mut submodules);
        }
        let local_dir = std::path::Path::new(&dep.name);
        if local_dir.is_dir() {
            scan_submodules(local_dir, &dep.name, &mut submodules);
        }
    }
    (dep_names, submodules)
}

fn scan_submodules(base_dir: &std::path::Path, pkg_name: &str, out: &mut std::collections::HashMap<String, String>) {
    let src_dir = base_dir.join("src");
    let scan_dir = if src_dir.is_dir() { &src_dir } else { base_dir };
    scan_submodules_recursive(scan_dir, pkg_name, out);
}

fn scan_submodules_recursive(dir: &std::path::Path, prefix: &str, out: &mut std::collections::HashMap<String, String>) {
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(_) => return,
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        let Ok(kind) = entry.file_type() else { continue };
        if kind.is_file() && name.ends_with(".almd") {
            let stem = name.trim_end_matches(".almd");
            if stem == "mod" || stem == "lib" || stem == "main" { continue; }
            let full = format!("{}.{}", prefix, stem);
            out.insert(stem.to_string(), full);
        } else if kind.is_dir() && !name.starts_with('.') {
            let sub_prefix = format!("{}.{}", prefix, name);
            scan_submodules_recursive(&path, &sub_prefix, out);
        }
    }
}

/// What `almide fmt` does with the formatted text, per `docs/specs/cli.md`.
///
/// `Check` and `DryRun` were one `write_back: bool` that printed the formatted text and
/// exited 0 unconditionally, so `almide fmt --check` reported nothing and every CI gate
/// written against it was a no-op (#919). They are distinct in the spec and now in the
/// code: `--check` is the GATE (say which files differ, exit 1), `--dry-run` SHOWS the
/// formatted text without touching the file.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FmtMode {
    /// Format and write the file back (the default).
    Write,
    /// Compare only: report each file that is not already formatted, exit 1 if any is.
    Check,
    /// `Check`, reported as one JSON object on stdout (`--json`). Same gate,
    /// same exit code — the difference is who reads it. Added for the MCP
    /// server (`almide mcp`), which must not parse the human report.
    CheckJson,
    /// Print the formatted text; never write, never fail.
    DryRun,
}

impl FmtMode {
    fn is_check(self) -> bool {
        matches!(self, FmtMode::Check | FmtMode::CheckJson)
    }
}

fn report_fmt_check(mode: FmtMode, total: usize, unformatted: &[String], unreadable: &[String], verify_failed: bool) {
    let ok = unformatted.is_empty() && unreadable.is_empty() && !verify_failed;
    if mode == FmtMode::CheckJson {
        let report = serde_json::json!({
            "checked": total,
            "unformatted": unformatted,
            "unreadable": unreadable,
            "verify_failed": verify_failed,
            "ok": ok,
        });
        out(&format!("{}", report));
        if !ok { std::process::exit(1); }
        return;
    }
    if ok {
        err(&format!("fmt: {} file(s) already formatted", total));
        return;
    }
    for f in unformatted {
        err(&format!("not formatted: {}", f));
    }
    err(&format!(
        "fmt --check: {} of {} file(s) need formatting — run `almide fmt <path>`",
        unformatted.len(),
        total
    ));
    std::process::exit(1);
}

fn write_formatted(file: &str, formatted: &str) -> std::io::Result<()> {
    let path = std::path::Path::new(file);
    if std::fs::symlink_metadata(path)?.file_type().is_symlink() {
        return Err(std::io::Error::other("a symlink: almide fmt rewrites regular files only"));
    }
    let dir = path.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(std::path::Path::new("."));
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let perms = std::fs::metadata(path)?.permissions();
    for k in 0..100u32 {
        let tmp = dir.join(format!(".{name}.almide-fmt-{}-{k}", std::process::id()));
        let mut f = match std::fs::OpenOptions::new().write(true).create_new(true).open(&tmp) {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        };
        let written = std::io::Write::write_all(&mut f, formatted.as_bytes())
            .and_then(|()| f.set_permissions(perms.clone()))
            .and_then(|()| std::fs::rename(&tmp, path));
        if written.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        return written;
    }
    Err(std::io::Error::other("no free temp name beside the file"))
}

pub fn cmd_fmt(files: &[String], mode: FmtMode, no_import_edit: bool) {
    let (dep_names, dep_submodules) = load_dep_info_for_fmt();
    let mut unformatted: Vec<String> = Vec::new();
    let mut unreadable: Vec<String> = Vec::new();
    let mut verify_failed = false;

    for file in files {
        let (mut program, source_text, parse_errors) = parse_file(file);
        if !parse_errors.is_empty() {
            for e in &parse_errors {
                err(&format!("{}", crate::diagnostic_render::display_with_source(e, &source_text)));
            }
            err(&format!("{}: {} parse error(s), skipping", file, parse_errors.len()));
            unreadable.push(file.clone());
            continue;
        }
        if !no_import_edit {
            let import_changes = fmt::auto_imports_in(&mut program, &source_text, &dep_names, &dep_submodules, fmt::stdlib_source_module(file).as_deref());
            for msg in &import_changes {
                err(&format!("{}: {}", file, msg));
            }
        }
        let formatted = fmt::format_program(&program);
        if formatted != source_text {
            if let Err(why) = fmt::verify_format(&source_text, &program, &formatted) {
                err(&fmt::verify_format_diagnostic(file, &why).display());
                verify_failed = true;
                continue;
            }
        }
        match mode {
            FmtMode::Write => {
                if formatted != source_text {
                    write_formatted(file, &formatted)
                        .unwrap_or_else(|e| { err(&format!("Failed to write {}: {}", file, e)); std::process::exit(1); });
                }
                err(&format!("Formatted {}", file));
            }
            FmtMode::Check | FmtMode::CheckJson => {
                if formatted != source_text {
                    unformatted.push(file.clone());
                }
            }
            FmtMode::DryRun => out_no_nl(&format!("{}", formatted)),
        }
    }

    if verify_failed && !mode.is_check() {
        std::process::exit(1);
    }
    if !mode.is_check() {
        return;
    }
    report_fmt_check(mode, files.len(), &unformatted, &unreadable, verify_failed);
}
