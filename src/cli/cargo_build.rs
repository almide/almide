use super::cargo_toml::{
    build_cargo_toml, generated_crate_deps, inject_almide_par_if_rayon, needs_runtime_crates,
    GENERATED_CARGO_TOML,
};
use super::crate_inputs::{toolchain_identity, CrateInputs};
pub(super) fn cargo_build_cdylib(rs_code: &str, project_dir: &std::path::Path, lib_name: &str, release: bool, native_deps: &[crate::project::NativeDep], source_root: Option<&std::path::Path>) -> Result<std::path::PathBuf, String> {
    let src_dir = project_dir.join("src");
    std::fs::create_dir_all(&src_dir).map_err(|e| format!("failed to create {}: {}", src_dir.display(), e))?;
    let cdylib_base = format!(r#"[package]
name = "almide-cdylib"
version = "0.1.0"
edition = "2021"

[workspace]

[lib]
name = "{}"
crate-type = ["cdylib"]
path = "src/lib.rs"

# `opt-level = 1` is LOAD-BEARING FOR CORRECTNESS, not a speed choice. Do not lower it.
#
# It was lowered to 0 once, for a real and large win: the cargo phase of `almide run` on a
# 2,103-line program is 3,215ms at level 1 and 724ms at level 0 (4.4x), measured with a real
# source edit each time and a phase trace inside the pipeline. It was reverted the same day
# because `spec/wasm_cross/mutual_tail_recursion.almd` began overflowing the native stack:
# **MUTUAL tail recursion is turned into a loop by LLVM's tail-call optimisation, which does
# not run at opt-level 0.** Wasm is unaffected (it has `return_call`), so the two targets
# diverged — a cross-target contract broken by a Cargo setting.
#
# What made the mistake possible: the pre-change check measured 200,000-deep SELF-recursion,
# which Almide's own TCO already turns into a loop, so it passed at both levels and proved
# nothing about the mutual case. A native semantic property must not depend on an
# optimisation level; until the compiler eliminates mutual tail calls itself (#1043), this
# line is what keeps the contract.
[profile.dev]
opt-level = 1
overflow-checks = false

[profile.release]
opt-level = 3
lto = true
codegen-units = 1
"#, lib_name.replace('-', "_"));
    let mut cargo_toml = build_cargo_toml(&cdylib_base, &generated_crate_deps(rs_code, native_deps));

    let mut lib_code = rs_code.to_string();
    let inputs = CrateInputs::collect_for_library(source_root)?;
    inputs.apply(&mut lib_code, &src_dir, &mut cargo_toml)?;
    inputs.seed_cargo_lock(project_dir)?;
    std::fs::write(project_dir.join("Cargo.toml"), &cargo_toml)
        .map_err(|e| format!("failed to write Cargo.toml: {}", e))?;
    std::fs::write(src_dir.join("lib.rs"), &lib_code)
        .map_err(|e| format!("failed to write lib.rs: {}", e))?;

    let mut cmd = super::rustc_floor::cargo_command()?;
    inject_almide_par_if_rayon(&mut cmd, project_dir);
    cmd.arg("build").current_dir(project_dir).arg("--quiet");
    cmd.arg("--target-dir").arg(project_dir.join("target"));
    if release {
        cmd.arg("--release");
    }
    append_codegen_rustflags(&mut cmd, release, None);
    let triple = super::native_target::cross_target();
    super::native_target::pin_cargo_target(&mut cmd, triple.as_deref());
    let profile = if release { "release" } else { "debug" };
    let lib_filename = super::native_target::cdylib_file_name(&lib_name.replace('-', "_"), triple.as_deref());
    let lib_path = super::native_target::artifact_dir(project_dir, triple.as_deref(), profile).join(&lib_filename);
    let _ = std::fs::remove_file(&lib_path);
    inputs.lock_cargo_build(project_dir, &mut cmd)?;
    let output = cmd.output().map_err(|e| format!("failed to run cargo: {}", e))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).to_string();
        return Err(triple.as_deref()
            .and_then(|t| super::native_target::cross_toolchain_error(&stderr, t))
            .unwrap_or(stderr));
    }
    if !lib_path.exists() {
        return Err(format!("expected library not found at {}", lib_path.display()));
    }

    Ok(lib_path)
}

pub(super) fn defines_entry_point(code: &str) -> bool {
    code.lines().any(|l| {
        l.starts_with("fn main(")
            || l.starts_with("pub fn main(")
            || l.starts_with("fn almide_main(")
            || l.starts_with("pub fn almide_main(")
    })
}

pub(super) fn cargo_build_generated(rs_code: &str, project_dir: &std::path::Path, release: bool) -> Result<std::path::PathBuf, String> {
    cargo_build_generated_with_native(rs_code, project_dir, release, &[], None, &CrateInputs::default())
}

pub(super) const FAST_PATH_RELEASE_ARGS: [&str; 6] = ["-C", "lto=fat", "-C", "codegen-units=1", "-C", "strip=debuginfo"];

pub(super) fn rlib_fast_program_profile_args(rs_code: &str, release: bool) -> Vec<String> {
    let opt_level = if release { "3" } else { "1" };
    let mut args: Vec<String> = vec!["-C".into(), format!("opt-level={opt_level}")];
    if release {
        args.extend(FAST_PATH_RELEASE_ARGS.iter().map(|s| s.to_string()));
        args.extend(super::native_target::release_codegen_rustc_args());
        if let Some(split) = release_split_for(rs_code) {
            args.extend(split.rustc_args());
        }
    } else {
        args.extend(super::native_target::native_llvm_rustc_args());
    }
    args
}

fn try_rlib_fast_build(rs_code: &str, project_dir: &std::path::Path, release: bool) -> Option<Result<std::path::PathBuf, String>> {
    let opt_level = if release { "3" } else { "1" };
    let cpu = release.then(super::native_target::release_target_cpu).flatten();
    let llvm = super::native_target::runtime_llvm_args(release);
    let mut slim = crate::codegen::slim_main_with_external_runtime(rs_code)?;
    let rlib = ensure_runtime_rlib(opt_level, cpu.as_deref(), &llvm).ok()?;
    if !defines_entry_point(&slim) {
        slim.push_str("\nfn main() {}\n");
    }
    let rlib_dir = rlib.parent().unwrap_or_else(|| std::path::Path::new("."));
    let rs_path = project_dir.join("almide_gen_main.rs");
    let bin_path = project_dir.join(if cfg!(windows) { "almide-out.exe" } else { "almide-out" });
    std::fs::write(&rs_path, &slim).ok()?;
    let mut cmd = std::process::Command::new(crate::find_rustc());
    cmd.arg(&rs_path)
        .arg("-o").arg(&bin_path)
        .arg("--edition").arg("2021")
        .args(rlib_fast_program_profile_args(rs_code, release))
        .arg("--extern").arg(format!("almide_rt={}", rlib.display()))
        .arg("-L").arg(rlib_dir)
        .arg("-A").arg("warnings");
    let output = cmd.output().ok()?;
    if output.status.success() {
        Some(source_still_ours(&rs_path, &slim).map(|()| bin_path))
    } else {
        None
    }
}

fn write_generated_cargo_project(
    rs_code: &str,
    project_dir: &std::path::Path,
    native_deps: &[crate::project::NativeDep],
    inputs: &CrateInputs,
) -> Result<std::path::PathBuf, String> {
    let src_dir = project_dir.join("src");
    std::fs::create_dir_all(&src_dir).map_err(|e| format!("failed to create {}: {}", src_dir.display(), e))?;

    let mut cargo_toml = build_cargo_toml(GENERATED_CARGO_TOML, &generated_crate_deps(rs_code, native_deps));

    let mut final_code = rs_code.to_string();

    inputs.apply(&mut final_code, &src_dir, &mut cargo_toml)?;

    if let Some((program, runtime)) = super::cargo_toml::split_runtime_crate(&final_code) {
        let rt_src = project_dir.join(super::cargo_toml::RT_CRATE).join("src");
        std::fs::create_dir_all(&rt_src).map_err(|e| format!("failed to create {}: {}", rt_src.display(), e))?;
        std::fs::write(rt_src.join("lib.rs"), &runtime).map_err(|e| format!("failed to write the runtime crate: {e}"))?;
        std::fs::write(rt_src.parent().expect("crate dir").join("Cargo.toml"), super::cargo_toml::runtime_crate_manifest(&runtime))
            .map_err(|e| format!("failed to write the runtime crate manifest: {e}"))?;
        cargo_toml.push_str(&super::cargo_toml::runtime_crate_manifest_lines());
        final_code = program;
    }
    std::fs::write(project_dir.join("Cargo.toml"), &cargo_toml)
        .map_err(|e| format!("failed to write Cargo.toml: {}", e))?;
    inputs.seed_cargo_lock(project_dir)?;

    if !defines_entry_point(&final_code) {
        final_code.push_str("\nfn main() {}\n");
    }

    let final_code = super::module_files::split_module_files(&final_code, &src_dir)?;
    std::fs::write(src_dir.join("main.rs"), &final_code)
        .map_err(|e| format!("failed to write main.rs: {}", e))?;

    Ok(src_dir)
}

fn run_cargo_build_and_locate_binary(
    project_dir: &std::path::Path,
    release: bool,
    split: Option<&super::std_split::StdSplit>,
    inputs: &CrateInputs,
) -> Result<std::path::PathBuf, String> {
    let triple = super::native_target::cross_target();
    let profile = if release { "release" } else { "debug" };
    let exe = super::native_target::exe_file_name("almide-out", triple.as_deref());
    let bin_path = super::native_target::artifact_dir(project_dir, triple.as_deref(), profile).join(exe);
    let _ = std::fs::remove_file(&bin_path);

    let mut cmd = super::rustc_floor::cargo_command()?;
    inject_almide_par_if_rayon(&mut cmd, project_dir);
    cmd.arg("build").current_dir(project_dir);
    if std::env::var_os("CARGO_INCREMENTAL").is_none() {
        cmd.env("CARGO_INCREMENTAL", "0");
    }
    cmd.arg("--target-dir").arg(project_dir.join("target"));
    if release {
        cmd.arg("--release");
    }
    append_codegen_rustflags(&mut cmd, release, split);
    inputs.set_cargo_env(&mut cmd);
    cmd.arg("--quiet");
    super::native_target::pin_cargo_target(&mut cmd, triple.as_deref());
    inputs.lock_cargo_build(project_dir, &mut cmd)?;

    let output = cmd.output().map_err(|e| format!("failed to run cargo: {}", e))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).to_string();
        if let Some(e) = triple.as_deref().and_then(|t| super::native_target::cross_toolchain_error(&stderr, t)) {
            return Err(e);
        }
        return Err(wrap_codegen_leak(stderr));
    }

    if !bin_path.exists() {
        return Err(format!(
            "expected binary not found at {}\n  \
             hint: a cargo config `build.target` redirects the output; use `almide build --target <triple>` instead",
            bin_path.display()
        ));
    }
    Ok(bin_path)
}

pub(super) fn cargo_build_generated_with_native(
    rs_code: &str,
    project_dir: &std::path::Path,
    release: bool,
    native_deps: &[crate::project::NativeDep],
    source_root: Option<&std::path::Path>,
    inputs: &CrateInputs,
) -> Result<std::path::PathBuf, String> {
    let uses_matrix = almide_codegen::rust_idents::has_ident_with_prefix(rs_code, "almide_rt_matrix_");

    let bare_rustc = !almide_base::env::flag("ALMIDE_NO_RTLIB")
        && super::native_target::cross_target().is_none()
        && !uses_matrix && !needs_runtime_crates(rs_code)
        && native_deps.is_empty() && source_root.is_none();
    super::phase_lap("route-scan");
    if bare_rustc {
        if let Some(built) = try_rlib_fast_build(rs_code, project_dir, release) {
            return built;
        }
        if inputs.is_empty() {
            if let Some(built) = super::v1_rustc_build::try_build(rs_code, project_dir, release) {
                return built;
            }
        }
    }

    let src_dir = write_generated_cargo_project(rs_code, project_dir, native_deps, inputs)?;
    let written = std::fs::read_to_string(src_dir.join("main.rs"))
        .map_err(|e| format!("failed to read back {}: {}", src_dir.join("main.rs").display(), e))?;

    let split = if release && !inputs.sets_allocator() { release_split_for(rs_code) } else { None };
    let bin_path = run_cargo_build_and_locate_binary(project_dir, release, split, inputs)?;
    source_still_ours(&src_dir.join("main.rs"), &written)?;
    Ok(bin_path)
}

pub(super) fn source_still_ours(path: &std::path::Path, written: &str) -> Result<(), String> {
    match std::fs::read_to_string(path) {
        Ok(now) if now == written => Ok(()),
        _ => Err(format!(
            "the generated source {} changed while it was being compiled — another process wrote to the \
             shared build directory. Nothing was installed; run the build again",
            path.display()
        )),
    }
}

pub(super) fn wrap_codegen_leak(stderr: String) -> String {
    let mentions_main_rs = stderr.contains("src/main.rs");
    let leaks_rustc_code = contains_rustc_error_code(&stderr);
    if !(mentions_main_rs || leaks_rustc_code) {
        return stderr;
    }
    let scrubbed = stderr
        .replace("src/main.rs", "<generated.rs>")
        .replace("almide-out", "almide-generated");
    format!(
        "codegen produced invalid Rust — this is an Almide bug.\n\
         Please file a minimal repro at https://github.com/almide/almide/issues\n\
         \n\
         --- rustc output (edited to hide generated paths) ---\n\
         {}",
        scrubbed
    )
}

fn append_codegen_rustflags(cmd: &mut std::process::Command, release: bool, split: Option<&super::std_split::StdSplit>) {
    let current = cmd.get_envs()
        .find(|(k, _)| *k == "RUSTFLAGS")
        .and_then(|(_, v)| v.map(|v| v.to_string_lossy().into_owned()))
        .unwrap_or_else(|| std::env::var("RUSTFLAGS").unwrap_or_default());
    let mut flags = current;
    let split_args = split
        .map(|s| s.rustc_args())
        .filter(|args| !flags.contains("--sysroot") && args.iter().all(|a| !a.contains(char::is_whitespace)));
    for arg in super::native_target::codegen_rustc_args(release).into_iter().chain(split_args.into_iter().flatten()) {
        flags.push(' ');
        flags.push_str(&arg);
    }
    cmd.env("RUSTFLAGS", flags.trim_start().to_string());
}

pub(super) fn release_split_for(rs_code: &str) -> Option<&'static super::std_split::StdSplit> {
    if rs_code.contains("global_allocator") {
        return None;
    }
    super::std_split::release_std_split()
}

fn ensure_runtime_rlib(opt_level: &str, cpu: Option<&str>, llvm: &[&str]) -> Result<std::path::PathBuf, String> {
    use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
    type Memo = std::collections::HashMap<String, Result<std::path::PathBuf, String>>;
    fn memo() -> MutexGuard<'static, Memo> {
        static CACHE: OnceLock<Mutex<Memo>> = OnceLock::new();
        CACHE.get_or_init(|| Mutex::new(Memo::new())).lock().unwrap_or_else(PoisonError::into_inner)
    }
    let memo_key = format!("{opt_level}|{}|{}", cpu.unwrap_or(""), llvm.join(" "));
    if let Some(r) = memo().get(&memo_key) {
        return r.clone();
    }
    let result = build_runtime_rlib(opt_level, cpu, llvm);
    if let Ok(rlib) = &result {
        super::build_dir::touch_used(rlib);
        if let Some(dir) = rlib.parent() {
            super::build_dir::sweep_rtlib_cache(dir);
        }
    }
    memo().insert(memo_key, result.clone());
    result
}

const RUNTIME_RLIB_CODEGEN_ARGS: [&str; 4] = ["-C", "lto=off", "-C", "codegen-units=4"];

fn build_runtime_rlib(opt_level: &str, cpu: Option<&str>, llvm: &[&str]) -> Result<std::path::PathBuf, String> {
    let src = crate::codegen::emit_runtime_crate();
    let rustc = crate::find_rustc();
    let rustc_ver = toolchain_identity();
    let cpu_key = cpu.map(|c| format!("|cpu={c}")).unwrap_or_default();
    let flags = RUNTIME_RLIB_CODEGEN_ARGS.join(" ");
    let llvm_key = if llvm.is_empty() { String::new() } else { format!("|llvm={}", llvm.join(" ")) };
    let key = format!("{:016x}", super::hash64(format!("{src}|{rustc_ver}|opt{opt_level}|ed2021{cpu_key}|{flags}{llvm_key}").as_bytes()));
    let dir = super::build_dir::cache_base().join(format!("almide-rtlib-{key}"));
    let rlib = dir.join("libalmide_rt.rlib");
    if rlib.exists() {
        return Ok(rlib);
    }
    std::fs::create_dir_all(&dir).map_err(|e| format!("rtlib dir: {e}"))?;
    let _lock = super::build_dir::BuildDirLock::acquire(&dir)?;
    if rlib.exists() {
        return Ok(rlib);
    }
    let src_path = dir.join("almide_rt.rs");
    std::fs::write(&src_path, &src).map_err(|e| format!("rtlib src: {e}"))?;
    let mut cmd = std::process::Command::new(&rustc);
    cmd.arg(&src_path)
        .arg("--crate-type").arg("lib")
        .arg("--crate-name").arg("almide_rt")
        .arg("--edition").arg("2021")
        .arg("-C").arg(format!("opt-level={opt_level}"))
        .arg("-C").arg("overflow-checks=no")
        .args(RUNTIME_RLIB_CODEGEN_ARGS)
        .arg("-A").arg("warnings")
        .arg("--out-dir").arg(&dir);
    if let Some(cpu) = cpu {
        cmd.arg("-C").arg(format!("target-cpu={cpu}"));
    }
    for arg in llvm {
        cmd.arg("-C").arg(format!("llvm-args={arg}"));
    }
    let output = cmd.output().map_err(|e| format!("rtlib rustc: {e}"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).to_string());
    }
    if !rlib.exists() {
        return Err("rtlib build produced no .rlib".to_string());
    }
    Ok(rlib)
}

fn cargo_build_test_fast_path(rs_code: &str, project_dir: &std::path::Path) -> Result<std::path::PathBuf, String> {
    let bin_path = project_dir.join("almide_test_bin");

    if !almide_base::env::flag("ALMIDE_NO_RTLIB") {
        if let (Ok(rlib), Some(mut slim)) = (
            ensure_runtime_rlib("1", None, &super::native_target::runtime_llvm_args(false)),
            crate::codegen::slim_main_with_external_runtime(rs_code),
        ) {
            if !defines_entry_point(&slim) {
                slim.push_str("\nfn main() {}\n");
            }
            let rlib_dir = rlib.parent().unwrap_or_else(|| std::path::Path::new("."));
            let rs_path = project_dir.join("almide_test_main.rs");
            let slim = super::module_files::split_module_files(&slim, project_dir)?;
            if std::fs::write(&rs_path, &slim).is_ok() {
                let output = std::process::Command::new(crate::find_rustc())
                    .arg(&rs_path)
                    .arg("--test")
                    .arg("-o").arg(&bin_path)
                    .arg("--edition").arg("2021")
                    .arg("-C").arg("opt-level=0")
                    .arg("-C").arg("overflow-checks=no")
                    .args(super::native_target::native_llvm_rustc_args())
                    .arg("--extern").arg(format!("almide_rt={}", rlib.display()))
                    .arg("-L").arg(rlib_dir)
                    .arg("-A").arg("warnings")
                    .output();
                if let Ok(output) = output {
                    if output.status.success() {
                        return Ok(bin_path);
                    }
                }
            }
        }
    }

    let mut final_code = rs_code.to_string();
    if !defines_entry_point(&final_code) {
        final_code.push_str("\nfn main() {}\n");
    }
    let rs_path = project_dir.join("almide_test_main.rs");
    let final_code = super::module_files::split_module_files(&final_code, project_dir)?;
    std::fs::write(&rs_path, &final_code)
        .map_err(|e| format!("failed to write {}: {}", rs_path.display(), e))?;
    let output = std::process::Command::new(crate::find_rustc())
        .arg(&rs_path)
        .arg("--test")
        .arg("-o").arg(&bin_path)
        .arg("--edition").arg("2021")
        .arg("-C").arg("opt-level=1")
        .arg("-C").arg("overflow-checks=no")
        .args(super::native_target::native_llvm_rustc_args())
        .arg("-A").arg("warnings")
        .output()
        .map_err(|e| format!("failed to run rustc: {}", e))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).to_string());
    }
    Ok(bin_path)
}

fn render_cargo_json_errors(stdout: &str, stderr: &str, verbose: bool) -> String {
    let mut rendered: Vec<String> = Vec::new();
    for line in stdout.lines() {
        if let Ok(json) = serde_json::from_str::<serde_json::Value>(line) {
            if json.get("reason").and_then(|r| r.as_str()) == Some("compiler-message") {
                let level = json.get("message")
                    .and_then(|m| m.get("level"))
                    .and_then(|l| l.as_str())
                    .unwrap_or("");
                if level == "error" || verbose {
                    if let Some(msg) = json.get("message")
                        .and_then(|m| m.get("rendered"))
                        .and_then(|r| r.as_str())
                    {
                        rendered.push(msg.to_string());
                    }
                }
            }
        }
    }
    if rendered.is_empty() {
        stderr.to_string()
    } else {
        format!("{}\n{}", rendered.join("\n"), stderr)
    }
}

fn run_cargo_test_no_run_and_locate_binary(project_dir: &std::path::Path, inputs: &CrateInputs) -> Result<std::path::PathBuf, String> {
    let mut cmd = super::rustc_floor::cargo_command()?;
    inject_almide_par_if_rayon(&mut cmd, project_dir);
    cmd.arg("test").arg("--no-run").arg("--quiet").arg("--message-format=json")
        .current_dir(project_dir);
    cmd.arg("--target-dir").arg(project_dir.join("target"));
    append_codegen_rustflags(&mut cmd, false, None);
    inputs.set_cargo_env(&mut cmd);
    super::native_target::pin_cargo_target(&mut cmd, None);
    inputs.lock_cargo_build(project_dir, &mut cmd)?;

    let output = cmd.output().map_err(|e| format!("failed to run cargo: {}", e))?;
    if !output.status.success() {
        let verbose = almide_base::env::flag("ALMIDE_TEST_VERBOSE");
        let combined = render_cargo_json_errors(
            &String::from_utf8_lossy(&output.stdout),
            &String::from_utf8_lossy(&output.stderr),
            verbose,
        );
        return Err(wrap_codegen_leak(combined));
    }

    locate_test_binary(&String::from_utf8_lossy(&output.stdout))
        .ok_or_else(|| "could not determine test binary path from cargo output".to_string())
}

fn locate_test_binary(cargo_json: &str) -> Option<std::path::PathBuf> {
    cargo_json
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter(|json| json.get("reason").and_then(|r| r.as_str()) == Some("compiler-artifact"))
        .filter(|json| json.pointer("/profile/test").and_then(|t| t.as_bool()) == Some(true))
        .find_map(|json| json.get("executable").and_then(|e| e.as_str()).map(std::path::PathBuf::from))
}

pub(super) fn cargo_build_test_with_native(
    rs_code: &str,
    project_dir: &std::path::Path,
    native_deps: &[crate::project::NativeDep],
    source_root: Option<&std::path::Path>,
    inputs: &CrateInputs,
) -> Result<std::path::PathBuf, String> {
    if !needs_runtime_crates(rs_code) && native_deps.is_empty() && source_root.is_none() {
        return cargo_build_test_fast_path(rs_code, project_dir);
    }

    write_generated_cargo_project(rs_code, project_dir, native_deps, inputs)?;

    run_cargo_test_no_run_and_locate_binary(project_dir, inputs)
}

fn contains_rustc_error_code(text: &str) -> bool {
    let bytes = text.as_bytes();
    let needle = b"error[E";
    let mut i = 0;
    while i + needle.len() < bytes.len() {
        if &bytes[i..i + needle.len()] == needle {
            let mut j = i + needle.len();
            let mut digits = 0;
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                digits += 1;
                j += 1;
            }
            if digits >= 4 && j < bytes.len() && bytes[j] == b']' {
                return true;
            }
            i = j;
        } else {
            i += 1;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::{contains_rustc_error_code, defines_entry_point, FAST_PATH_RELEASE_ARGS, GENERATED_CARGO_TOML};

    #[test]
    fn detects_4_digit_rustc_code() {
        assert!(contains_rustc_error_code("error[E0599]: no method named 'foo' found"));
        assert!(contains_rustc_error_code("blah\nerror[E0382]: use of moved value\nblah"));
    }

    #[test]
    fn ignores_3_digit_almide_code() {
        assert!(!contains_rustc_error_code("error[E001]: type mismatch"));
        assert!(!contains_rustc_error_code("error[E013]: ..."));
    }

    #[test]
    fn the_test_binary_is_the_profile_test_artifact() {
        let json = concat!(
            r#"{"reason":"compiler-artifact","target":{"kind":["lib"],"name":"flate2"},"profile":{"test":false},"executable":null}"#, "\n",
            r#"{"reason":"compiler-artifact","target":{"kind":["bin"],"name":"almide-out"},"profile":{"test":false},"executable":"/t/debug/almide-out"}"#, "\n",
            r#"{"reason":"compiler-artifact","target":{"kind":["bin"],"name":"almide-out"},"profile":{"test":true},"executable":"/t/debug/deps/almide_out-abc"}"#, "\n",
            r#"{"reason":"build-finished","success":true}"#, "\n",
        );
        assert_eq!(super::locate_test_binary(json), Some(std::path::PathBuf::from("/t/debug/deps/almide_out-abc")));
        assert_eq!(super::locate_test_binary(r#"{"reason":"compiler-artifact","profile":{"test":false},"executable":"/t/debug/almide-out"}"#), None);
    }

    #[test]
    fn ignores_no_brackets() {
        assert!(!contains_rustc_error_code("error: something went wrong"));
        assert!(!contains_rustc_error_code(""));
    }

    #[test]
    fn a_main_inside_a_string_literal_is_not_a_definition() {
        let crate_src = concat!(
            "pub fn kinds(s: &str) -> Vec<String> { vec![s.to_string()] }\n",
            "#[test]\n",
            "fn t() {\n",
            "    assert_eq!(kinds(\"type P = {}\\nfn add(a: Int) -> Int = a\\n",
            "effect fn main() -> Unit = println(\\\"hi\\\")\\n\"), vec![\"x\".to_string()]);\n",
            "}\n",
        );
        assert!(crate_src.contains("fn main("), "the fixture must still contain the text, or it is not this bug");
        assert!(
            !defines_entry_point(crate_src),
            "a `fn main(` inside a literal counted as a definition — the crate gets no \
             entry point and rustc's E0601 surfaces as an Almide bug (#2370)"
        );
    }

    #[test]
    fn every_spelling_of_a_real_entry_point_still_counts() {
        for src in [
            "fn main() {\n    println!(\"x\");\n}\n",
            "pub fn main() {}\n",
            "fn almide_main() -> i32 { 0 }\n",
            "pub fn almide_main() -> i32 { 0 }\n",
            "use std::io;\n\nfn main() {}\n",
        ] {
            assert!(defines_entry_point(src), "lost a real entry point in:\n{src}");
        }
    }

    #[test]
    fn an_indented_main_is_not_the_crate_entry_point() {
        assert!(!defines_entry_point("mod inner {\n    pub fn main() {}\n}\n"));
    }

    #[test]
    fn the_release_fast_path_links_with_the_cargo_release_profile() {
        let release = GENERATED_CARGO_TOML.split("[profile.release]").nth(1).expect("a release profile");
        assert!(release.contains("lto = true") && release.contains("codegen-units = 1"), "{release}");
        assert!(FAST_PATH_RELEASE_ARGS.contains(&"lto=fat"), "{FAST_PATH_RELEASE_ARGS:?}");
        assert!(FAST_PATH_RELEASE_ARGS.contains(&"codegen-units=1"), "{FAST_PATH_RELEASE_ARGS:?}");
        assert!(!release.contains("debug ="), "{release}");
        assert!(FAST_PATH_RELEASE_ARGS.contains(&"strip=debuginfo"), "{FAST_PATH_RELEASE_ARGS:?}");
    }
}
