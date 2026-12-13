use std::cell::RefCell;
use std::path::{Path, PathBuf};

thread_local! {
    static CROSS_TARGET: RefCell<Option<String>> = const { RefCell::new(None) };
}

pub(crate) struct CrossTargetGuard(Option<String>);

impl CrossTargetGuard {
    pub(crate) fn set(triple: Option<String>) -> Self {
        CrossTargetGuard(CROSS_TARGET.with(|c| c.replace(triple)))
    }
}

impl Drop for CrossTargetGuard {
    fn drop(&mut self) {
        let prev = self.0.take();
        CROSS_TARGET.with(|c| *c.borrow_mut() = prev);
    }
}

pub(crate) fn cross_target() -> Option<String> {
    CROSS_TARGET.with(|c| c.borrow().clone())
}

pub(crate) fn target_os() -> String {
    cross_target().map_or_else(|| std::env::consts::OS.to_string(), |t| os_of_triple(&t))
}

fn os_of_triple(triple: &str) -> String {
    let parts: Vec<&str> = triple.split('-').skip(1).collect();
    for part in &parts {
        match *part {
            p if p.starts_with("android") => return "android".into(),
            p if p.starts_with("darwin") || p.starts_with("macos") => return "macos".into(),
            _ => {}
        }
    }
    let known = ["linux", "windows", "ios", "freebsd", "netbsd", "openbsd"];
    parts.iter().find(|p| known.contains(p)).or(parts.last()).map_or_else(String::new, |p| p.to_string())
}

thread_local! {
    static TARGET_CPU: RefCell<Option<String>> = const { RefCell::new(None) };
}

pub(crate) struct TargetCpuGuard(Option<String>);

impl TargetCpuGuard {
    pub(crate) fn set(cpu: Option<String>) -> Self {
        TargetCpuGuard(TARGET_CPU.with(|c| c.replace(cpu)))
    }
}

impl Drop for TargetCpuGuard {
    fn drop(&mut self) {
        let prev = self.0.take();
        TARGET_CPU.with(|c| *c.borrow_mut() = prev);
    }
}

pub(crate) fn release_target_cpu() -> Option<String> {
    match TARGET_CPU.with(|c| c.borrow().clone()) {
        Some(cpu) => (cpu != "portable").then_some(cpu),
        None => {
            let arch = cross_target().map_or_else(|| std::env::consts::ARCH.to_string(), |t| t.split('-').next().unwrap_or("").to_string());
            (arch == "x86_64").then(|| "x86-64-v3".to_string())
        }
    }
}

pub(crate) const RELEASE_LLVM_ARGS: &[&str] = &["-force-ordered-reductions=false"];

pub(crate) fn release_llvm_rustc_args() -> Vec<String> {
    RELEASE_LLVM_ARGS.iter().flat_map(|a| ["-C".to_string(), format!("llvm-args={a}")]).collect()
}

pub(crate) const NATIVE_LLVM_ARGS: &[&str] = &["-unroll-add-parallel-reductions=false"];

pub(crate) fn native_llvm_rustc_args() -> Vec<String> {
    NATIVE_LLVM_ARGS.iter().flat_map(|a| ["-C".to_string(), format!("llvm-args={a}")]).collect()
}

pub(crate) fn runtime_llvm_args(release: bool) -> Vec<&'static str> {
    let release_args: &[&str] = if release { RELEASE_LLVM_ARGS } else { &[] };
    NATIVE_LLVM_ARGS.iter().chain(release_args).copied().collect()
}

pub(crate) fn release_codegen_rustc_args() -> Vec<String> {
    let cpu = release_target_cpu().map(|cpu| ["-C".to_string(), format!("target-cpu={cpu}")]);
    cpu.into_iter().flatten().chain(release_llvm_rustc_args()).chain(native_llvm_rustc_args()).collect()
}

pub(crate) fn codegen_rustc_args(release: bool) -> Vec<String> {
    if release { release_codegen_rustc_args() } else { native_llvm_rustc_args() }
}

pub(crate) fn validate_target_cpu(cpu: Option<&str>, triple: Option<&str>) -> Result<(), String> {
    match (cpu, triple) {
        (Some("native"), Some(t)) => Err(format!(
            "error: --target-cpu native tunes for THIS machine, but the build targets {t}\n  \
             hint: name the target's CPU (`--target-cpu x86-64-v3`), or omit the flag for the target's default baseline"
        )),
        _ => Ok(()),
    }
}

pub(crate) fn resolve_native_target(
    flag: Option<&str>,
    cargo_build_target: Option<&str>,
    host_arch: &str,
) -> Result<Option<String>, String> {
    match flag {
        Some("rust" | "native") => Ok(None),
        Some("linux-musl") => match host_arch {
            "x86_64" | "aarch64" => Ok(Some(format!("{host_arch}-unknown-linux-musl"))),
            other => Err(format!(
                "error: `--target linux-musl` has no musl triple for this host's architecture ({other})\n  \
                 hint: pass a full triple, e.g. `--target x86_64-unknown-linux-musl`"
            )),
        },
        Some(t) => validate_triple(t, "--target"),
        None => match cargo_build_target.map(str::trim) {
            None | Some("") => Ok(None),
            Some(t) => validate_triple(t, "CARGO_BUILD_TARGET"),
        },
    }
}

fn validate_triple(t: &str, source: &str) -> Result<Option<String>, String> {
    if t.starts_with("wasm32") || t.starts_with("wasm64") {
        return Err(format!(
            "error: `{t}` (from {source}) is a wasm target, which the native build cannot produce\n  \
             hint: use `almide build app.almd --target wasm`"
        ));
    }
    let well_formed = t.split('-').count() >= 2
        && t.split('-').all(|part| !part.is_empty())
        && t.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'));
    if !well_formed {
        return Err(format!(
            "error: unknown build target `{t}` (from {source})\n  \
             supported: rust (default, native binary for this host), wasm, linux-musl, \
             or a rustc target triple such as x86_64-unknown-linux-musl\n  \
             hint: `rustc --print target-list` lists the triples"
        ));
    }
    Ok(Some(t.to_string()))
}

pub(crate) fn artifact_dir(project_dir: &Path, triple: Option<&str>, profile: &str) -> PathBuf {
    let target = project_dir.join("target");
    match triple {
        Some(t) => target.join(t).join(profile),
        None => target.join(profile),
    }
}

pub(crate) fn pin_cargo_target(cmd: &mut std::process::Command, triple: Option<&str>) {
    cmd.env_remove("CARGO_BUILD_TARGET");
    if let Some(t) = triple {
        cmd.arg("--target").arg(t);
    }
}

pub(crate) fn cdylib_file_name(lib_name: &str, triple: Option<&str>) -> String {
    let (windows, apple) = match triple {
        Some(t) => (t.contains("windows"), t.contains("apple")),
        None => (cfg!(target_os = "windows"), cfg!(target_os = "macos")),
    };
    let prefix = if windows { "" } else { "lib" };
    let ext = if windows { "dll" } else if apple { "dylib" } else { "so" };
    format!("{prefix}{lib_name}.{ext}")
}

pub(crate) fn exe_file_name(stem: &str, triple: Option<&str>) -> String {
    let windows = match triple {
        Some(t) => t.contains("windows"),
        None => cfg!(windows),
    };
    if windows { format!("{stem}.exe") } else { stem.to_string() }
}

pub(crate) fn cross_toolchain_error(stderr: &str, triple: &str) -> Option<String> {
    let missing_std = stderr.contains("E0463") && stderr.contains("can't find crate for `std`");
    let link_failed = stderr.contains("error: linking with") || stderr.contains("linker `");
    let missing_cc = stderr.contains("failed to find tool");
    let hint = if missing_std {
        format!("the standard library for `{triple}` is not installed\n  hint: `rustup target add {triple}`")
    } else if missing_cc {
        format!(
            "a crate of this build has C sources, and there is no C compiler for that target\n  \
             hint: install one (for musl on Linux: `musl-tools`), or name it with CC_{}",
            triple.replace('-', "_")
        )
    } else if link_failed {
        format!(
            "linking for `{triple}` failed — the host has no linker for that target\n  \
             hint: install one (for musl on Linux: `musl-tools`; for another architecture a cross linker, \
             set with CARGO_TARGET_<TRIPLE>_LINKER)"
        )
    } else {
        return None;
    };
    Some(format!("error: cannot build for `{triple}`: {hint}\n\n--- cargo output ---\n{stderr}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_request_is_the_host() {
        assert_eq!(resolve_native_target(None, None, "aarch64"), Ok(None));
        assert_eq!(resolve_native_target(None, Some(""), "aarch64"), Ok(None));
        assert_eq!(resolve_native_target(Some("rust"), None, "x86_64"), Ok(None));
        assert_eq!(resolve_native_target(Some("native"), None, "x86_64"), Ok(None));
    }

    #[test]
    fn the_system_a_triple_names() {
        for (triple, os) in [
            ("x86_64-unknown-linux-gnu", "linux"),
            ("aarch64-unknown-linux-musl", "linux"),
            ("aarch64-linux-android", "android"),
            ("armv7-linux-androideabi", "android"),
            ("aarch64-apple-darwin", "macos"),
            ("aarch64-apple-ios", "ios"),
            ("x86_64-pc-windows-msvc", "windows"),
            ("x86_64-unknown-freebsd", "freebsd"),
            ("thumbv7em-none-eabihf", "eabihf"),
        ] {
            assert_eq!(os_of_triple(triple), os, "{triple}");
        }
        assert_eq!(target_os(), std::env::consts::OS);
        let _cross = CrossTargetGuard::set(Some("x86_64-unknown-linux-musl".into()));
        assert_eq!(target_os(), "linux");
    }

    #[test]
    fn linux_musl_follows_the_host_arch() {
        assert_eq!(
            resolve_native_target(Some("linux-musl"), None, "aarch64"),
            Ok(Some("aarch64-unknown-linux-musl".into()))
        );
        assert_eq!(
            resolve_native_target(Some("linux-musl"), None, "x86_64"),
            Ok(Some("x86_64-unknown-linux-musl".into()))
        );
        assert!(resolve_native_target(Some("linux-musl"), None, "riscv64").is_err());
    }

    #[test]
    fn a_full_triple_passes_through() {
        assert_eq!(
            resolve_native_target(Some("x86_64-unknown-linux-musl"), None, "aarch64"),
            Ok(Some("x86_64-unknown-linux-musl".into()))
        );
    }

    #[test]
    fn cargo_build_target_is_honoured_when_no_flag_is_given() {
        assert_eq!(
            resolve_native_target(None, Some("aarch64-unknown-linux-musl"), "aarch64"),
            Ok(Some("aarch64-unknown-linux-musl".into()))
        );
    }

    #[test]
    fn the_flag_wins_over_the_environment() {
        assert_eq!(
            resolve_native_target(Some("rust"), Some("aarch64-unknown-linux-musl"), "aarch64"),
            Ok(None)
        );
        assert_eq!(
            resolve_native_target(Some("x86_64-unknown-linux-gnu"), Some("aarch64-unknown-linux-musl"), "aarch64"),
            Ok(Some("x86_64-unknown-linux-gnu".into()))
        );
    }

    #[test]
    fn unknown_or_wasm_targets_are_refused_loudly() {
        let e = resolve_native_target(Some("cuda"), None, "x86_64").unwrap_err();
        assert!(e.contains("unknown build target `cuda`"), "{e}");
        let e = resolve_native_target(None, Some("wasm32-wasip1"), "x86_64").unwrap_err();
        assert!(e.contains("--target wasm"), "{e}");
        assert!(resolve_native_target(Some("x86_64--linux"), None, "x86_64").is_err());
        assert!(resolve_native_target(Some("x86_64 linux"), None, "x86_64").is_err());
    }

    #[test]
    fn artifacts_live_under_the_triple_for_a_cross_build() {
        let p = Path::new("/scratch");
        assert_eq!(artifact_dir(p, None, "debug"), Path::new("/scratch/target/debug"));
        assert_eq!(
            artifact_dir(p, Some("aarch64-unknown-linux-musl"), "release"),
            Path::new("/scratch/target/aarch64-unknown-linux-musl/release")
        );
    }

    #[test]
    fn pinning_drops_the_inherited_env_and_states_the_triple() {
        let mut cmd = std::process::Command::new("cargo");
        cmd.env("CARGO_BUILD_TARGET", "aarch64-unknown-linux-musl");
        pin_cargo_target(&mut cmd, None);
        let removed = cmd.get_envs().any(|(k, v)| k == "CARGO_BUILD_TARGET" && v.is_none());
        assert!(removed);
        assert_eq!(cmd.get_args().count(), 0);

        let mut cmd = std::process::Command::new("cargo");
        pin_cargo_target(&mut cmd, Some("x86_64-unknown-linux-musl"));
        let args: Vec<_> = cmd.get_args().map(|a| a.to_string_lossy().into_owned()).collect();
        assert_eq!(args, ["--target", "x86_64-unknown-linux-musl"]);
    }

    #[test]
    fn file_names_follow_the_target_not_the_host() {
        assert_eq!(cdylib_file_name("m", Some("x86_64-unknown-linux-musl")), "libm.so");
        assert_eq!(cdylib_file_name("m", Some("aarch64-apple-darwin")), "libm.dylib");
        assert_eq!(cdylib_file_name("m", Some("x86_64-pc-windows-gnu")), "m.dll");
        assert_eq!(exe_file_name("a", Some("x86_64-pc-windows-gnu")), "a.exe");
        assert_eq!(exe_file_name("a", Some("x86_64-unknown-linux-musl")), "a");
    }

    #[test]
    fn a_missing_target_is_the_toolchain_not_a_codegen_bug() {
        let e0463 = "error[E0463]: can't find crate for `std`\n  = note: the `aarch64-unknown-linux-musl` target may not be installed";
        let msg = cross_toolchain_error(e0463, "aarch64-unknown-linux-musl").unwrap();
        assert!(msg.contains("rustup target add aarch64-unknown-linux-musl"), "{msg}");
        let link = "error: linking with `cc` failed: exit status: 1";
        assert!(cross_toolchain_error(link, "x86_64-unknown-linux-musl").unwrap().contains("musl-tools"));
        let cc = "error occurred in cc-rs: failed to find tool \"x86_64-linux-musl-gcc\": No such file or directory (os error 2)";
        let msg = cross_toolchain_error(cc, "x86_64-unknown-linux-musl").unwrap();
        assert!(msg.contains("no C compiler for") && msg.contains("musl-tools") && msg.contains("CC_x86_64_unknown_linux_musl"), "{msg}");
        assert_eq!(cross_toolchain_error("error[E0308]: mismatched types", "x86_64-unknown-linux-musl"), None);
    }

    #[test]
    fn the_guard_scopes_and_restores() {
        assert_eq!(cross_target(), None);
        {
            let _g = CrossTargetGuard::set(Some("x86_64-unknown-linux-musl".into()));
            assert_eq!(cross_target().as_deref(), Some("x86_64-unknown-linux-musl"));
        }
        assert_eq!(cross_target(), None);
    }

    #[test]
    fn a_release_keeps_in_order_float_reductions_scalar() {
        assert!(RELEASE_LLVM_ARGS.contains(&"-force-ordered-reductions=false"), "{RELEASE_LLVM_ARGS:?}");
        assert_eq!(
            release_llvm_rustc_args(),
            vec!["-C".to_string(), "llvm-args=-force-ordered-reductions=false".to_string()]
        );
    }

    #[test]
    fn a_release_defaults_to_the_targets_baseline_and_the_flag_overrides_it() {
        let host = if std::env::consts::ARCH == "x86_64" { Some("x86-64-v3") } else { None };
        assert_eq!(release_target_cpu().as_deref(), host);
        {
            let _g = CrossTargetGuard::set(Some("x86_64-unknown-linux-musl".into()));
            assert_eq!(release_target_cpu().as_deref(), Some("x86-64-v3"), "the baseline follows the TARGET's arch");
            let _c = TargetCpuGuard::set(Some("znver4".into()));
            assert_eq!(release_target_cpu().as_deref(), Some("znver4"), "a named CPU passes through");
        }
        {
            let _g = CrossTargetGuard::set(Some("aarch64-unknown-linux-musl".into()));
            assert_eq!(release_target_cpu(), None, "aarch64 stays generic");
        }
        {
            let _c = TargetCpuGuard::set(Some("portable".into()));
            assert_eq!(release_target_cpu(), None, "portable is rustc's generic default");
        }
        assert_eq!(release_target_cpu().as_deref(), host);
        assert!(validate_target_cpu(Some("native"), Some("aarch64-unknown-linux-musl")).is_err());
        assert!(validate_target_cpu(Some("native"), None).is_ok());
        assert!(validate_target_cpu(Some("x86-64-v3"), Some("x86_64-unknown-linux-musl")).is_ok());
    }

    #[test]
    fn the_release_codegen_args_are_the_cpu_then_the_llvm_options() {
        let mut llvm = release_llvm_rustc_args();
        llvm.extend(native_llvm_rustc_args());
        {
            let _g = CrossTargetGuard::set(Some("x86_64-unknown-linux-musl".into()));
            let mut want = vec!["-C".to_string(), "target-cpu=x86-64-v3".to_string()];
            want.extend(llvm.clone());
            assert_eq!(release_codegen_rustc_args(), want);
            let _c = TargetCpuGuard::set(Some("portable".into()));
            assert_eq!(release_codegen_rustc_args(), llvm, "portable adds no target-cpu");
        }
        {
            let _g = CrossTargetGuard::set(Some("aarch64-unknown-linux-musl".into()));
            assert_eq!(release_codegen_rustc_args(), llvm, "aarch64 stays generic");
        }
    }

    #[test]
    fn every_level_keeps_the_unroller_to_one_accumulator() {
        let off = "llvm-args=-unroll-add-parallel-reductions=false".to_string();
        assert_eq!(native_llvm_rustc_args(), vec!["-C".to_string(), off.clone()]);
        for release in [false, true] {
            assert_eq!(codegen_rustc_args(release).last(), Some(&off), "release={release}");
            assert!(runtime_llvm_args(release).contains(&"-unroll-add-parallel-reductions=false"), "release={release}");
        }
        for triple in ["x86_64-unknown-linux-musl", "aarch64-unknown-linux-musl", "aarch64-apple-darwin"] {
            let _g = CrossTargetGuard::set(Some(triple.into()));
            for release in [false, true] {
                assert_eq!(codegen_rustc_args(release).last(), Some(&off), "{triple} release={release}");
            }
        }
        assert_eq!(runtime_llvm_args(false), NATIVE_LLVM_ARGS.to_vec(), "the dev runtime adds no release option");
        assert!(runtime_llvm_args(true).contains(&"-force-ordered-reductions=false"));
    }
}
