//! What a native build copies into the generated crate (`CrateInputs`) and
//! what outside it shapes the binary (`build_environment_key`) — the two
//! halves of the native build cache key (#3091).

use super::cargo_toml::insert_cargo_dep;

/// Everything a build copies INTO the generated crate besides the generated
/// source itself: the `native/` tree of the building package and of every
/// dependency package reached through `almide.toml`, plus those dependency
/// packages' `[native-deps]` (#3091).
///
/// It is collected ONCE, before the native build cache is consulted, and the
/// same value is both hashed into the cache key ([`CrateInputs::cache_key`])
/// and written into the crate ([`CrateInputs::apply`]). The key therefore
/// covers exactly the bytes the build ships, by construction: there is no
/// second list of "things that shape the binary" to keep in step with the
/// copy. That second list is what #3091 was — the key hashed the building
/// package's `native/` (#887) while the copy also pulled in every
/// dependency's, so editing only a dependency's native module was a cache hit
/// that shipped the previous binary.
#[derive(Default, Debug)]
pub(super) struct CrateInputs {
    /// One entry per package, in injection order (the building package
    /// first, then its dependencies depth-first).
    packages: Vec<PackageNatives>,
    /// The `[native-deps]` of dependency packages, in visit order. (The
    /// building package's own are passed separately as `native_deps`.)
    dep_native_deps: Vec<crate::project::NativeDep>,
    /// `[build] allocator` of the building package, when this build's target
    /// takes it (`build_allocator::for_this_build`). A dependency's `[build]`
    /// decides nothing: a program has one allocator, and it is the program's.
    allocator: Option<crate::project::Allocator>,
    /// `almide-native.lock` as this build uses it (`native_lock::settle`):
    /// the resolved closure of every `[native-deps]` above and of the
    /// building package's own. `None` when the build declares no crate.
    native_lock: Option<super::native_lock::NativeLock>,
}

#[derive(Default, Debug)]
struct PackageNatives {
    /// `(path under the crate's src/, contents)`, sorted by path.
    files: Vec<(std::path::PathBuf, Vec<u8>)>,
    /// The `native/*.rs` stems that get a `mod <stem>;`, sorted.
    mod_stems: Vec<String>,
}

impl CrateInputs {
    /// Whether this build replaces the default allocator (#5130): by the
    /// manifest's key, or by a native module.
    pub(super) fn sets_allocator(&self) -> bool {
        self.allocator.is_some() || self.native_sets_allocator()
    }

    /// Whether `[build] allocator` sets the allocator of this build.
    pub(super) fn manifest_sets_allocator(&self) -> bool {
        self.allocator.is_some()
    }

    /// Whether a native module sets the program's allocator — a
    /// `#[global_allocator]` in a `native/*.rs` shim, as a `[native-deps]`
    /// allocator such as mimalloc is installed (#5130).
    fn native_sets_allocator(&self) -> bool {
        self.packages.iter().flat_map(|p| p.files.iter()).any(|(_, text)| text.windows(16).any(|w| w == b"global_allocator"))
    }

    /// Nothing to copy into the crate and no dependency to declare.
    pub(super) fn is_empty(&self) -> bool {
        self.allocator.is_none() && self.packages.iter().all(|p| p.files.is_empty() && p.mod_stems.is_empty()) && self.dep_native_deps.is_empty()
    }

    /// Read the `native/` trees and dependency `[native-deps]` reachable from
    /// `source_root`, and settle `almide-native.lock` for them
    /// (`native_lock::settle`: under `--locked` a missing or drifted lock is
    /// refused here, before the cache is consulted). Nothing else is written.
    ///
    /// The dependency packages are the ones module resolution selected:
    /// `project_fetch::fetch_all_deps`, the function the compiler resolves
    /// `import`s through, honouring `almide.lock` and MVS. Each package's
    /// `native/` is read from the same checkout its `.almd` sources came
    /// from (#3094). This used to be a second walk that re-fetched each
    /// manifest entry WITHOUT the lock, so a locked branch dependency built
    /// the branch head's natives against the locked commit's `@extern`s, and
    /// an MVS-raised package copied the natives of both versions.
    pub(super) fn collect(source_root: Option<&std::path::Path>) -> Result<Self, String> {
        let mut inputs = CrateInputs::default();
        let Some(root) = source_root else { return Ok(inputs) };
        inputs.packages.push(PackageNatives::read(root)?);
        let toml_path = root.join("almide.toml");
        if !toml_path.exists() { return Ok(inputs); }
        let proj = crate::project::parse_toml(&toml_path).map_err(|e| format!("parse almide.toml: {}", e))?;
        inputs.allocator = super::build_allocator::for_this_build(proj.allocator);
        if proj.dependencies.is_empty() { return inputs.with_one_allocator(&proj)?.with_native_lock(root, &proj); }
        let fetched = crate::project_fetch::fetch_all_deps(&proj)?;
        // The injection point itself refuses an ungranted dependency's native
        // code (#4093), whichever command reached it; `dispatch` refuses the
        // same graph earlier, on every target.
        super::enforce_native_grants(&proj, &fetched, true)?;
        for dep in fetched {
            inputs.packages.push(PackageNatives::read(&dep.package_dir)?);
            let dep_toml = dep.package_dir.join("almide.toml");
            if let Some(dep_proj) = dep_toml.exists().then(|| crate::project::parse_toml(&dep_toml).ok()).flatten() {
                inputs.dep_native_deps.extend(dep_proj.native_deps);
            }
        }
        inputs.with_one_allocator(&proj)?.with_native_lock(root, &proj)
    }

    /// Settle `almide-native.lock` for the package at `root` and the
    /// dependency `[native-deps]` collected so far (`native_lock::settle`).
    fn with_native_lock(mut self, root: &std::path::Path, proj: &crate::project::Project) -> Result<Self, String> {
        self.native_lock = super::native_lock::settle(root, &proj.native_deps, &self.dep_native_deps)?;
        Ok(self)
    }

    /// [`Self::collect`] for a `--cdylib` build: a library is loaded into a
    /// program that has its own allocator and its own huge-page setting, so
    /// the manifest's key installs nothing in it.
    pub(super) fn collect_for_library(source_root: Option<&std::path::Path>) -> Result<Self, String> {
        Ok(CrateInputs { allocator: None, ..Self::collect(source_root)? })
    }

    /// Refuse a manifest that names an allocator beside a native module that
    /// installs one (#5130): rustc would report two `#[global_allocator]`s in
    /// generated code. Refused for every target, not only the musl ones the
    /// key acts on, so the contradiction is found where the program is
    /// written and not first in its release build.
    fn with_one_allocator(self, proj: &crate::project::Project) -> Result<Self, String> {
        if proj.allocator.is_some() && self.native_sets_allocator() {
            return Err("[build] allocator in almide.toml sets the program's allocator, and a native module of this build sets it too \
                 (a #[global_allocator] in native/*.rs): a program has one allocator\n  \
                 hint: delete the key, or the native module's #[global_allocator]"
                .to_string());
        }
        Ok(self)
    }

    /// The cache-key component for these inputs: every file's crate path and
    /// content digest, every `mod` declaration, every dependency native dep.
    /// Empty when there is nothing to inject.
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

    /// Start the generated crate in `project_dir` from `almide-native.lock`,
    /// so cargo builds the locked versions of the `[native-deps]` closure
    /// (and resolves only the crates the runtime adds). Without a lock the
    /// crate's `Cargo.lock` is left as it is.
    pub(super) fn seed_cargo_lock(&self, project_dir: &std::path::Path) -> Result<(), String> {
        self.native_lock.as_ref().map_or(Ok(()), |lock| lock.seed(project_dir))
    }

    /// Before cargo compiles the crate in `project_dir` (seeded, manifest
    /// written): with a lock, resolve the crate's full `Cargo.lock` without
    /// building and hold it to `almide-native.lock` crate for crate
    /// (`NativeLock::resolve_and_check`), and pass `--locked` to the
    /// compiling cargo so it builds exactly what was checked. Every route
    /// that runs cargo calls it. Without a lock nothing changes.
    pub(super) fn lock_cargo_build(&self, project_dir: &std::path::Path, cmd: &mut std::process::Command) -> Result<(), String> {
        let Some(lock) = &self.native_lock else { return Ok(()) };
        lock.resolve_and_check(project_dir)?;
        cmd.arg("--locked");
        Ok(())
    }

    /// Write the collected files into `src_dir`, declare their modules in
    /// `code`, and add the dependency native deps to `cargo_toml`, the
    /// generated manifest's text before it is written.
    ///
    /// The manifest is edited in memory, never on disk: the caller owns the
    /// single write of `Cargo.toml`, after every edit. This used to read the
    /// file back, append and rewrite it, so the manifest had two writers, and
    /// when the caller's write moved below this call (d143d1f8d) it replaced
    /// the file with text that never had the dependency crates (#4521).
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

    /// What these inputs need in the environment of the cargo that builds them.
    pub(super) fn set_cargo_env(&self, cmd: &mut std::process::Command) {
        if self.allocator.is_some() {
            super::build_allocator::pass_to_cargo(cmd);
        }
    }
}

impl PackageNatives {
    /// `<root>/native/*.rs` become modules; subdirectories (assets such as
    /// `native/wgsl/*.wgsl`, `include_str!`d by the modules) travel with them
    /// whole. Other plain files in `native/` are not copied.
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
        // At the crate root, right after the leading inner attributes
        // (`#![allow(..)]`), which must stay first. The first `\nuse ` used to
        // be the anchor — the preamble's crate-level `use std::collections::…`
        // — and with that import gone (#4284) it lands inside a nested module.
        let pos = crate_root_insert_pos(code);
        code.insert_str(pos, &mod_decls);
        Ok(())
    }
}

/// The text of every Rust file under the `native/` trees the native build of
/// `file` compiles: the building package's and each dependency package's, as
/// [`CrateInputs::collect`] reads them. The v1 render reads it to keep the
/// module functions that code calls back into (#3424). Reads only; a manifest
/// or dependency that cannot be read contributes nothing here and is reported
/// by the build's own collection.
pub(crate) fn native_rust_text(file: &str) -> String {
    // The package the build compiles: the one lookup (#4830), never the cwd.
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

/// The byte offset just past the crate's leading inner attributes: the leading
/// run of blank lines, `//` comments and `#![..]` lines, cut after its last
/// `#![..]` line (offset 0 when there is none). An item declared there sits at
/// the crate root, never inside a module the emitted code opens later.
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

/// The entry names of `dir`, sorted, so the collected inputs (and the key
/// hashed from them) do not depend on the filesystem's listing order.
fn sorted_entries(dir: &std::path::Path) -> Result<Vec<std::ffi::OsString>, String> {
    let entries = std::fs::read_dir(dir).map_err(|e| format!("failed to read {}: {}", dir.display(), e))?;
    let mut names: Vec<_> = entries.flatten().map(|e| e.file_name()).collect();
    names.sort();
    Ok(names)
}

/// Every file under `dir`, recorded at `rel/<path below dir>`.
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

/// Everything OUTSIDE the generated crate that shapes the binary cargo or
/// rustc produces from it — the cache-key component for the build's
/// environment, next to [`CrateInputs::cache_key`] for its contents (#3091).
///
/// - **The recipe**: this file, `cargo_build.rs`, `cargo_toml.rs`,
///   `build_allocator.rs`, `cargo_ice.rs`, `native_target.rs`, `std_split.rs` and `native_lock.rs` as compiled into this
///   almide — the Cargo.toml templates (opt-level is load-bearing for
///   correctness, see [`GENERATED_CARGO_TOML`]), the rustc/cargo invocations
///   of every build path, the injection. The sources themselves are hashed,
///   so an edit to any of them is a new key without anyone remembering to
///   bump a revision.
/// - **The toolchain**: `rustc -vV` (version, commit, host). A toolchain
///   update that changes codegen is a new binary.
/// - **Flags cargo and rustc read from the environment**: `RUSTFLAGS` and its
///   spellings, `RUSTC`/`RUSTC_WRAPPER`, `CARGO_PROFILE_*` (which override the
///   templates' profiles), per-target rustflags/linker, and
///   `ALMIDE_NO_RTLIB` (which picks the build path) and
///   `ALMIDE_RELEASE_STD_UNSPLIT` (which turns the release backtrace split off).
/// - **Cargo config files** cargo would read for a build in `project_dir`:
///   `.cargo/config{,.toml}` in it and every ancestor, and in `CARGO_HOME`.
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

/// Is `name` an environment variable that changes what cargo/rustc emit?
fn env_shapes_the_binary(name: &str) -> bool {
    matches!(
        name,
        "RUSTFLAGS" | "CARGO_ENCODED_RUSTFLAGS" | "CARGO_BUILD_RUSTFLAGS" | "RUSTC" | "RUSTC_WRAPPER"
            | "CARGO_BUILD_RUSTC" | "CARGO_BUILD_RUSTC_WRAPPER" | "ALMIDE_NO_RTLIB" | "ALMIDE_RELEASE_STD_UNSPLIT"
    ) || name.starts_with("CARGO_PROFILE_")
        || (name.starts_with("CARGO_TARGET_") && (name.ends_with("_RUSTFLAGS") || name.ends_with("_LINKER")))
}

/// `rustc -vV` of the rustc on PATH, once per process. Empty when it cannot
/// be run (the build then fails on its own).
pub(super) fn toolchain_identity() -> &'static str {
    static ID: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    ID.get_or_init(|| {
        super::rustc_floor::version_output(&crate::find_rustc())
            .map(|out| out.trim().replace('\n', "|"))
            .unwrap_or_default()
    })
}

/// Warm [`toolchain_identity`]'s `rustc -vV` (#4683): a process spawn of
/// about 10 ms that every native build waits on when it computes its cache
/// key. Run on a side thread while the frontend works, it leaves the answer in
/// the same per-process memo the key reads later, so the key itself is
/// unchanged. It never exits or reports: a missing or too-old rustc is still
/// refused by `crate::find_rustc` on the build thread, in its usual place.
pub(super) fn prefetch_toolchain_identity() {
    let _ = super::rustc_floor::version_output(&super::rustc_floor::locate_rustc());
}

/// The environment's `(name, value)` pairs whose name `keep` selects, for a
/// cache key. `std::env::vars` panics on the first variable that is not
/// UTF-8 — any such variable anywhere in the environment made `almide run`
/// and `almide build` abort (#4388). A name that is not UTF-8 is never one
/// the key reads; a value that is not UTF-8 enters the key in its escaped
/// `Debug` spelling, so it still separates two environments.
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

    /// native.crate-inputs-backstop (decision row; its c2 novel item): the
    /// injection point itself refuses an ungranted dependency's native code,
    /// whichever command reached it. A fresh dependency, under a fresh name,
    /// whose only native code is one `@extern(rust)` fn (no `native/` tree,
    /// no `[native-deps]`) is refused by `CrateInputs::collect` — the site, not
    /// the earlier dispatch gate. Its granted twin is collected.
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
