use super::crate_inputs::toolchain_identity;
use crate::project::{Allocator, NativeDep};
use std::ffi::OsString;

const CRATES: [(&str, &str); 2] = [
    ("mimalloc", r#"{ version = "=0.1.52", default-features = false }"#),
    ("libmimalloc-sys", r#"{ version = "=0.1.49", default-features = false }"#),
];

pub(super) const ITEM: &str = "#[global_allocator]\nstatic __ALMIDE_ALLOCATOR: ::mimalloc::MiMalloc = ::mimalloc::MiMalloc;\n";

const NO_HUGE_PAGES: &str = "-DMI_DEFAULT_ALLOW_THP=0";

pub(super) fn for_this_build(declared: Option<Allocator>) -> Option<Allocator> {
    declared.filter(|_| is_musl(&target_triple()))
}

pub(super) fn crates() -> impl Iterator<Item = NativeDep> {
    CRATES.iter().map(|(name, spec)| NativeDep { name: (*name).into(), spec: (*spec).into(), target: None })
}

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

fn host_triple(identity: &str) -> &str {
    identity.split('|').find_map(|l| l.strip_prefix("host: ")).unwrap_or_default()
}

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
