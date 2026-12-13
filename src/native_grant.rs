use std::path::{Path, PathBuf};

use crate::project::{FetchedDep, Project};

/// The native code one package brings.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct NativeCode {
    /// `native/*.rs` module files, as `native/<file>`, sorted.
    pub modules: Vec<String>,
    /// Other files under `native/` subdirectories (assets the modules
    /// `include_str!`), counted.
    pub assets: usize,
    /// `[native-deps]` crate names, in manifest order (a crate named for
    /// several platforms once).
    pub crates: Vec<String>,
    /// `@extern(rust|c)` fns, as `` `name` (file:line) ``, in file order.
    pub externs: Vec<String>,
    /// Fns whose body is a Rust template or a runtime binding:
    /// `@inline_rust`, and defensively `@intrinsic` / `@wasm_intrinsic`
    /// (E085 refuses those outside the stdlib), as
    /// `` @inline_rust fn `name` (file:line) `` (#4100).
    pub templates: Vec<String>,
    /// What the scan could not read: a `native/` directory it cannot list,
    /// an `almide.toml` that does not parse, an `.almd` file it cannot read
    /// or parse. Nothing proves such a package brings no native code, so it
    /// is refused like one that does.
    pub unscanned: Vec<String>,
}

impl NativeCode {
    pub fn is_empty(&self) -> bool {
        self.modules.is_empty() && self.assets == 0 && self.crates.is_empty() && self.externs.is_empty() && self.templates.is_empty()
            && self.unscanned.is_empty()
    }

    /// One line naming every piece, e.g.
    /// `native/natval.rs; [native-deps] itoa; @extern fn `number` (src/mod.almd:2)`.
    pub fn describe(&self) -> String {
        let mut parts = Vec::new();
        if !self.modules.is_empty() {
            parts.push(self.modules.join(", "));
        }
        if self.assets > 0 {
            parts.push(format!("{} native/ asset file(s)", self.assets));
        }
        if !self.crates.is_empty() {
            parts.push(format!("[native-deps] {}", self.crates.join(", ")));
        }
        if !self.externs.is_empty() {
            parts.push(format!("@extern fn {}", self.externs.join(", ")));
        }
        parts.extend(self.templates.iter().cloned());
        if !self.unscanned.is_empty() {
            parts.push(format!("not scannable (read as native code): {}", self.unscanned.join(", ")));
        }
        parts.join("; ")
    }
}

/// What [`native_code_of`] found in one dependency, and whether the root
/// grants it.
#[derive(Debug, Clone)]
pub struct DepNative {
    pub name: String,
    pub version: String,
    pub package_dir: PathBuf,
    /// Declared in the root's `[dependencies]` (else reached through one).
    pub direct: bool,
    pub code: NativeCode,
    pub granted: bool,
    /// The `[permissions].native` entry that would grant it: its name when
    /// the root depends on it directly, else its origin (a git source, or its
    /// directory relative to the root).
    pub grant_entry: String,
}

/// The native code of the package checked out at `package_dir`, whose
/// `.almd` sources live under `source_dir`.
pub fn native_code_of(package_dir: &Path, source_dir: &Path) -> NativeCode {
    let mut code = NativeCode::default();
    let native_dir = package_dir.join("native");
    if native_dir.is_dir() {
        if std::fs::read_dir(&native_dir).is_err() {
            code.unscanned.push("native/ (cannot be listed)".to_string());
        }
        for (rel, is_module) in native_files(&native_dir, Path::new("")) {
            if is_module {
                code.modules.push(format!("native/{}", rel.display()));
            } else {
                code.assets += 1;
            }
        }
    }
    let toml = package_dir.join("almide.toml");
    if std::fs::symlink_metadata(&toml).is_ok() {
        match crate::project::parse_toml(&toml) {
            Ok(proj) => {
                for nd in proj.native_deps {
                    if !code.crates.contains(&nd.name) {
                        code.crates.push(nd.name);
                    }
                }
            }
            Err(_) => code.unscanned.push("almide.toml (does not parse)".to_string()),
        }
    }
    let mut files = Vec::new();
    almd_files(source_dir, &mut files);
    files.sort();
    for file in files {
        let rel = file.strip_prefix(package_dir).unwrap_or(&file).display().to_string();
        let Some((externs, templates)) = native_fns(&file) else {
            code.unscanned.push(format!("{rel} (cannot be read or parsed)"));
            continue;
        };
        code.externs.extend(externs.into_iter().map(|(name, line)| format!("`{name}` ({rel}:{line})")));
        code.templates.extend(templates.into_iter().map(|(attr, name, line)| format!("@{attr} fn `{name}` ({rel}:{line})")));
    }
    code
}

fn native_files(dir: &Path, rel: &Path) -> Vec<(PathBuf, bool)> {
    let mut names: Vec<_> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.file_name()).collect();
    names.sort();
    let mut out = Vec::new();
    for name in names {
        let path = dir.join(&name);
        let sub = rel.join(&name);
        if path.is_dir() {
            out.extend(native_files(&path, &sub).into_iter().map(|(p, _)| (p, false)));
        } else if rel.as_os_str().is_empty() {
            if path.extension().is_some_and(|e| e == "rs") {
                out.push((sub, true));
            }
        } else {
            out.push((sub, false));
        }
    }
    out
}

pub(crate) fn almd_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let (files, dirs) = crate::resolve::source_entries(dir);
    out.extend(files);
    for d in dirs {
        almd_files(&d, out);
    }
}

const TEMPLATE_ATTRS: &[&str] = &["inline_rust", "intrinsic", "wasm_intrinsic"];

#[allow(clippy::type_complexity)]
fn native_fns(file: &Path) -> Option<(Vec<(String, usize)>, Vec<(String, String, usize)>)> {
    let (mut externs, mut templates) = (Vec::new(), Vec::new());
    let source = std::fs::read_to_string(file).ok()?;
    let tokens = crate::lexer::Lexer::tokenize(&source);
    let mut parser = crate::parser::Parser::new(tokens);
    let program = parser.parse().ok()?;
    if parser.errors.iter().any(|d| d.level == crate::diagnostic::Level::Error) {
        return None;
    }
    for d in &program.decls {
        let crate::ast::Decl::Fn { name, extern_attrs, attrs, span, .. } = d else { continue };
        let line = span.map_or(0, |s| s.line);
        if extern_attrs.iter().any(|a| crate::types::extern_abi::native_extern_kind(a.target.as_str()).is_some()) {
            externs.push((name.to_string(), line));
        }
        if let Some(a) = attrs.iter().find(|a| TEMPLATE_ATTRS.contains(&a.name.as_str())) {
            templates.push((a.name.to_string(), name.to_string(), line));
        }
    }
    Some((externs, templates))
}

fn is_granted(proj: &Project, fd: &FetchedDep) -> bool {
    proj.native_grants.iter().any(|(_, g)| g.covers(&proj.dependencies, &fd.origin))
}

fn relative_to(from: &Path, to: &Path) -> PathBuf {
    let (f, t): (Vec<_>, Vec<_>) = (from.components().collect(), to.components().collect());
    let common = f.iter().zip(&t).take_while(|(a, b)| a == b).count();
    let mut out = PathBuf::new();
    for _ in common..f.len() {
        out.push("..");
    }
    for c in &t[common..] {
        out.push(c);
    }
    out
}

fn grant_entry(proj: &Project, fd: &FetchedDep, direct: bool) -> String {
    match &fd.origin {
        _ if direct => fd.pkg_id.name.clone(),
        crate::project::PackageOrigin::Git { source, .. } => source.to_string(),
        crate::project::PackageOrigin::Path(dir) => {
            let root = std::fs::canonicalize(&proj.root).unwrap_or_else(|_| proj.root.clone());
            let rel = relative_to(&root, dir);
            let text = rel.display().to_string();
            if text.starts_with("..") { text } else { format!("./{text}") }
        }
    }
}

pub fn is_direct(proj: &Project, fd: &FetchedDep) -> bool {
    proj.dependencies.iter().any(|d| d.name == fd.pkg_id.name && crate::project::PackageOrigin::of(d) == fd.origin)
}

pub fn entry_for(proj: &Project, fd: &FetchedDep) -> String {
    grant_entry(proj, fd, is_direct(proj, fd))
}

/// Every fetched dependency of `proj` with the native code it brings.
pub fn survey(proj: &Project, fetched: &[FetchedDep]) -> Vec<DepNative> {
    fetched
        .iter()
        .map(|fd| DepNative {
            name: fd.pkg_id.name.clone(),
            version: crate::project::parse_toml(&fd.package_dir.join("almide.toml"))
                .map(|p| p.package.version)
                .unwrap_or_else(|_| fd.version.clone()),
            package_dir: fd.package_dir.clone(),
            direct: is_direct(proj, fd),
            code: native_code_of(&fd.package_dir, &fd.source_dir),
            granted: is_granted(proj, fd),
            grant_entry: grant_entry(proj, fd, is_direct(proj, fd)),
        })
        .collect()
}

/// The refusal for the dependencies in `deps` that bring native code the
/// root does not grant, or `None` when there are none.
pub fn refusal(proj: &Project, deps: &[DepNative]) -> Option<String> {
    let refused: Vec<&DepNative> = deps.iter().filter(|d| !d.code.is_empty() && !d.granted).collect();
    if refused.is_empty() {
        return None;
    }
    let manifest = proj.root.join("almide.toml");
    let mut msg = String::new();
    for d in &refused {
        let how = if d.direct { "" } else { " (required by another dependency)" };
        msg.push_str(&format!(
            "error: dependency `{}`{} brings native code that {} does not grant\n  {} {} at {}\n  native code: {}\n",
            d.name, how, manifest.display(), d.name, d.version, d.package_dir.display(), d.code.describe()
        ));
        let by_name = proj.native_grants.iter().any(|(_, g)| matches!(g, crate::project::NativeGrant::Direct(n) if *n == d.name));
        if !d.direct && by_name {
            msg.push_str(&format!(
                "  note: the grant \"{}\" names only this manifest's own dependency of that name; a package reached through another dependency is granted by its origin, \"{}\"\n",
                d.name, d.grant_entry
            ));
        }
    }
    let mut names: Vec<String> = proj.native_grants.iter().map(|(entry, _)| entry.clone()).collect();
    names.extend(refused.iter().map(|d| d.grant_entry.clone()));
    let line = format!("native = [{}]", names.iter().map(|n| format!("\"{n}\"")).collect::<Vec<_>>().join(", "));
    msg.push_str("  note: native code is compiled and run by cargo during the build, before and outside every [permissions] check\n");
    msg.push_str(&format!("  hint: if you trust {}, grant it in {}:\n    [permissions]\n    {}",
        refused.iter().map(|d| format!("`{}`", d.name)).collect::<Vec<_>>().join(", "),
        manifest.display(), line));
    Some(msg)
}

/// One line per granted dependency that brings native code.
pub fn granted_lines(deps: &[DepNative]) -> Vec<String> {
    deps.iter()
        .filter(|d| d.granted && !d.code.is_empty())
        .map(|d| format!("note: building native code from `{}` (granted by [permissions].native): {}", d.name, d.code.describe()))
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_grant_scan_and_the_resolver_list_what_package_files_lists() {
        let root = std::env::temp_dir().join(format!("almide-one-enumeration-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let pkg = root.join("pkg");
        let outside = root.join("outside");
        for (path, body) in [
            ("pkg/almide.toml", "[package]\nname = \"pkg\"\n"),
            ("pkg/src/mod.almd", "fn a() -> Int = 1\n"),
            ("pkg/src/native/n.almd", "fn n() -> Int = 1\n"),
            ("pkg/src/.hidden/h.almd", "fn h() -> Int = 1\n"),
            ("pkg/src/target/deep/t.almd", "fn t() -> Int = 1\n"),
            ("pkg/src/notes.txt", "x"),
            ("outside/evil.almd", "fn evil() -> Int = 1\n"),
        ] {
            let p = root.join(path);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, body).unwrap();
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&outside, pkg.join("src/linkdir")).unwrap();
            std::os::unix::fs::symlink(outside.join("evil.almd"), pkg.join("src/linked.almd")).unwrap();
        }
        let src = pkg.join("src");
        let mut scanned = Vec::new();
        super::almd_files(&src, &mut scanned);
        scanned.sort();
        let listed: Vec<std::path::PathBuf> = crate::package_tree::package_files(&pkg, crate::package_tree::Links::Skip)
            .unwrap()
            .into_iter()
            .filter(|(rel, _)| rel.starts_with("src/") && rel.ends_with(".almd"))
            .map(|(_, p)| p)
            .collect();
        let mut listed = listed;
        listed.sort();
        assert_eq!(scanned, listed);
        assert_eq!(scanned.len(), 4, "{scanned:?}");
        assert!(!scanned.iter().any(|p| p.to_string_lossy().contains("link")), "a link was followed: {scanned:?}");
        #[cfg(unix)]
        assert!(crate::package_tree::package_files(&pkg, crate::package_tree::Links::Refuse).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }
}
