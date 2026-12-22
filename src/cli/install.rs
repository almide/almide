use std::path::{Path, PathBuf};

use crate::project::Dependency;
use crate::project_fetch;
use crate::err;

pub fn cmd_install(
    spec: &str,
    tag: Option<&str>,
    branch: Option<&str>,
    name_override: Option<&str>,
    bin_dir: Option<&Path>,
    target: Option<&str>,
    grants: InstallGrants<'_>,
) {
    let InstallGrants { force, trust, allow_native } = grants;
    if let Err(e) = check_install_trust(spec, trust) {
        err(&e);
        std::process::exit(1);
    }
    if let Some(Err(e)) = name_override.map(check_bin_name) {
        err(&format!("error: --name {e}"));
        std::process::exit(1);
    }
    let src_dir = match resolve_source(spec, tag, branch) {
        Ok(p) => p,
        Err(e) => {
            err(&format!("error: {}", e));
            std::process::exit(1);
        }
    };

    let almide_toml = src_dir.join("almide.toml");
    if !almide_toml.is_file() {
        err(&format!(
            "error: {} is not an Almide project (no almide.toml)",
            src_dir.display()
        ));
        std::process::exit(1);
    }
    let project = match crate::project::parse_toml(&almide_toml) {
        Ok(p) => p,
        Err(e) => {
            err(&format!("error: failed to read {}: {}", almide_toml.display(), e));
            std::process::exit(1);
        }
    };

    let bin_name = name_override
        .map(String::from)
        .unwrap_or_else(|| project.package.name.clone());
    if bin_name.is_empty() {
        err(&format!(
            "error: package has no name; pass --name or set [package].name in almide.toml"
        ));
        std::process::exit(1);
    }
    if let Err(e) = check_bin_name(&bin_name) {
        err(&format!("error: the package name {e}; pass --name with a plain name"));
        std::process::exit(1);
    }

    let native = crate::native_grant::native_code_of(&src_dir, &src_dir.join("src"));
    if !native.is_empty() {
        if !allow_native {
            err(&format!(
                "error: refusing to install {spec}: it compiles native code, which runs with your rights at build time\n  native code: {}\n  hint: read it, then rerun with --allow-native if you trust it",
                native.describe()
            ));
            std::process::exit(1);
        }
        err(&format!("note: --allow-native: building its native code: {}", native.describe()));
    }

    let install_dir = bin_dir
        .map(|p| p.to_path_buf())
        .unwrap_or_else(default_install_dir);
    if let Err(e) = std::fs::create_dir_all(&install_dir) {
        err(&format!(
            "error: failed to create {}: {}",
            install_dir.display(),
            e
        ));
        std::process::exit(1);
    }
    let install_path = install_dir.join(&bin_name);
    if let Err(e) = check_destination(&install_dir, &install_path, &bin_name, force) {
        err(&format!("error: {e}"));
        std::process::exit(1);
    }
    let staged_path = install_dir.join(format!(".{}.almide-install-{}", bin_name, std::process::id()));

    let entry_rel = "src/main.almd";
    let entry = src_dir.join(entry_rel);
    if !entry.is_file() {
        err(&format!(
            "error: entry point {}/{} not found",
            src_dir.display(),
            entry_rel
        ));
        std::process::exit(1);
    }

    err(&format!(
        "Installing {} from {}...",
        bin_name,
        src_dir.display()
    ));

    let prev_cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    if let Err(e) = std::env::set_current_dir(&src_dir) {
        err(&format!(
            "error: failed to chdir to {}: {}",
            src_dir.display(),
            e
        ));
        std::process::exit(1);
    }

    let install_path_str = staged_path.to_string_lossy().to_string();
    crate::cli::cmd_build(crate::cli::BuildArgs {
        file: entry_rel,
        output: Some(&install_path_str),
        target,
        release: true,
        fast: false,
        target_cpu: None,
        print_release_rustflags: false,
        unchecked_index: false,
        no_check: false,
        repr_c: false,
        cdylib: false,
        emit_unverified: false,
        verified: false,
        native_verified: true,
        wasm_opt: false,
        component: false,
        heap_cap: None,
        host: None,
        debug: false,
        explain_copies: None,
        buf_memory: false,
    });

    let _ = std::env::set_current_dir(&prev_cwd);

    if staged_path.is_file() {
        if install_path.exists() || install_path.symlink_metadata().is_ok() {
            err(&format!("replacing {}", install_path.display()));
        }
        if let Err(e) = std::fs::rename(&staged_path, &install_path) {
            let _ = std::fs::remove_file(&staged_path);
            err(&format!("error: cannot install {}: {}", install_path.display(), e));
            std::process::exit(1);
        }
        record_installed(&install_dir, &bin_name);
    }

    if install_path.is_file() {
        err("");
        err(&format!("✓ Installed {} to {}", bin_name, install_path.display()));
    } else {
        err(&format!(
            "error: build appeared to succeed but {} was not produced",
            install_path.display()
        ));
        std::process::exit(1);
    }
}

fn resolve_source(
    spec: &str,
    tag: Option<&str>,
    branch: Option<&str>,
) -> Result<PathBuf, String> {
    if spelled_local(spec) {
        let p = Path::new(spec);
        if !p.is_dir() {
            return Err(format!("error: {spec} is not a directory"));
        }
        return p
            .canonicalize()
            .map_err(|e| format!("canonicalize {}: {}", p.display(), e));
    }

    let (name, src, default_tag) = match written_source(spec) {
        Some(src) => {
            let src = src?;
            let name = src.path.last().map(|s| s.as_str().to_string()).unwrap_or_else(|| "unknown".to_string());
            (name, src, None)
        }
        None => {
            let (name, url, tag) = project_fetch::resolve_package_spec(spec);
            let src = crate::git_source::GitSource::parse(&url).map_err(|e| format!("error: {e}"))?;
            (name, src, tag)
        }
    };

    let as_ref = |what: &str, text: String| {
        crate::git_source::GitRef::parse(&text).map_err(|why| format!("error: --{what} `{}` is not a ref name: {why}", text.escape_debug()))
    };
    let dep = Dependency {
        name,
        git: Some(src.clone()),
        tag: tag.map(String::from).or(default_tag).map(|t| as_ref("tag", t)).transpose()?,
        branch: branch.map(String::from).map(|b| as_ref("branch", b)).transpose()?,
        version: None,
        path: None,
        subdir: None,
        declared_at: None,
    };
    if dep.tag.is_none() {
        let ref_name = dep.branch.as_deref().unwrap_or("HEAD").to_string();
        let head = project_fetch::git_remote_head(&src, &ref_name)?;
        err(&format!("Resolved {} {} -> {}", dep.name, ref_name, head.short()));
        return project_fetch::fetch_dep_with_lock(&dep, Some(&head));
    }
    project_fetch::fetch_dep(&dep)
}

/// `user@host:path`), read into a [`crate::git_source::GitSource`]; `None`
fn written_source(spec: &str) -> Option<Result<crate::git_source::GitSource, String>> {
    (spec.contains("://") || spec.contains('@') && spec.contains(':'))
        .then(|| crate::git_source::GitSource::parse(spec).map_err(|e| format!("error: {e}")))
}

fn check_bin_name(name: &str) -> Result<(), String> {
    crate::project::check_plain_name(name)
}

const INSTALL_RECEIPT: &str = ".almide-installed";

fn installed_names(install_dir: &Path) -> Vec<String> {
    std::fs::read_to_string(install_dir.join(INSTALL_RECEIPT))
        .map(|s| s.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect())
        .unwrap_or_default()
}

fn record_installed(install_dir: &Path, name: &str) {
    let mut names = installed_names(install_dir);
    if !names.iter().any(|n| n == name) {
        names.push(name.to_string());
        let _ = std::fs::write(install_dir.join(INSTALL_RECEIPT), names.join("\n") + "\n");
    }
}

fn check_destination(install_dir: &Path, path: &Path, name: &str, force: bool) -> Result<(), String> {
    let Ok(md) = path.symlink_metadata() else { return Ok(()) };
    if force {
        return Ok(());
    }
    if md.file_type().is_symlink() {
        return Err(format!("{} is a symlink; pass --force to replace the link (its target is never written)", path.display()));
    }
    if installed_names(install_dir).iter().any(|n| n == name) {
        return Ok(());
    }
    Err(format!(
        "{} already exists and was not installed by almide; pass --force to replace it",
        path.display()
    ))
}

/// What the caller granted an install (#4183, #4184).
pub struct InstallGrants<'a> {
    /// Replace a file almide did not install.
    pub force: bool,
    /// The owner the caller trusts for this spec (`--trust`).
    pub trust: Option<&'a str>,
    /// Compile the package's own native code.
    pub allow_native: bool,
}

fn spelled_local(spec: &str) -> bool {
    matches!(spec, "." | "..") || spec.starts_with("./") || spec.starts_with("../") || Path::new(spec).is_absolute()
}

fn spec_source(spec: &str) -> Option<Result<crate::git_source::GitSource, String>> {
    if spelled_local(spec) {
        return None;
    }
    Some(written_source(spec).unwrap_or_else(|| {
        crate::git_source::GitSource::parse(&project_fetch::resolve_package_spec(spec).1).map_err(|e| format!("error: {e}"))
    }))
}

fn check_install_trust(spec: &str, trust: Option<&str>) -> Result<(), String> {
    let Some(src) = spec_source(spec) else {
        return match trust {
            Some(t) => Err(format!("error: --trust {t}: {spec} is a local directory, which needs no trust")),
            None => Ok(()),
        };
    };
    let src = src?;
    let owner = src.owner();
    match trust.map(crate::trust::owner_arg) {
        Some(Ok(t)) if t.covers(&src) => Ok(()),
        Some(Ok(t)) => Err(format!(
            "error: --trust {t} does not match the owner of {src} ({owner})\n  hint: --trust must name the owner the source belongs to"
        )),
        Some(Err(e)) => Err(format!("error: --trust: {e}")),
        None if crate::trust::is_trusted(&[], &src) => Ok(()),
        None => Err(format!(
            "error: refusing to install {spec}: its owner is not trusted\n  source: {src}\n  owner: {owner}\n  hint: if you asked for this exact repository, rerun with --trust {owner}"
        )),
    }
}

fn default_install_dir() -> PathBuf {
    if let Some(env_dir) = almide_base::env::var("ALMIDE_INSTALL") {
        return PathBuf::from(env_dir);
    }
    if let Ok(home) = std::env::var("HOME") {
        return PathBuf::from(home).join(".local").join("bin");
    }
    PathBuf::from(".")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn install_trust_follows_the_add_rule() {
        assert!(check_install_trust("github.com/almide/almide-bindgen", None).is_ok());
        let e = check_install_trust("github.com/someone/tool", None).unwrap_err();
        assert!(e.contains("its owner is not trusted") && e.contains("--trust github.com/someone"), "{e}");
        assert!(check_install_trust("github.com/someone/tool", Some("someone")).is_ok());
        assert!(check_install_trust("https://github.com/someone/tool", Some("github.com/someone")).is_ok());
        let e = check_install_trust("github.com/someone/tool", Some("other")).unwrap_err();
        assert!(e.contains("does not match"), "{e}");
    }
}
