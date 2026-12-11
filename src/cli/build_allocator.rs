//! `[build] allocator = "mimalloc"` (#5130): a musl binary that allocates
//! through mimalloc and runs without transparent huge pages, for a program
//! with no Rust of its own.
//!
//! Two things are written into the generated crate and one into cargo's
//! environment:
//!
//! - the two crates of [`CRATES`] and [`ITEM`], the `#[global_allocator]`
//!   static a Rust program would write itself;
//! - [`NO_HUGE_PAGES`] for the target's C compiler. mimalloc reads its
//!   `allow_thp` option in a constructor the loader runs before `main`, and
//!   when the option is off calls `prctl(PR_SET_THP_DISABLE)` for the process.
//!   The macro is that option's compile-time default, so `MIMALLOC_ALLOW_THP`
//!   in the environment still decides, and no `unsafe` is written for it. The
//!   crate's own `no_thp` feature is not the same switch: it defines
//!   `MI_NO_THP`, which only stops mimalloc asking for huge pages and leaves
//!   a system whose THP setting is `always` handing them out.
//!
//! The key is for a musl target and no other: musl's allocator is the slow
//! one it replaces. A build for any other target is the one the package gets
//! without the key, byte for byte.

use super::crate_inputs::toolchain_identity;
use crate::project::{Allocator, NativeDep};
use std::ffi::OsString;

/// The crates, at the exact versions [`NO_HUGE_PAGES`] was read against: a
/// libmimalloc-sys that renamed the macro would ignore it without a word.
const CRATES: [(&str, &str); 2] = [
    ("mimalloc", r#"{ version = "=0.1.52", default-features = false }"#),
    ("libmimalloc-sys", r#"{ version = "=0.1.49", default-features = false }"#),
];

/// The crate-root item that installs the allocator. `::` because the
/// generated crate may have a module named `mimalloc`.
pub(super) const ITEM: &str = "#[global_allocator]\nstatic __ALMIDE_ALLOCATOR: ::mimalloc::MiMalloc = ::mimalloc::MiMalloc;\n";

/// mimalloc's `allow_thp` option is off unless the environment turns it on.
const NO_HUGE_PAGES: &str = "-DMI_DEFAULT_ALLOW_THP=0";

/// What the manifest's key means for the build at hand: the allocator when
/// the build's target (`--target`, else this machine) is musl, else nothing.
pub(super) fn for_this_build(declared: Option<Allocator>) -> Option<Allocator> {
    declared.filter(|_| is_musl(&target_triple()))
}

/// The generated manifest's entries for the allocator.
pub(super) fn crates() -> impl Iterator<Item = NativeDep> {
    CRATES.iter().map(|(name, spec)| NativeDep { name: (*name).into(), spec: (*spec).into(), target: None })
}

/// Hand the target's C compiler [`NO_HUGE_PAGES`]. The `cc` crate joins
/// `CFLAGS`, `TARGET_CFLAGS` and `CFLAGS_<triple>`, so the flag is appended to
/// the last and whatever the caller set in any of them stays.
pub(super) fn pass_to_cargo(cmd: &mut std::process::Command) {
    let var = format!("CFLAGS_{}", target_triple());
    let flags = with_no_huge_pages(std::env::var_os(&var));
    cmd.env(var, flags);
}

fn with_no_huge_pages(inherited: Option<OsString>) -> OsString {
    let mut flags = inherited.unwrap_or_default();
    if !flags.is_empty() {
        flags.push(" ");
    }
    flags.push(NO_HUGE_PAGES);
    flags
}

fn target_triple() -> String {
    super::native_target::cross_target().unwrap_or_else(|| host_triple(toolchain_identity()).to_string())
}

/// The `host:` line of `rustc -vV`, whose lines [`toolchain_identity`] joins
/// with `|`; empty when rustc could not be run (the build then fails on it).
fn host_triple(identity: &str) -> &str {
    identity.split('|').find_map(|l| l.strip_prefix("host: ")).unwrap_or_default()
}

/// `x86_64-unknown-linux-musl`, `armv7-unknown-linux-musleabihf`, ...
fn is_musl(triple: &str) -> bool {
    triple.rsplit('-').next().is_some_and(|env| env.starts_with("musl"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::native_target::CrossTargetGuard;

    #[test]
    fn the_key_is_for_a_musl_target_and_no_other() {
        let on = |triple: &str| {
            let _g = CrossTargetGuard::set(Some(triple.into()));
            for_this_build(Some(Allocator::Mimalloc))
        };
        for triple in ["x86_64-unknown-linux-musl", "aarch64-unknown-linux-musl", "armv7-unknown-linux-musleabihf"] {
            assert_eq!(on(triple), Some(Allocator::Mimalloc), "{triple}");
        }
        for triple in ["x86_64-unknown-linux-gnu", "aarch64-apple-darwin", "x86_64-pc-windows-msvc"] {
            assert_eq!(on(triple), None, "{triple}");
        }
        let _g = CrossTargetGuard::set(Some("x86_64-unknown-linux-musl".into()));
        assert_eq!(for_this_build(None), None, "musl without the key keeps musl's allocator");
    }

    /// What the key puts into the generated crate, and that a build for
    /// another target, a library, and a dependency's own `[build]` get none of
    /// it. The manifest is read back as TOML, as Cargo reads it.
    #[test]
    fn the_key_installs_mimalloc_in_the_binary_of_the_package_that_writes_it() {
        use crate::cli::crate_inputs::CrateInputs;
        let td = tempfile::TempDir::new().unwrap();
        let write = |rel: &str, text: &str| {
            let path = td.path().join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        let key = "\n[build]\nallocator = \"mimalloc\"\n";
        write("app/almide.toml", &format!("[package]\nname = \"app\"\nversion = \"0.1.0\"\n{key}"));
        write("lib/almide.toml", &format!("[package]\nname = \"lib\"\nversion = \"0.1.0\"\n{key}"));
        write("lib/src/mod.almd", "pub fn one() -> Int = 1\n");
        write("user/almide.toml", "[package]\nname = \"user\"\nversion = \"0.1.0\"\n\n[dependencies]\nlib = { path = \"../lib\" }\n");

        let generated = |inputs: &CrateInputs| {
            let (mut code, mut manifest) = ("#![allow(warnings)]\nfn main() {}\n".to_string(), "[package]\nname = \"x\"\n".to_string());
            inputs.apply(&mut code, td.path(), &mut manifest).unwrap();
            let deps = manifest.parse::<toml::Table>().unwrap().get("dependencies").cloned();
            (code, deps)
        };
        let on = |triple: &str, package: &str| {
            let _g = CrossTargetGuard::set(Some(triple.into()));
            CrateInputs::collect(Some(&td.path().join(package))).unwrap()
        };

        let musl = on("x86_64-unknown-linux-musl", "app");
        let (code, deps) = generated(&musl);
        assert_eq!(code, format!("#![allow(warnings)]\n{ITEM}fn main() {{}}\n"));
        let deps = deps.expect("a dependency table");
        assert_eq!(deps["mimalloc"]["version"].as_str(), Some("=0.1.52"));
        assert_eq!(deps["libmimalloc-sys"]["version"].as_str(), Some("=0.1.49"));
        assert!(musl.sets_allocator() && !musl.is_empty());

        let gnu = on("x86_64-unknown-linux-gnu", "app");
        assert!(gnu.is_empty() && !gnu.sets_allocator());
        assert_ne!(gnu.cache_key(), musl.cache_key(), "two binaries, two cache entries");
        let library = {
            let _g = CrossTargetGuard::set(Some("x86_64-unknown-linux-musl".into()));
            CrateInputs::collect_for_library(Some(&td.path().join("app"))).unwrap()
        };
        assert!(library.is_empty(), "a library is loaded into a program with its own allocator");
        assert!(on("x86_64-unknown-linux-musl", "user").is_empty(), "a dependency's [build] decides nothing");
    }

    #[test]
    fn a_build_without_a_target_is_for_the_host_rustc_names() {
        assert_eq!(host_triple("rustc 1.97.0|binary: rustc|host: x86_64-unknown-linux-musl|release: 1.97.0"), "x86_64-unknown-linux-musl");
        assert_eq!(host_triple(""), "");
        assert!(!is_musl(""));
    }

    #[test]
    fn the_callers_own_c_flags_stay_in_front() {
        assert_eq!(with_no_huge_pages(None), "-DMI_DEFAULT_ALLOW_THP=0");
        assert_eq!(with_no_huge_pages(Some("-O2 -g".into())), "-O2 -g -DMI_DEFAULT_ALLOW_THP=0");
        let _g = CrossTargetGuard::set(Some("aarch64-unknown-linux-musl".into()));
        let mut cmd = std::process::Command::new("cargo");
        pass_to_cargo(&mut cmd);
        let set: Vec<_> = cmd.get_envs().map(|(k, _)| k.to_string_lossy().into_owned()).collect();
        assert_eq!(set, ["CFLAGS_aarch64-unknown-linux-musl"], "only the target's C, never a build script's");
    }
}
