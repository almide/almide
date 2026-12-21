use crate::ast::{Decl, Program};
use crate::package_tree::{hex, sha256, TreeSum};
use crate::review_trust::Signed;
use crate::review_unsafe::{Site, KINDS};
use std::path::{Path, PathBuf};

/// The record's path, relative to the package root.
pub const RECORD_FILE: &str = "review/native.toml";

/// The review records the standard SDK ships with, by their path in the
/// compiler's source. Each names the SDK modules it covers.
pub const SDK_RECORDS: &[(&str, &str)] = &[("stdlib/review/fs.toml", include_str!("../stdlib/review/fs.toml"))];

const SDK_TREE: &str = "the runtime modules it covers, as the compiler embeds them (includes expanded)";

const LOCK_FILE: &str = "almide-native.lock";

const LOCK_ROOT: &str = "almide-native-deps";

#[derive(Debug)]
struct Record {
    unit: String,
    modules: Vec<String>,
    native_tree: String,
    native_lock: String,
    fns: Vec<FnRow>,
    crates: Vec<CrateRow>,
    sites: Vec<SiteRow>,
    imports: Vec<ImportRow>,
    floors: Floors,
    signatures: Vec<SignatureRow>,
    table: toml::Table,
}

#[derive(Debug)]
struct SignatureRow {
    key: String,
    sig: String,
    floors: Vec<String>,
}

#[derive(Debug)]
struct FnRow {
    file: String,
    name: String,
    decl: String,
    place_contained: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct CrateRow {
    name: String,
    version: String,
    checksum: String,
    features: Vec<String>,
    default_features: bool,
    target: Option<String>,
}

#[derive(Debug)]
struct SiteRow {
    file: String,
    line: usize,
    kind: String,
    why: String,
}

#[derive(Debug)]
struct ImportRow {
    source: String,
    sha256: String,
    criteria: Vec<String>,
    crates: Vec<String>,
}

#[derive(Debug)]
struct Floors {
    no_malice: bool,
    contained: bool,
    trace: Option<Trace>,
}

#[derive(Debug)]
struct Trace {
    file: String,
    sha256: String,
}

/// A package as the record is held to it: its root, the name it is called
/// by in a message, and its own `[native-deps]` (target tables included).
pub struct Package {
    pub root: PathBuf,
    pub label: String,
    native_deps: Vec<crate::project::NativeDep>,
}

impl Package {
    /// The package whose `almide.toml` is in `root`. A manifest that does not
    /// read leaves the name and the crates empty; the build refuses it on its
    /// own.
    pub fn at(root: &Path) -> Package {
        let proj = crate::project::parse_toml(&root.join("almide.toml")).ok();
        let dir = root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let label = match proj.as_ref().map(|p| p.package.name.as_str()) {
            Some(name) if !name.is_empty() => format!("package `{name}`"),
            _ => format!("the package in {dir}"),
        };
        Package { root: root.to_path_buf(), label, native_deps: proj.map(|p| p.native_deps).unwrap_or_default() }
    }

    /// Does the package have a record?
    pub fn has_record(&self) -> bool {
        std::fs::symlink_metadata(self.root.join(RECORD_FILE)).is_ok()
    }
}

/// One difference between a record and its package: the sentence that names
/// it, and, when the package fixes the value, the record lines that hold it
/// now, for the author to paste after reviewing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Difference {
    pub text: String,
    pub paste: Option<String>,
}

fn said(text: String) -> Difference {
    Difference { text, paste: None }
}

fn with_paste(text: String, paste: String) -> Difference {
    Difference { text, paste: Some(paste) }
}

/// The differences between a record and its package: E127's, then E128's.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Findings {
    pub record: Vec<Difference>,
    pub sites: Vec<Difference>,
}

const SHOWN_DIFFERENCES: usize = 20;

const SHOWN_ROWS: usize = 40;

impl Findings {
    pub fn is_empty(&self) -> bool {
        self.record.is_empty() && self.sites.is_empty()
    }

    /// One diagnostic per difference, E127's first, at most
    /// [`SHOWN_DIFFERENCES`]; the last one shown counts the rest.
    pub fn diagnostics(&self, label: &str, record: &str) -> Vec<crate::diagnostic::Diagnostic> {
        let mut out: Vec<_> = self.record.iter().map(|d| record_diagnostic(label, record, d)).collect();
        out.extend(self.sites.iter().map(|d| sites_diagnostic(label, record, d)));
        let hidden = out.len().saturating_sub(SHOWN_DIFFERENCES);
        out.truncate(SHOWN_DIFFERENCES);
        if hidden > 0
            && let Some(last) = out.pop()
        {
            out.push(last.with_note(format!(
                "{hidden} more difference(s) in {record} are not shown; build again once these are settled"
            )));
        }
        out
    }
}

fn suggested(d: crate::diagnostic::Diagnostic, record: &str, difference: &Difference) -> crate::diagnostic::Diagnostic {
    match &difference.paste {
        Some(lines) => d.with_try(format!("# in {record}, once the change is reviewed\n{lines}")),
        None => d,
    }
}

/// E127: the record does not match the package.
pub fn record_diagnostic(label: &str, record: &str, difference: &Difference) -> crate::diagnostic::Diagnostic {
    let d = crate::diagnostic::Diagnostic::error(
        format!("review record of {label} does not match: {}", difference.text),
        "the record (review/native.toml) is bound to the native code, its locked crates and each native fn's \
         declaration by hash, and a record that disagrees refuses the build (ADR-0046 D3). Review what changed, \
         then write the value the package has now into the record; nothing writes it for you",
        record,
    )
    .with_code("E127");
    suggested(d, record, difference)
}

/// E128: the `unsafe` sites differ from the record, or a site has no reason.
pub fn sites_diagnostic(label: &str, record: &str, difference: &Difference) -> crate::diagnostic::Diagnostic {
    let d = crate::diagnostic::Diagnostic::error(
        format!("review record of {label} does not hold the unsafe sites: {}", difference.text),
        "each `unsafe`, extern block, asm!, #[no_mangle], #[export_name] and #[link_section] under native/ is an \
         [[unsafe]] row with its file, line, kind and a non-empty why (ADR-0046 D3, D4). A site that is added or \
         moves is reviewed again and its row written by the reviewer",
        record,
    )
    .with_code("E128");
    suggested(d, record, difference)
}

/// What the build says about `pkg`'s record before anything is compiled:
/// with a record, its differences (E127, E128); without one, when `pkg` is
/// the package being built and a native fn of it declares effects or places,
/// one warning (E130) carrying the record's values to start a review from.
pub fn judge(pkg: &Package, is_root: bool) -> (Vec<crate::diagnostic::Diagnostic>, Vec<Covered>, Vec<Signed>) {
    if let Some((findings, fns, signed)) = verify(pkg) {
        let covered = if findings.is_empty() { fns.into_iter().map(Covered::of).collect() } else { Vec::new() };
        return (findings.diagnostics(&pkg.label, RECORD_FILE), covered, signed);
    }
    let has_native = pkg.root.join("native").is_dir() || !pkg.native_deps.is_empty();
    if !is_root || !has_native {
        return (Vec::new(), Vec::new(), Vec::new());
    }
    let facts = Facts::read(pkg);
    if !facts.fns.iter().any(|f| f.declares) {
        return (Vec::new(), Vec::new(), Vec::new());
    }
    let mut d = crate::diagnostic::Diagnostic::warning(
        format!("the native fns of {} declare effects or places, and no review record covers them", pkg.label),
        format!(
            "what a native fn declares takes effect only with a review record bound to its implementation's hash \
             (ADR-0046 D3); until then each is charged as its package's native code. To start one, review the native \
             code and write {RECORD_FILE} from the values below: give each [[unsafe]] row its why, list place_contained \
             for a fn with @place_judge, add the [[import]] rows of the audits you rely on, and set the floors once they \
             hold. Nothing writes the record for you"
        ),
        RECORD_FILE,
    )
    .with_code("E130");
    for blocker in facts.sources.iter().chain(facts.refused.iter()) {
        d = d.with_note(format!("a record cannot be written yet: {blocker}"));
    }
    if let Some(text) = skeleton(&facts) {
        d = d.with_try(text);
    }
    (vec![d], Vec::new(), Vec::new())
}

/// What the build says about one of the standard SDK's own records
/// ([`SDK_RECORDS`]): its differences from the SDK this compiler ships
/// (E127, E128), and when there are none, the fns it covers.
pub fn judge_sdk(path: &str, text: &str) -> (Vec<crate::diagnostic::Diagnostic>, Vec<Covered>, Vec<Signed>) {
    let label = "the standard SDK".to_string();
    let record = match record_of(text, path) {
        Ok(r) => r,
        Err(why) => return (Findings { record: vec![said(why)], sites: Vec::new() }.diagnostics(&label, path), Vec::new(), Vec::new()),
    };
    let mut out = Findings::default();
    if record.modules.is_empty() {
        out.record.push(said(format!(
            "{path} names no module: a record of the standard SDK says which modules it covers, `modules = [\"fs\"]`"
        )));
    }
    let facts = Facts::of_sdk(&record.modules);
    compare_record(&record, &facts, None, &mut out.record);
    let signed = check_signatures(&record, &mut out.record);
    compare_sites(&record.sites, &facts, &mut out.sites);
    let covered = if out.is_empty() { facts.fns.into_iter().map(Covered::of).collect() } else { Vec::new() };
    (out.diagnostics(&label, path), covered, signed)
}

/// The fns the standard SDK's record at `path` covers, as a running
/// compiler takes them. The record and the SDK it binds are both embedded in
/// the compiler, so they cannot drift apart after it is built: whether they
/// match is decided when the compiler is built and tested
/// (`the_sdk_records_match_the_sdk_this_compiler_ships`), by [`judge_sdk`],
/// the rule a package's record is held to on every build. Here the record's
/// signatures are still verified, since trust is the user's policy.
pub fn shipped_sdk(path: &str, text: &str) -> (Vec<crate::diagnostic::Diagnostic>, Vec<Covered>, Vec<Signed>) {
    let label = "the standard SDK".to_string();
    let record = match record_of(text, path) {
        Ok(r) => r,
        Err(why) => return (Findings { record: vec![said(why)], sites: Vec::new() }.diagnostics(&label, path), Vec::new(), Vec::new()),
    };
    let mut out = Findings::default();
    let signed = check_signatures(&record, &mut out.record);
    let mut covered = Vec::new();
    for m in &record.modules {
        let rel = format!("stdlib/{m}.almd");
        match sdk_module_source(m).and_then(almide_lang::parse_cached) {
            Some(program) => covered.extend(native_fns_of(&rel, Path::new(&rel), m, program, false).0.into_iter().map(Covered::of)),
            None => out.record.push(said(format!("`{m}` is not a module of the standard SDK whose source parses"))),
        }
    }
    if !out.is_empty() {
        covered.clear();
    }
    (out.diagnostics(&label, path), covered, signed)
}

pub struct Covered {
    pub module: String,
    pub file: PathBuf,
    pub name: String,
    pub key: String,
    pub effects: Vec<crate::ir::effect::Effect>,
}

impl Covered {
    fn of(f: FnFact) -> Covered {
        let file = std::fs::canonicalize(&f.path).unwrap_or(f.path);
        Covered { module: f.module, file, name: f.name, key: f.key, effects: f.effects }
    }
}

struct FnFact {
    module: String,
    file: String,
    path: PathBuf,
    name: String,
    decl: String,
    key: String,
    effects: Vec<crate::ir::effect::Effect>,
    declares: bool,
    place_judge: bool,
    params: Vec<String>,
}

struct LockEntry {
    name: String,
    version: String,
    source: String,
    checksum: String,
}

struct Facts {
    tree_named: &'static str,
    lock_named: String,
    native_tree: Result<String, String>,
    native_lock: Result<String, String>,
    lock_names: Vec<String>,
    fns: Vec<FnFact>,
    sources: Vec<String>,
    crates: Vec<CrateRow>,
    sites: Vec<Site>,
    refused: Vec<String>,
}

impl Facts {
    fn read(pkg: &Package) -> Facts {
        let mut sources = Vec::new();
        let native = native_files(&pkg.root);
        let (mut sites, mut refused, mut embedded) = (Vec::new(), Vec::new(), Vec::new());
        let files = native.as_deref().unwrap_or_default();
        let mut scanned: Vec<usize> = (0..files.len()).filter(|&k| files[k].0.ends_with(".rs")).collect();
        let mut next = 0;
        while let Some(&k) = scanned.get(next) {
            next += 1;
            let (rel, path) = &files[k];
            match std::fs::read_to_string(path) {
                Ok(text) => {
                    let scan = crate::review_unsafe::scan(rel, &text);
                    sites.extend(scan.sites);
                    refused.extend(scan.refused);
                    embedded.extend(scan.embedded);
                    for reached in scan.included {
                        match files.iter().position(|(r, _)| *r == reached) {
                            Some(found) if !scanned.contains(&found) => scanned.push(found),
                            Some(_) => {}
                            None => refused.push(format!(
                                "{rel}: `include!(\"{reached}\")` names no file under native/, so its sites cannot be read"
                            )),
                        }
                    }
                }
                Err(e) => refused.push(format!("{rel} cannot be read as text ({e}), so its sites cannot be read")),
            }
        }
        sites.sort();
        let read_as_source: Vec<String> =
            scanned.iter().map(|&k| files[k].0.clone()).filter(|rel| !embedded.contains(rel)).collect();
        let native_tree = native.as_ref().map_err(String::clone).and_then(|files| tree_sum(files, &read_as_source));
        let mut fns = Vec::new();
        match almd_files(&pkg.root) {
            Ok(files) => {
                for (rel, path) in files {
                    let read = crate::source_overlay::read_to_string(&path).map_err(|e| format!("{rel} cannot be read: {e}"));
                    match read.and_then(|text| native_fns(&rel, &path, "", &text)) {
                        Ok((found, inline)) => {
                            fns.extend(found);
                            sources.extend(inline);
                        }
                        Err(why) => sources.push(why),
                    }
                }
            }
            Err(why) => sources.push(why),
        }
        let lock = read_lock(&pkg.root, !pkg.native_deps.is_empty());
        let (crates, crate_errors) = match &lock {
            Ok((_, entries, root_deps)) => direct_crates(&pkg.native_deps, entries, root_deps),
            Err(_) => (Vec::new(), Vec::new()),
        };
        sources.extend(crate_errors);
        Facts {
            tree_named: "the files under native/",
            lock_named: format!("the crates {LOCK_FILE} locks"),
            native_tree,
            lock_names: lock.as_ref().map(|(_, e, _)| e.iter().map(|e| e.name.clone()).collect()).unwrap_or_default(),
            native_lock: lock.map(|(digest, _, _)| digest),
            fns,
            sources,
            crates,
            sites,
            refused,
        }
    }

    fn of_sdk(modules: &[String]) -> Facts {
        let mut sources = Vec::new();
        let mut files: Vec<(String, &'static str)> = Vec::new();
        let mut fns = Vec::new();
        for m in modules {
            match sdk_runtime_module(m) {
                Some(text) if !files.iter().any(|(p, _)| *p == sdk_runtime_label(m)) => files.push((sdk_runtime_label(m), text)),
                Some(_) => {}
                None => sources.push(format!("`{m}` is not a module of the standard SDK with a runtime file")),
            }
            if let Some(why) = sdk_runtime_crates(m) {
                sources.push(why);
            }
            match sdk_module_source(m) {
                Some(text) => {
                    let rel = format!("stdlib/{m}.almd");
                    match native_fns(&rel, Path::new(&rel), m, text) {
                        Ok((found, inline)) => {
                            fns.extend(found);
                            sources.extend(inline);
                        }
                        Err(why) => sources.push(why),
                    }
                }
                None => sources.push(format!("`{m}` is not a module of the standard SDK")),
            }
        }
        files.sort();
        let hashed = files.iter().map(|(p, text)| (p.as_str(), sha256(text.replace("\r\n", "\n").as_bytes())));
        let native_tree = Ok(TreeSum::of(hashed).to_string());
        let bound = |reached: &str| files.iter().any(|(p, _)| p == reached);
        let (mut sites, mut refused) = (Vec::new(), Vec::new());
        for (rel, text) in &files {
            let scan = crate::review_unsafe::scan_within(rel, text, &bound, "the runtime modules the record binds");
            sites.extend(scan.sites);
            refused.extend(scan.refused);
        }
        sites.sort();
        Facts {
            tree_named: SDK_TREE,
            lock_named: "the crates its runtime files are written against".to_string(),
            native_tree,
            native_lock: Ok(lock_digest(&[])),
            lock_names: Vec::new(),
            fns,
            sources,
            crates: Vec::new(),
            sites,
            refused,
        }
    }
}

fn sdk_runtime_module(module: &str) -> Option<&'static str> {
    crate::codegen::generated::rust_runtime::RUST_RUNTIME_MODULES.iter().find(|(m, _)| *m == module).map(|(_, text)| *text)
}

fn sdk_runtime_label(module: &str) -> String {
    format!("runtime:{module}")
}

fn sdk_module_source(module: &str) -> Option<&'static str> {
    crate::stdlib_info::bundled_source(module)
}

fn sdk_runtime_crates(module: &str) -> Option<String> {
    let crates = crate::stdlib_info::MODULE_CRATES.iter().find(|(m, _)| *m == module).map(|(_, c)| *c).unwrap_or_default();
    (!crates.is_empty()).then(|| {
        format!(
            "the runtime of `{module}` is written against crates ({}), and a record of the standard SDK cannot bind them yet: no lock of them ships with the compiler",
            crates.iter().map(|(n, _)| *n).collect::<Vec<_>>().join(", ")
        )
    })
}

fn native_files(root: &Path) -> Result<Vec<(String, PathBuf)>, String> {
    fn walk(dir: &Path, rel: &str, out: &mut Vec<(String, PathBuf)>) -> Result<(), String> {
        let mut entries: Vec<std::fs::DirEntry> =
            std::fs::read_dir(dir).map_err(|e| format!("{rel} cannot be listed: {e}"))?.flatten().collect();
        entries.sort_by_key(std::fs::DirEntry::file_name);
        for e in entries {
            let r = format!("{rel}/{}", e.file_name().to_string_lossy());
            let kind = e.file_type().map_err(|err| format!("{r} cannot be read: {err}"))?;
            if kind.is_dir() {
                walk(&e.path(), &r, out)?;
            } else if kind.is_file() {
                out.push((r, e.path()));
            } else {
                return Err(format!("{r} is a link or a special file, and the review binds only the files under native/"));
            }
        }
        Ok(())
    }
    let dir = root.join("native");
    let mut out = Vec::new();
    match std::fs::symlink_metadata(&dir) {
        Err(_) => return Ok(out),
        Ok(m) if !m.is_dir() => return Err("native is not a directory".to_string()),
        Ok(_) => walk(&dir, "native", &mut out)?,
    }
    out.sort();
    Ok(out)
}

fn lf_line_endings(bytes: &[u8]) -> Vec<u8> {
    let crlf = |i: usize| bytes[i] == b'\r' && bytes.get(i + 1) == Some(&b'\n');
    (0..bytes.len()).filter(|&i| !crlf(i)).map(|i| bytes[i]).collect()
}

fn tree_sum(files: &[(String, PathBuf)], read_as_source: &[String]) -> Result<String, String> {
    let mut lines = Vec::new();
    for (rel, path) in files {
        let bytes = std::fs::read(path).map_err(|e| format!("{rel} cannot be read: {e}"))?;
        let source = read_as_source.contains(rel);
        lines.push((rel.as_str(), if source { sha256(&lf_line_endings(&bytes)) } else { sha256(&bytes) }));
    }
    Ok(TreeSum::of(lines.into_iter()).to_string())
}

fn almd_files(root: &Path) -> Result<Vec<(String, PathBuf)>, String> {
    fn walk(dir: &Path, rel: &str, out: &mut Vec<(String, PathBuf)>) -> Result<(), String> {
        let shown = if rel.is_empty() { "the package root" } else { rel };
        let mut entries: Vec<std::fs::DirEntry> =
            std::fs::read_dir(dir).map_err(|e| format!("{shown} cannot be listed: {e}"))?.flatten().collect();
        entries.sort_by_key(std::fs::DirEntry::file_name);
        for e in entries {
            let name = e.file_name().to_string_lossy().into_owned();
            let r = if rel.is_empty() { name.clone() } else { format!("{rel}/{name}") };
            let Ok(kind) = e.file_type() else { continue };
            let path = e.path();
            if kind.is_dir() {
                let skipped = name.starts_with('.')
                    || (rel.is_empty() && matches!(name.as_str(), "target" | "native" | "review"))
                    || path.join("almide.toml").exists()
                    || path.join(".almideignore").is_file();
                if !skipped {
                    walk(&path, &r, out)?;
                }
            } else if kind.is_file() && name.ends_with(".almd") {
                out.push((r, path));
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    walk(root, "", &mut out)?;
    Ok(out)
}

fn native_fns(rel: &str, path: &Path, module: &str, text: &str) -> Result<(Vec<FnFact>, Vec<String>), String> {
    let tokens = crate::lexer::Lexer::tokenize(text);
    let program = crate::parser::Parser::new(tokens)
        .parse()
        .map_err(|e| format!("{rel} does not parse, so its native fns cannot be read: {e}"))?;
    Ok(native_fns_of(rel, path, module, &program, true))
}

fn native_fns_of(rel: &str, path: &Path, module: &str, program: &Program, hashed: bool) -> (Vec<FnFact>, Vec<String>) {
    let (mut fns, mut inline) = (Vec::new(), Vec::new());
    for decl in &program.decls {
        let Decl::Fn { name, attrs, extern_attrs, params, .. } = decl else { continue };
        if attrs.iter().any(|a| a.name.as_str() == "inline_rust") {
            inline.push(format!(
                "fn `{name}` ({rel}) is @inline_rust, which a package with a review record may not hold: its Rust is \
                 spliced into the generated code, outside native/ and outside the review"
            ));
        }
        if !crate::ir::native_review::binds_native_code(extern_attrs, attrs) {
            continue;
        }
        fns.push(FnFact {
            module: module.to_string(),
            file: rel.to_string(),
            path: path.to_path_buf(),
            name: name.as_str().to_string(),
            decl: if hashed { format!("sha256:{}", hex(&sha256(declaration_text(program, decl).as_bytes()))) } else { String::new() },
            key: crate::ir::native_review::declaration_key(name.as_str(), params.iter().map(|p| p.name.as_str()), extern_attrs, attrs),
            effects: crate::ir::native_review::declared_effects(attrs),
            declares: attrs.iter().any(|a| crate::ir::native_review::NATIVE_DECLARATION_ATTRS.contains(&a.name.as_str())),
            place_judge: attrs.iter().any(|a| a.name.as_str() == "place_judge"),
            params: params.iter().map(|p| p.name.as_str().to_string()).collect(),
        });
    }
    (fns, inline)
}

fn declaration_text(program: &Program, decl: &Decl) -> String {
    let mut d = decl.clone();
    if let Decl::Fn { attrs, body, span, .. } = &mut d {
        attrs.sort_by_key(|a| a.name.as_str().to_string());
        *body = None;
        *span = None;
    }
    let mut alone = program.clone();
    alone.dialect = None;
    alone.module = None;
    alone.imports = Vec::new();
    alone.decls = vec![d];
    alone.comment_map = Vec::new();
    alone.doc_map = vec![None];
    alone.blank_lines_map = vec![0];
    alone.expr_comments.clear();
    crate::fmt::format_program(&alone)
}

type Lock = (String, Vec<LockEntry>, Vec<String>);

fn read_lock(root: &Path, declares_crates: bool) -> Result<Lock, String> {
    let path = root.join(LOCK_FILE);
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(_) if !declares_crates => String::new(),
        Err(e) => return Err(format!("{LOCK_FILE} cannot be read ({e}); a build without --locked writes it")),
    };
    let table: toml::Table = text.parse().map_err(|e| format!("{LOCK_FILE} is not a lock: {e}"))?;
    let packages = table.get("package").and_then(toml::Value::as_array).cloned().unwrap_or_default();
    let mut entries = Vec::new();
    let mut root_deps = Vec::new();
    for p in packages.iter().filter_map(toml::Value::as_table) {
        let field = |k: &str| p.get(k).and_then(toml::Value::as_str).unwrap_or_default().to_string();
        if field("name") == LOCK_ROOT {
            root_deps = p
                .get("dependencies")
                .and_then(toml::Value::as_array)
                .map(|a| a.iter().filter_map(toml::Value::as_str).map(str::to_string).collect())
                .unwrap_or_default();
            continue;
        }
        entries.push(LockEntry { name: field("name"), version: field("version"), source: field("source"), checksum: field("checksum") });
    }
    Ok((lock_digest(&entries), entries, root_deps))
}

fn lock_digest(entries: &[LockEntry]) -> String {
    let mut lines: Vec<String> =
        entries.iter().map(|e| format!("{}\t{}\t{}\t{}\n", e.name, e.version, e.source, e.checksum)).collect();
    lines.sort();
    format!("sha256:{}", hex(&sha256(lines.concat().as_bytes())))
}

fn direct_crates(deps: &[crate::project::NativeDep], entries: &[LockEntry], root_deps: &[String]) -> (Vec<CrateRow>, Vec<String>) {
    let (mut rows, mut errors) = (Vec::new(), Vec::new());
    for dep in deps {
        let table: Option<toml::Table> =
            if dep.spec.starts_with('{') { format!("x = {}", dep.spec).parse::<toml::Table>().ok() } else { None };
        let spec = table.as_ref().and_then(|t| t.get("x")).and_then(toml::Value::as_table);
        let crate_name = spec.and_then(|s| s.get("package")).and_then(toml::Value::as_str).unwrap_or(dep.name.as_str()).to_string();
        let mut features: Vec<String> = spec
            .and_then(|s| s.get("features"))
            .and_then(toml::Value::as_array)
            .map(|a| a.iter().filter_map(toml::Value::as_str).map(str::to_string).collect())
            .unwrap_or_default();
        features.sort();
        features.dedup();
        let default_features = spec
            .and_then(|s| s.get("default-features").or_else(|| s.get("default_features")))
            .and_then(toml::Value::as_bool)
            .unwrap_or(true);
        let pinned = root_deps.iter().find_map(|d| {
            let mut words = d.split_whitespace();
            (words.next() == Some(crate_name.as_str())).then(|| words.next().map(str::to_string))
        });
        let candidates: Vec<&LockEntry> = entries
            .iter()
            .filter(|e| e.name == crate_name && pinned.as_ref().is_none_or(|v| v.as_ref().is_none_or(|v| *v == e.version)))
            .collect();
        let [entry] = candidates[..] else {
            errors.push(format!("crate `{}` is a direct [native-deps] crate that {LOCK_FILE} does not lock as one crate", dep.name));
            continue;
        };
        rows.push(CrateRow {
            name: dep.name.clone(),
            version: entry.version.clone(),
            checksum: entry.checksum.clone(),
            features,
            default_features,
            target: dep.target.clone(),
        });
    }
    rows.sort_by_key(|r| (r.name.clone(), r.target.clone()));
    (rows, errors)
}

fn verify(pkg: &Package) -> Option<(Findings, Vec<FnFact>, Vec<Signed>)> {
    if !pkg.has_record() {
        return None;
    }
    let record = match read_record(&pkg.root) {
        Ok(r) => r,
        Err(why) => return Some((Findings { record: vec![said(why)], sites: Vec::new() }, Vec::new(), Vec::new())),
    };
    let facts = Facts::read(pkg);
    let mut out = Findings::default();
    if !record.modules.is_empty() {
        out.record.push(said(format!(
            "the record names modules {:?}: a package's record covers the package's own native fns and names no module",
            record.modules
        )));
    }
    compare_record(&record, &facts, Some(&pkg.root), &mut out.record);
    let signed = check_signatures(&record, &mut out.record);
    compare_sites(&record.sites, &facts, &mut out.sites);
    Some((out, facts.fns, signed))
}

fn check_signatures(record: &Record, out: &mut Vec<Difference>) -> Vec<Signed> {
    let mut signed = Vec::new();
    for row in &record.signatures {
        let parsed = crate::review_signature::public_key(&row.key)
            .and_then(|key| crate::review_signature::signature(&row.sig).map(|sig| (key, sig)));
        let (key, sig) = match parsed {
            Ok(both) => both,
            Err(why) => {
                out.push(said(format!("a [[signature]]: {why}")));
                continue;
            }
        };
        let bad: Vec<&String> = row.floors.iter().filter(|f| !crate::review_signature::FLOORS.contains(&f.as_str())).collect();
        if row.floors.is_empty() || !bad.is_empty() {
            out.push(said(format!(
                "the [[signature]] by {} names floors {:?}; a signature is for `no_malice`, `contained` or both",
                row.key, row.floors
            )));
            continue;
        }
        let verdict = crate::review_signature::message(&record.table, &row.floors)
            .and_then(|message| crate::review_signature::verifies(&key, &message, &sig));
        match verdict {
            Ok(true) => {
                let mut floors = row.floors.clone();
                floors.sort();
                floors.dedup();
                signed.push(Signed { key: row.key.clone(), floors });
            }
            Ok(false) => out.push(said(format!(
                "the [[signature]] by {} does not verify: the record changed after it was signed, or the signature is \
                 not that key's. Review the record again and sign it again; a signature is never repaired by hand",
                row.key
            ))),
            Err(why) => out.push(said(format!("the [[signature]] by {} cannot be checked: {why}", row.key))),
        }
    }
    signed
}

fn read_record(root: &Path) -> Result<Record, String> {
    let path = root.join(RECORD_FILE);
    let meta = std::fs::symlink_metadata(&path).map_err(|e| format!("{RECORD_FILE} cannot be read: {e}"))?;
    if !meta.is_file() {
        return Err(format!("{RECORD_FILE} is not a regular file"));
    }
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{RECORD_FILE} cannot be read: {e}"))?;
    record_of(&text, RECORD_FILE)
}

fn record_of(text: &str, named: &str) -> Result<Record, String> {
    let table: toml::Table = text.parse().map_err(|e| format!("{named} is not TOML: {e}"))?;
    parse_record(table).map_err(|e| format!("{named} is not a review record: {e}"))
}

fn only_keys(t: &toml::Table, allowed: &[&str], at: &str) -> Result<(), String> {
    match t.keys().find(|k| !allowed.contains(&k.as_str())) {
        Some(k) => Err(format!("{at} has the key `{k}`, which a record does not hold")),
        None => Ok(()),
    }
}

fn text_of(t: &toml::Table, key: &str, at: &str) -> Result<String, String> {
    t.get(key).and_then(toml::Value::as_str).map(str::to_string).ok_or_else(|| format!("{at} needs `{key}`, a string"))
}

fn flag_of(t: &toml::Table, key: &str, at: &str) -> Result<bool, String> {
    t.get(key).and_then(toml::Value::as_bool).ok_or_else(|| format!("{at} needs `{key}`, true or false"))
}

fn texts_of(v: &toml::Value, key: &str, at: &str) -> Result<Vec<String>, String> {
    let bad = || format!("{at} needs `{key}`, a list of strings");
    v.as_array().ok_or_else(bad)?.iter().map(|x| x.as_str().map(str::to_string).ok_or_else(bad)).collect()
}

fn list_of<'t>(t: &'t toml::Table, key: &str) -> Result<Vec<&'t toml::Table>, String> {
    let Some(v) = t.get(key) else { return Ok(Vec::new()) };
    let bad = || format!("`{key}` is not a list of [[{key}]] tables");
    v.as_array().ok_or_else(bad)?.iter().map(|x| x.as_table().ok_or_else(bad)).collect()
}

fn parse_record(table: toml::Table) -> Result<Record, String> {
    let t = &table;
    only_keys(t, &["unit", "modules", "native_tree", "native_lock", "fn", "crate", "unsafe", "import", "floors", "signature"], "the record")?;
    let mut fns = Vec::new();
    for r in list_of(t, "fn")? {
        only_keys(r, &["file", "name", "decl", "place_contained"], "an [[fn]] row")?;
        fns.push(FnRow {
            file: text_of(r, "file", "an [[fn]] row")?,
            name: text_of(r, "name", "an [[fn]] row")?,
            decl: text_of(r, "decl", "an [[fn]] row")?,
            place_contained: r.get("place_contained").map(|v| texts_of(v, "place_contained", "an [[fn]] row")).transpose()?,
        });
    }
    let mut crates = Vec::new();
    for r in list_of(t, "crate")? {
        let at = "a [[crate]] row";
        only_keys(r, &["name", "version", "checksum", "features", "default_features", "target"], at)?;
        crates.push(CrateRow {
            name: text_of(r, "name", at)?,
            version: text_of(r, "version", at)?,
            checksum: text_of(r, "checksum", at)?,
            features: texts_of(r.get("features").unwrap_or(&toml::Value::Boolean(false)), "features", at)?,
            default_features: flag_of(r, "default_features", at)?,
            target: r.get("target").map(|_| text_of(r, "target", at)).transpose()?,
        });
    }
    let mut sites = Vec::new();
    for r in list_of(t, "unsafe")? {
        let at = "an [[unsafe]] row";
        only_keys(r, &["file", "line", "kind", "why"], at)?;
        let line = r
            .get("line")
            .and_then(toml::Value::as_integer)
            .and_then(|n| usize::try_from(n).ok())
            .ok_or_else(|| format!("{at} needs `line`, a line number"))?;
        sites.push(SiteRow { file: text_of(r, "file", at)?, line, kind: text_of(r, "kind", at)?, why: text_of(r, "why", at)? });
    }
    let mut imports = Vec::new();
    for r in list_of(t, "import")? {
        let at = "an [[import]] row";
        only_keys(r, &["source", "sha256", "criteria", "crates"], at)?;
        let list = |key: &str| texts_of(r.get(key).unwrap_or(&toml::Value::Boolean(false)), key, at);
        imports.push(ImportRow {
            source: text_of(r, "source", at)?,
            sha256: text_of(r, "sha256", at)?,
            criteria: list("criteria")?,
            crates: list("crates")?,
        });
    }
    let mut signatures = Vec::new();
    for r in list_of(t, "signature")? {
        let at = "a [[signature]] row";
        only_keys(r, &["key", "sig", "floors"], at)?;
        signatures.push(SignatureRow {
            key: text_of(r, "key", at)?,
            sig: text_of(r, "sig", at)?,
            floors: texts_of(r.get("floors").unwrap_or(&toml::Value::Boolean(false)), "floors", at)?,
        });
    }
    let floors = t.get("floors").and_then(toml::Value::as_table).ok_or("the record needs a [floors] table")?;
    only_keys(floors, &["no_malice", "contained", "trace"], "[floors]")?;
    let trace = match floors.get("trace") {
        None => None,
        Some(v) => {
            let tr = v.as_table().ok_or("floors.trace is not a table")?;
            only_keys(tr, &["file", "sha256"], "floors.trace")?;
            Some(Trace { file: text_of(tr, "file", "floors.trace")?, sha256: text_of(tr, "sha256", "floors.trace")? })
        }
    };
    let floors = Floors { no_malice: flag_of(floors, "no_malice", "[floors]")?, contained: flag_of(floors, "contained", "[floors]")?, trace };
    Ok(Record {
        unit: text_of(t, "unit", "the record")?,
        modules: t.get("modules").map(|v| texts_of(v, "modules", "the record")).transpose()?.unwrap_or_default(),
        native_tree: text_of(t, "native_tree", "the record")?,
        native_lock: text_of(t, "native_lock", "the record")?,
        fns,
        crates,
        sites,
        imports,
        floors,
        signatures,
        table,
    })
}

fn is_sha256(s: &str) -> bool {
    s.strip_prefix("sha256:").is_some_and(|h| h.len() == 64 && h.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
}

fn quoted(s: &str) -> String {
    toml::Value::String(s.to_string()).to_string()
}

fn fn_rows(f: &FnFact) -> String {
    let mut s = format!("[[fn]]\nfile = {}\nname = {}\ndecl = {}\n", quoted(&f.file), quoted(&f.name), quoted(&f.decl));
    if f.place_judge {
        s.push_str("place_contained = []\n");
    }
    s
}

fn crate_rows(c: &CrateRow) -> String {
    let features: Vec<String> = c.features.iter().map(|f| quoted(f)).collect();
    let mut s = format!(
        "[[crate]]\nname = {}\nversion = {}\nchecksum = {}\nfeatures = [{}]\ndefault_features = {}\n",
        quoted(&c.name),
        quoted(&c.version),
        quoted(&c.checksum),
        features.join(", "),
        c.default_features
    );
    if let Some(t) = &c.target {
        s.push_str(&format!("target = {}\n", quoted(t)));
    }
    s
}

fn site_rows(file: &str, line: usize, kind: &str, why: &str) -> String {
    format!("[[unsafe]]\nfile = {}\nline = {line}\nkind = {}\nwhy = {}\n", quoted(file), quoted(kind), quoted(why))
}

fn compare_record(record: &Record, facts: &Facts, root: Option<&Path>, out: &mut Vec<Difference>) {
    if record.unit != "native" {
        out.push(with_paste(format!("`unit` is `{}`; a record of native code says `native`", record.unit), "unit = \"native\"\n".to_string()));
    }
    match &facts.native_tree {
        Ok(now) if *now != record.native_tree => out.push(with_paste(
            format!("native_tree is {}, and {} hash to {now}", record.native_tree, facts.tree_named),
            format!("native_tree = {}\n", quoted(now)),
        )),
        Ok(_) => {}
        Err(why) => out.push(said(format!("{} cannot be hashed: {why}", facts.tree_named))),
    }
    match &facts.native_lock {
        Ok(now) if *now != record.native_lock => out.push(with_paste(
            format!("native_lock is {}, and {} hash to {now}", record.native_lock, facts.lock_named),
            format!("native_lock = {}\n", quoted(now)),
        )),
        Ok(_) => {}
        Err(why) => out.push(said(why.clone())),
    }
    out.extend(facts.sources.iter().cloned().map(said));
    compare_fns(&record.fns, &facts.fns, out);
    compare_crates(&record.crates, &facts.crates, out);
    for import in &record.imports {
        if import.source.trim().is_empty() {
            out.push(said("an [[import]] has an empty source".to_string()));
        }
        if !is_sha256(&import.sha256) {
            out.push(said(format!("the [[import]] from {} has sha256 `{}`, not `sha256:` and 64 hex digits", import.source, import.sha256)));
        }
        if import.criteria.is_empty() || import.crates.is_empty() {
            out.push(said(format!("the [[import]] from {} names no criteria or no crate", import.source)));
        }
        for c in import.crates.iter().filter(|c| !facts.lock_names.contains(*c)) {
            out.push(said(format!("the [[import]] from {} names crate `{c}`, which {LOCK_FILE} does not lock", import.source)));
        }
    }
    if !record.floors.no_malice {
        out.push(said("floors.no_malice is false: the review has not stated that the native code and its crates hold no malice and that each unsafe is justified".to_string()));
    }
    if !record.floors.contained {
        out.push(said("floors.contained is false: the review has not stated that the native code reaches only the effects its fns declare".to_string()));
    }
    if let Some(trace) = &record.floors.trace {
        let inside = !trace.file.is_empty()
            && !trace.file.starts_with('/')
            && !trace.file.contains('\\')
            && trace.file.split('/').all(|s| !s.is_empty() && s != "." && s != "..");
        match root.filter(|_| inside).map(|root| std::fs::read(root.join(&trace.file))) {
            None if root.is_none() => out.push(said(format!(
                "floors.trace.file `{}`: a record of the standard SDK carries no trace, since no file of the compiler's source ships with it",
                trace.file
            ))),
            None => out.push(said(format!("floors.trace.file `{}` is not a path inside the package", trace.file))),
            Some(Err(e)) => out.push(said(format!("floors.trace.file `{}` cannot be read: {e}", trace.file))),
            Some(Ok(bytes)) => {
                let now = format!("sha256:{}", hex(&sha256(&bytes)));
                if now != trace.sha256 {
                    out.push(with_paste(
                        format!("floors.trace.sha256 is {}, and {} hashes to {now}", trace.sha256, trace.file),
                        format!("[floors]\ntrace = {{ file = {}, sha256 = {} }}\n", quoted(&trace.file), quoted(&now)),
                    ));
                }
            }
        }
    }
}

fn compare_fns(rows: &[FnRow], fns: &[FnFact], out: &mut Vec<Difference>) {
    for f in fns {
        let Some(row) = rows.iter().find(|r| r.file == f.file && r.name == f.name) else {
            out.push(with_paste(format!("fn `{}` ({}) is native and has no [[fn]] row", f.name, f.file), fn_rows(f)));
            continue;
        };
        if row.decl != f.decl {
            out.push(with_paste(
                format!("fn `{}` ({}): decl is {}, and its declaration hashes to {}", f.name, f.file, row.decl, f.decl),
                format!("[[fn]]\nfile = {}\nname = {}\ndecl = {}\n", quoted(&f.file), quoted(&f.name), quoted(&f.decl)),
            ));
        }
        match (&row.place_contained, f.place_judge) {
            (Some(args), true) if !args.is_empty() => {
                for a in args.iter().filter(|a| !f.params.contains(*a)) {
                    out.push(said(format!("fn `{}` ({}): place_contained names `{a}`, which is not a parameter of the fn", f.name, f.file)));
                }
            }
            (_, true) => out.push(said(format!(
                "fn `{}` ({}) carries @place_judge, and its row names no place_contained parameter: the review states which \
                 arguments' places the fn stays within, links and `..` included (ADR-0046 D6)",
                f.name, f.file
            ))),
            (Some(_), false) => {
                out.push(said(format!("fn `{}` ({}) carries no @place_judge, and its row writes place_contained", f.name, f.file)))
            }
            (None, false) => {}
        }
    }
    for r in rows.iter().filter(|r| !fns.iter().any(|f| f.file == r.file && f.name == r.name)) {
        out.push(said(format!("the [[fn]] row for `{}` ({}) names no native fn there; remove the row", r.name, r.file)));
    }
}

fn compare_crates(rows: &[CrateRow], crates: &[CrateRow], out: &mut Vec<Difference>) {
    let key = |c: &CrateRow| match &c.target {
        Some(t) => format!("`{}` ([target.{t}.native-deps])", c.name),
        None => format!("`{}`", c.name),
    };
    for c in crates {
        let Some(row) = rows.iter().find(|r| r.name == c.name && r.target == c.target) else {
            out.push(with_paste(format!("crate {} is a direct [native-deps] crate and has no [[crate]] row", key(c)), crate_rows(c)));
            continue;
        };
        let mut row_features = row.features.clone();
        row_features.sort();
        let fields = [
            ("version", row.version.clone(), c.version.clone()),
            ("checksum", row.checksum.clone(), c.checksum.clone()),
            ("features", format!("{row_features:?}"), format!("{:?}", c.features)),
            ("default_features", row.default_features.to_string(), c.default_features.to_string()),
        ];
        let differing: Vec<String> = fields
            .into_iter()
            .filter(|(_, was, now)| was != now)
            .map(|(field, was, now)| format!("{field} = {was} in the row, {now} in the package"))
            .collect();
        if !differing.is_empty() {
            out.push(with_paste(format!("crate {}: {}", key(c), differing.join("; ")), crate_rows(c)));
        }
    }
    for r in rows.iter().filter(|r| !crates.iter().any(|c| c.name == r.name && c.target == r.target)) {
        out.push(said(format!("the [[crate]] row for {} names no direct [native-deps] crate; remove the row", key(r))));
    }
}

fn compare_sites(rows: &[SiteRow], facts: &Facts, out: &mut Vec<Difference>) {
    out.extend(facts.refused.iter().cloned().map(said));
    for r in rows.iter().filter(|r| !KINDS.contains(&r.kind.as_str())) {
        out.push(said(format!("the [[unsafe]] row at {}:{} has kind `{}`, which is none of {}", r.file, r.line, r.kind, KINDS.join(", "))));
    }
    let mut groups: Vec<(&str, &str)> = facts.sites.iter().map(|s| (s.file.as_str(), s.kind)).collect();
    groups.extend(rows.iter().filter(|r| KINDS.contains(&r.kind.as_str())).map(|r| (r.file.as_str(), r.kind.as_str())));
    groups.sort();
    groups.dedup();
    for (file, kind) in groups {
        let mut now: Vec<usize> = facts.sites.iter().filter(|s| s.file == file && s.kind == kind).map(|s| s.line).collect();
        let mut was: Vec<&SiteRow> = rows.iter().filter(|r| r.file == file && r.kind == kind).collect();
        was.retain(|r| match now.iter().position(|l| *l == r.line) {
            Some(i) => {
                now.remove(i);
                false
            }
            None => true,
        });
        let moved = was.len().min(now.len());
        for (from, to) in was.iter().zip(now.iter()) {
            out.push(with_paste(
                format!("the {kind} the record places at {file}:{} is at {file}:{to}", from.line),
                site_rows(file, *to, kind, &from.why),
            ));
        }
        for line in &now[moved..] {
            out.push(with_paste(format!("the {kind} at {file}:{line} has no [[unsafe]] row"), site_rows(file, *line, kind, "")));
        }
        for r in &was[moved..] {
            out.push(said(format!("the {kind} the record places at {file}:{} is not there; remove the row", r.line)));
        }
    }
    for r in rows.iter().filter(|r| r.why.trim().is_empty()) {
        out.push(said(format!("the {} at {}:{} has an empty why", r.kind, r.file, r.line)));
    }
}

fn skeleton(facts: &Facts) -> Option<String> {
    let (Ok(tree), Ok(lock)) = (&facts.native_tree, &facts.native_lock) else { return None };
    let mut rows: Vec<String> = facts.fns.iter().map(fn_rows).collect();
    rows.extend(facts.crates.iter().map(crate_rows));
    rows.extend(facts.sites.iter().map(|s| site_rows(&s.file, s.line, s.kind, "")));
    let hidden = rows.len().saturating_sub(SHOWN_ROWS);
    rows.truncate(SHOWN_ROWS);
    let mut s = format!("# {RECORD_FILE}\nunit = \"native\"\nnative_tree = {}\nnative_lock = {}\n", quoted(tree), quoted(lock));
    for r in rows {
        s.push('\n');
        s.push_str(&r);
    }
    if hidden > 0 {
        s.push_str(&format!("\n# {hidden} more row(s) not shown; build again once these are written to see them\n"));
    }
    s.push_str("\n[floors]\nno_malice = false\ncontained = false\n");
    Some(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn site(file: &str, line: usize, kind: &'static str) -> Site {
        Site { file: file.to_string(), line, kind }
    }

    fn row(file: &str, line: usize, kind: &str, why: &str) -> SiteRow {
        SiteRow { file: file.to_string(), line, kind: kind.to_string(), why: why.to_string() }
    }

    fn facts(sites: Vec<Site>) -> Facts {
        Facts {
            tree_named: SDK_TREE,
            lock_named: String::new(),
            native_tree: Ok(String::new()),
            native_lock: Ok(String::new()),
            lock_names: Vec::new(),
            fns: Vec::new(),
            sources: Vec::new(),
            crates: Vec::new(),
            sites,
            refused: Vec::new(),
        }
    }

    fn differences(rows: &[SiteRow], sites: Vec<Site>) -> Vec<String> {
        let mut out = Vec::new();
        compare_sites(rows, &facts(sites), &mut out);
        out.into_iter().map(|d| d.text).collect()
    }

    #[test]
    fn a_site_is_matched_moved_added_or_missing_by_file_and_kind() {
        let f = "native/a.rs";
        assert!(differences(&[row(f, 3, "unsafe", "w")], vec![site(f, 3, "unsafe")]).is_empty());
        assert_eq!(
            differences(&[row(f, 3, "unsafe", "w")], vec![site(f, 4, "unsafe")]),
            vec!["the unsafe the record places at native/a.rs:3 is at native/a.rs:4"]
        );
        assert_eq!(
            differences(&[row(f, 3, "unsafe", "w")], vec![site(f, 3, "unsafe"), site(f, 9, "unsafe")]),
            vec!["the unsafe at native/a.rs:9 has no [[unsafe]] row"]
        );
        assert_eq!(
            differences(&[row(f, 3, "unsafe", "w"), row(f, 3, "extern", "w")], vec![site(f, 3, "unsafe")]),
            vec!["the extern the record places at native/a.rs:3 is not there; remove the row"]
        );
        assert_eq!(
            differences(&[row(f, 3, "unsafe", " ")], vec![site(f, 3, "unsafe")]),
            vec!["the unsafe at native/a.rs:3 has an empty why"]
        );
        assert_eq!(
            differences(&[row(f, 3, "unsafe", "w"), row(f, 3, "unsafe", "w")], vec![site(f, 3, "unsafe"), site(f, 3, "unsafe")]),
            Vec::<String>::new()
        );
        assert!(differences(&[row(f, 3, "unsafe_block", "w")], vec![])[0].contains("has kind `unsafe_block`"));
    }

    #[test]
    fn the_sdk_records_match_the_sdk_this_compiler_ships() {
        for (path, text) in SDK_RECORDS {
            let record = record_of(text, path).unwrap_or_else(|e| panic!("{e}"));
            let facts = Facts::of_sdk(&record.modules);
            let mut out = Findings::default();
            compare_record(&record, &facts, None, &mut out.record);
            check_signatures(&record, &mut out.record);
            compare_sites(&record.sites, &facts, &mut out.sites);
            let shown: Vec<String> =
                out.record.iter().chain(&out.sites).map(|d| format!("{}\n{}", d.text, d.paste.clone().unwrap_or_default())).collect();
            assert!(shown.is_empty(), "{path} does not match the SDK this compiler ships:\n{}", shown.join("\n"));
            assert!(!record.modules.is_empty() && !facts.fns.is_empty(), "{path} covers nothing");
        }
        let (diagnostics, covered, _) = judge_sdk(SDK_RECORDS[0].0, SDK_RECORDS[0].1);
        assert!(diagnostics.is_empty());
        let read = covered.iter().find(|c| c.module == "fs" && c.name == "read_text").expect("fs.read_text is covered");
        assert_eq!(read.effects, vec![crate::ir::effect::Effect::FsRead]);
        let (diagnostics, shipped, _) = shipped_sdk(SDK_RECORDS[0].0, SDK_RECORDS[0].1);
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
        let keys = |found: &[Covered]| found.iter().map(|c| (c.module.clone(), c.name.clone(), c.key.clone(), c.effects.clone())).collect::<Vec<_>>();
        assert_eq!(keys(&shipped), keys(&covered), "a running compiler covers exactly the fns the matched record covers");
    }

    #[test]
    fn an_sdk_record_that_differs_is_refused_and_covers_nothing() {
        let (path, text) = SDK_RECORDS[0];
        let changed = text.replacen("native_tree = \"h1:", "native_tree = \"h1:A", 1);
        let (diagnostics, covered, _) = judge_sdk(path, &changed);
        assert!(covered.is_empty());
        assert!(diagnostics.iter().any(|d| d.code == Some("E127") && d.message.contains("native_tree")), "{diagnostics:?}");
        let (diagnostics, covered, _) = judge_sdk(path, &text.replacen("modules = [\"fs\"]", "modules = []", 1));
        assert!(covered.is_empty() && !diagnostics.is_empty());
    }

    #[test]
    fn every_attribute_of_a_native_fn_is_in_its_hashed_declaration() {
        let text = |src: &str| {
            let program = crate::parser::Parser::new(crate::lexer::Lexer::tokenize(src)).parse().expect("parses");
            declaration_text(&program, &program.decls[0])
        };
        let plain = text("@extern(rs, \"crate::host\", \"f\")\n@category(\"FS.read\")\nfn f(p: String) -> Int\n");
        let ordered = text("@extern(rs, \"crate::host\", \"f\")\n@ordered\n@category(\"FS.read\")\nfn f(p: String) -> Int\n");
        assert_ne!(plain, ordered);
        assert!(ordered.contains("@ordered"), "{ordered}");
        let reordered = text("@extern(rs, \"crate::host\", \"f\")\n@category(\"FS.read\")\n@ordered\nfn f(p: String) -> Int\n");
        assert_eq!(ordered, reordered, "the attributes are hashed sorted by name");
    }

    #[test]
    fn the_lock_digest_is_over_the_crates_in_any_order() {
        let e = |n: &str| LockEntry { name: n.into(), version: "1.0.0".into(), source: String::new(), checksum: String::new() };
        assert_eq!(lock_digest(&[e("a"), e("b")]), lock_digest(&[e("b"), e("a")]));
        assert_ne!(lock_digest(&[e("a")]), lock_digest(&[e("a"), e("b")]));
        assert_eq!(lock_digest(&[]), format!("sha256:{}", hex(&sha256(b""))));
    }

    #[test]
    fn a_direct_crate_takes_its_version_and_checksum_from_the_lock() {
        let dep = |name: &str, spec: &str| crate::project::NativeDep { name: name.into(), spec: spec.into(), target: None };
        let entries = vec![
            LockEntry { name: "a".into(), version: "1.2.3".into(), source: "registry+x".into(), checksum: "c1".into() },
            LockEntry { name: "b".into(), version: "0.1.0".into(), source: "registry+x".into(), checksum: "c2".into() },
            LockEntry { name: "b".into(), version: "0.2.0".into(), source: "registry+x".into(), checksum: "c3".into() },
        ];
        let (rows, errors) = direct_crates(
            &[dep("a", "1"), dep("b", "{ version = \"0.2\", default-features = false, features = [\"z\", \"y\"] }")],
            &entries,
            &["a".to_string(), "b 0.2.0".to_string()],
        );
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(rows[0], CrateRow { name: "a".into(), version: "1.2.3".into(), checksum: "c1".into(), features: vec![], default_features: true, target: None });
        assert_eq!(rows[1].version, "0.2.0");
        assert_eq!(rows[1].features, vec!["y".to_string(), "z".to_string()]);
        assert!(!rows[1].default_features);
        let (_, errors) = direct_crates(&[dep("c", "1")], &entries, &[]);
        assert_eq!(errors.len(), 1, "{errors:?}");
    }
}
