use super::cargo_toml::insert_cargo_dep;

#[derive(Default, Debug)]
pub(super) struct CrateInputs {
    packages: Vec<PackageNatives>,
    dep_native_deps: Vec<crate::project::NativeDep>,
    allocator: Option<crate::project::Allocator>,
    native_lock: Option<super::native_lock::NativeLock>,
}

#[derive(Default, Debug)]
struct PackageNatives {
    files: Vec<(std::path::PathBuf, Vec<u8>)>,
    mod_stems: Vec<String>,
}

impl CrateInputs {
    pub(super) fn sets_allocator(&self) -> bool {
        self.allocator.is_some() || self.native_sets_allocator()
    }

    pub(super) fn manifest_sets_allocator(&self) -> bool {
        self.allocator.is_some()
    }

    fn native_sets_allocator(&self) -> bool {
        self.packages.iter().flat_map(|p| p.files.iter()).any(|(_, text)| text.windows(16).any(|w| w == b"global_allocator"))
    }

    pub(super) fn is_empty(&self) -> bool {
        self.allocator.is_none() && self.packages.iter().all(|p| p.files.is_empty() && p.mod_stems.is_empty()) && self.dep_native_deps.is_empty()
    }

    pub(super) fn collect(source_root: Option<&std::path::Path>) -> Result<Self, String> {
        let mut inputs = CrateInputs::default();
        if let Some((source, crates)) = super::gpu::runner() {
            let file = std::path::PathBuf::from(format!("{}.rs", super::gpu::MODULE));
            inputs.packages.push(PackageNatives { files: vec![(file, source.into_bytes())], mod_stems: vec![super::gpu::MODULE.into()] });
            inputs.dep_native_deps.extend(crates);
        }
        let Some(root) = source_root else { return Ok(inputs) };
        inputs.packages.push(PackageNatives::read(root)?);
        let toml_path = root.join("almide.toml");
        if !toml_path.exists() { return Ok(inputs); }
        let proj = crate::project::parse_toml(&toml_path).map_err(|e| format!("parse almide.toml: {}", e))?;
        inputs.allocator = super::build_allocator::for_this_build(proj.allocator);
        if proj.dependencies.is_empty() { return inputs.with_one_allocator(&proj)?.with_native_lock(root, &proj); }
        let fetched = crate::project_fetch::fetch_all_deps(&proj)?;
        super::enforce_native_grants(&proj, &fetched, true)?;
        let mut shipped: std::collections::HashMap<String, crate::project::PkgId> = std::collections::HashMap::new();
        for dep in fetched {
            let natives = PackageNatives::read(&dep.package_dir)?;
            for stem in &natives.mod_stems {
                if let Some(other) = shipped.insert(stem.clone(), dep.pkg_id.clone()) {
                    return Err(two_natives_of_one_name(stem, &other, &dep.pkg_id));
                }
            }
            inputs.packages.push(natives);
            let dep_toml = dep.package_dir.join("almide.toml");
            if let Some(dep_proj) = dep_toml.exists().then(|| crate::project::parse_toml(&dep_toml).ok()).flatten() {
                inputs.dep_native_deps.extend(dep_proj.native_deps);
            }
        }
        inputs.with_one_allocator(&proj)?.with_native_lock(root, &proj)
    }

    fn with_native_lock(mut self, root: &std::path::Path, proj: &crate::project::Project) -> Result<Self, String> {
        self.native_lock = super::native_lock::settle(root, &proj.native_deps, &self.dep_native_deps)?;
        Ok(self)
    }

    pub(super) fn collect_for_library(source_root: Option<&std::path::Path>) -> Result<Self, String> {
        Ok(CrateInputs { allocator: None, ..Self::collect(source_root)? })
    }

    fn with_one_allocator(self, proj: &crate::project::Project) -> Result<Self, String> {
        if proj.allocator.is_some() && self.native_sets_allocator() {
            return Err("[build] allocator in almide.toml sets the program's allocator, and a native module of this build sets it too \
                 (a #[global_allocator] in native/*.rs): a program has one allocator\n  \
                 hint: delete the key, or the native module's #[global_allocator]"
                .to_string());
        }
        Ok(self)
    }

    pub(super) fn cache_key(&self) -> String {
        let mut acc = String::new();
        for (i, pkg) in self.packages.iter().enumerate() {
            acc.push_str(&format!("pkg{}[", i));
            for (path, bytes) in &pkg.files {
                acc.push_str(&format!("{}:{:016x};", path.display(), super::hash64(bytes)));
            }
            acc.push_str(&format!("mods={}", pkg.mod_stems.join(",")));
            acc.push(']');
        }
        if let Some(a) = self.allocator {
            acc.push_str(&format!("allocator:{a:?};"));
        }
        for nd in &self.dep_native_deps {
            acc.push_str(&format!("dep:{}={}@{};", nd.name, nd.spec, nd.target.as_deref().unwrap_or("")));
        }
        if let Some(lock) = &self.native_lock {
            acc.push_str(&format!("native-lock:{:016x};", super::hash64(lock.bytes())));
        }
        acc
    }

    pub(super) fn seed_cargo_lock(&self, project_dir: &std::path::Path) -> Result<(), String> {
        self.native_lock.as_ref().map_or(Ok(()), |lock| lock.seed(project_dir))
    }

    pub(super) fn lock_cargo_build(&self, project_dir: &std::path::Path, cmd: &mut std::process::Command) -> Result<(), String> {
        let Some(lock) = &self.native_lock else { return Ok(()) };
        lock.resolve_and_check(project_dir)?;
        cmd.arg("--locked");
        Ok(())
    }

    pub(super) fn apply(&self, code: &mut String, src_dir: &std::path::Path, cargo_toml: &mut String) -> Result<(), String> {
        for pkg in &self.packages {
            pkg.apply(code, src_dir)?;
        }
        for nd in &self.dep_native_deps {
            insert_cargo_dep(cargo_toml, nd);
        }
        if self.allocator.is_some() {
            for nd in super::build_allocator::crates() {
                insert_cargo_dep(cargo_toml, &nd);
            }
            let pos = crate_root_insert_pos(code);
            code.insert_str(pos, super::build_allocator::ITEM);
        }
        Ok(())
    }

    pub(super) fn set_cargo_env(&self, cmd: &mut std::process::Command) {
        if self.allocator.is_some() {
            super::build_allocator::pass_to_cargo(cmd);
        }
    }
}

fn two_natives_of_one_name(stem: &str, one: &crate::project::PkgId, other: &crate::project::PkgId) -> String {
    format!(
        "error: two packages of this build ship `native/{stem}.rs`: {one} and {other}\n  \
         note: the native files of a build are modules of one Rust crate, so one name can hold only one of them\n  \
         hint: make every package ask for one version of `{}`, or rename the file in one of the packages",
        other.name
    )
}

impl PackageNatives {
    fn read(root: &std::path::Path) -> Result<Self, String> {
        let mut pkg = PackageNatives::default();
        let native_dir = root.join("native");
        if !native_dir.is_dir() { return Ok(pkg); }
        for entry in sorted_entries(&native_dir)? {
            let path = native_dir.join(&entry);
            if path.extension().is_some_and(|e| e == "rs") && path.is_file() {
                let stem = path.file_stem()
                    .ok_or_else(|| format!("native module path has no file stem: {}", path.display()))?
                    .to_string_lossy().to_string();
                let content = std::fs::read(&path)
                    .map_err(|e| format!("failed to read {}: {}", path.display(), e))?;
                pkg.files.push((std::path::PathBuf::from(&entry), content));
                pkg.mod_stems.push(stem);
            } else if path.is_dir() {
                read_tree(&path, std::path::Path::new(&entry), &mut pkg.files)?;
            }
        }
        Ok(pkg)
    }

    fn apply(&self, code: &mut String, src_dir: &std::path::Path) -> Result<(), String> {
        for (rel, bytes) in &self.files {
            let dst = src_dir.join(rel);
            if let Some(parent) = dst.parent() {
                std::fs::create_dir_all(parent).map_err(|e| format!("failed to create {}: {}", parent.display(), e))?;
            }
            std::fs::write(&dst, bytes).map_err(|e| format!("failed to write {}: {}", dst.display(), e))?;
        }
        if self.mod_stems.is_empty() { return Ok(()); }
        let mod_decls: String = self.mod_stems.iter().map(|s| format!("mod {};\n", s)).collect();
        let pos = crate_root_insert_pos(code);
        code.insert_str(pos, &mod_decls);
        Ok(())
    }
}

pub(crate) fn native_rust_text(file: &str) -> String {
    let Some(toml_path) = crate::project::manifest_for_entry(file) else { return String::new() };
    let root = toml_path.parent().map(std::path::Path::to_path_buf).unwrap_or_else(|| ".".into());
    let mut roots = vec![root.clone()];
    if let Ok(proj) = crate::project::parse_toml(&toml_path) {
        if !proj.dependencies.is_empty() {
            if let Ok(fetched) = crate::project_fetch::fetch_all_deps(&proj) {
                roots.extend(fetched.into_iter().map(|d| d.package_dir));
            }
        }
    }
    let mut text = String::new();
    for root in roots.iter().filter(|r| r.join("native").is_dir()) {
        let Ok(pkg) = PackageNatives::read(root) else { continue };
        for (path, bytes) in &pkg.files {
            if path.extension().is_some_and(|e| e == "rs") {
                text.push_str(&String::from_utf8_lossy(bytes));
                text.push('\n');
            }
        }
    }
    text
}

fn crate_root_insert_pos(code: &str) -> usize {
    let mut offset = 0;
    let mut after_attr = 0;
    for line in code.split_inclusive('\n') {
        let t = line.trim();
        if t.starts_with("#![") {
            after_attr = offset + line.len();
        } else if !(t.is_empty() || t.starts_with("//")) {
            break;
        }
        offset += line.len();
    }
    after_attr
}

fn sorted_entries(dir: &std::path::Path) -> Result<Vec<std::ffi::OsString>, String> {
    let entries = std::fs::read_dir(dir).map_err(|e| format!("failed to read {}: {}", dir.display(), e))?;
    let mut names: Vec<_> = entries.flatten().map(|e| e.file_name()).collect();
    names.sort();
    Ok(names)
}

fn read_tree(dir: &std::path::Path, rel: &std::path::Path, out: &mut Vec<(std::path::PathBuf, Vec<u8>)>) -> Result<(), String> {
    for name in sorted_entries(dir)? {
        let src = dir.join(&name);
        let dst = rel.join(&name);
        if src.is_dir() {
            read_tree(&src, &dst, out)?;
        } else {
            let bytes = std::fs::read(&src).map_err(|e| format!("failed to read {}: {}", src.display(), e))?;
            out.push((dst, bytes));
        }
    }
    Ok(())
}

pub(super) fn build_environment_key(project_dir: &std::path::Path) -> String {
    let recipe = super::hash64(
        concat!(
            include_str!("cargo_build.rs"),
            include_str!("cargo_toml.rs"),
            include_str!("crate_inputs.rs"),
            include_str!("build_allocator.rs"),
            include_str!("cargo_ice.rs"),
            include_str!("native_target.rs"),
            include_str!("std_split.rs"),
            include_str!("native_lock.rs"),
        )
        .as_bytes(),
    );
    let mut acc = format!("recipe={:016x};rustc={};", recipe, toolchain_identity());
    let mut vars = env_pairs(env_shapes_the_binary);
    vars.sort();
    for (k, v) in vars {
        acc.push_str(&format!("{}={};", k, v));
    }
    let cargo_home = std::env::var_os("CARGO_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".cargo")));
    let config_dirs = project_dir.ancestors().map(|d| d.join(".cargo")).chain(cargo_home);
    for dir in config_dirs {
        for name in ["config", "config.toml"] {
            let path = dir.join(name);
            if let Ok(bytes) = std::fs::read(&path) {
                acc.push_str(&format!("{}:{:016x};", path.display(), super::hash64(&bytes)));
            }
        }
    }
    acc
}

fn env_shapes_the_binary(name: &str) -> bool {
    matches!(
        name,
        "RUSTFLAGS" | "CARGO_ENCODED_RUSTFLAGS" | "CARGO_BUILD_RUSTFLAGS" | "RUSTC" | "RUSTC_WRAPPER"
            | "CARGO_BUILD_RUSTC" | "CARGO_BUILD_RUSTC_WRAPPER" | "ALMIDE_NO_RTLIB" | "ALMIDE_RELEASE_STD_UNSPLIT"
    ) || name.starts_with("CARGO_PROFILE_")
        || (name.starts_with("CARGO_TARGET_") && (name.ends_with("_RUSTFLAGS") || name.ends_with("_LINKER")))
}

pub(super) fn toolchain_identity() -> &'static str {
    static ID: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    ID.get_or_init(|| {
        super::rustc_floor::version_output(&crate::find_rustc())
            .map(|out| out.trim().replace('\n', "|"))
            .unwrap_or_default()
    })
}

pub(super) fn prefetch_toolchain_identity() {
    let _ = super::rustc_floor::version_output(&super::rustc_floor::locate_rustc());
}

pub(super) fn env_pairs(keep: impl Fn(&str) -> bool) -> Vec<(String, String)> {
    std::env::vars_os()
        .filter_map(|(k, v)| {
            let k = k.into_string().ok()?;
            keep(&k).then(|| (k, v.into_string().unwrap_or_else(|v| format!("{v:?}"))))
        })
        .collect()
}

#[cfg(test)]
#[path = "../../tests/support/novel.rs"]
mod novel;

#[cfg(test)]
mod backstop_tests {
    use super::novel;

    #[test]
    fn novel_an_ungranted_fresh_dependency_is_refused_at_the_injection_point() {
        let td = tempfile::TempDir::new().unwrap();
        let dep = novel::ident("natdep");
        let f = novel::ident("native_fn");
        let root = td.path().join("app");
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::create_dir_all(td.path().join(&dep).join("src")).unwrap();
        std::fs::write(td.path().join(&dep).join("almide.toml"), format!("[package]\nname = \"{dep}\"\nversion = \"0.1.0\"\n")).unwrap();
        std::fs::write(
            td.path().join(&dep).join("src/mod.almd"),
            format!("@extern(rust, \"std::process\", \"id\")\npub fn {f}() -> Int = _\n"),
        )
        .unwrap();
        std::fs::write(root.join("src/main.almd"), "effect fn main() -> Unit = println(\"x\")\n").unwrap();
        let manifest = |grant: &str| {
            format!("[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\n{dep} = {{ path = \"../{dep}\" }}\n{grant}")
        };
        std::fs::write(root.join("almide.toml"), manifest("")).unwrap();
        let refused = super::CrateInputs::collect(Some(&root)).expect_err("an ungranted fresh dependency's @extern was admitted at the injection point");
        assert!(refused.contains(&format!("dependency `{dep}`")) && refused.contains("brings native code"), "{refused}");
        std::fs::write(root.join("almide.toml"), manifest(&format!("\n[permissions]\nnative = [\"{dep}\"]\n"))).unwrap();
        assert!(super::CrateInputs::collect(Some(&root)).is_ok(), "the granted twin must be collected");
    }
}
