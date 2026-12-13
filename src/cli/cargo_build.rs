/// Cargo/rustc build orchestration for generated Rust code: the rlib fast
/// paths and the `cargo build` / `cargo test --no-run` drivers. The Cargo.toml
/// template lives in `cargo_toml.rs`, what a build copies into the crate and
/// the environment cache key in `crate_inputs.rs`, and the stale-session
/// recovery in `cargo_ice.rs`. `cargo_build_cdylib`, `cargo_build_generated`,
/// `cargo_build_generated_with_native` and `cargo_build_test_with_native`
/// are `pub(super)` because `build.rs`/`repl.rs`/`run.rs` (siblings under
/// `cli`) call them via `super::cargo_build_*`; everything else here is
/// used only within this file.

use super::cargo_toml::{
    build_cargo_toml, generated_crate_deps, inject_almide_par_if_rayon, needs_runtime_crates,
    GENERATED_CARGO_TOML,
};
use super::crate_inputs::{toolchain_identity, CrateInputs};
/// Build generated Rust code as a cdylib shared library (.dylib/.so) in
/// `project_dir` and return the built library's path there. `lib_name` is the
/// Cargo crate name — a valid identifier, never the output path (#3349).
pub(super) fn cargo_build_cdylib(rs_code: &str, project_dir: &std::path::Path, lib_name: &str, release: bool, native_deps: &[crate::project::NativeDep], source_root: Option<&std::path::Path>) -> Result<std::path::PathBuf, String> {
    let src_dir = project_dir.join("src");
    std::fs::create_dir_all(&src_dir).map_err(|e| format!("failed to create {}: {}", src_dir.display(), e))?;
    // Base manifest for a cdylib; `build_cargo_toml` folds in `[native-deps]` and
    // `CrateInputs::apply` appends any dependency-package native deps below — so a
    // cdylib wires native crates exactly like the bin path (#719). Previously this
    // wrote a dep-free manifest and `rs_code` verbatim, so `@extern(rust, …)`
    // modules were undeclared (E0433) and `[native-deps]` never reached cargo.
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

    // Copy `native/*.rs` shims into src/ + inject `mod <stem>;`, then pull native
    // modules + `[native-deps]` from dependency packages — same wiring as
    // `write_generated_cargo_project`: every manifest edit is made in memory,
    // then the manifest is written once (#4521).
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
    // The library is located under `project_dir/target` below; an inherited
    // `CARGO_TARGET_DIR` would send it elsewhere and turn the build into
    // "expected library not found" (the bin path's twin of #2230's fix).
    cmd.arg("--target-dir").arg(project_dir.join("target"));
    if release {
        cmd.arg("--release");
    }
    // A cdylib keeps the plain profile: the backtrace split is linked into executables only.
    append_codegen_rustflags(&mut cmd, release, None);
    // #2772: the requested target (or the host) is stated, never inherited.
    let triple = super::native_target::cross_target();
    super::native_target::pin_cargo_target(&mut cmd, triple.as_deref());
    let profile = if release { "release" } else { "debug" };
    let lib_filename = super::native_target::cdylib_file_name(&lib_name.replace('-', "_"), triple.as_deref());
    let lib_path = super::native_target::artifact_dir(project_dir, triple.as_deref(), profile).join(&lib_filename);
    // A library left by an earlier build must not stand in for this one.
    let _ = std::fs::remove_file(&lib_path);
    // The locked `[native-deps]` closure, checked before anything compiles.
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

    // The library stays in the scratch dir; the caller installs it at the
    // requested output path (#3349).
    Ok(lib_path)
}

/// Does the generated crate DEFINE an entry point?
///
/// THE ONE PLACE THIS QUESTION IS ANSWERED (#2370). It used to be asked three
/// times in three spellings: twice here as `code.contains("fn main(")` (the
/// auto-`main` guards) and once in `run.rs` as `code.contains("\nfn main(")`
/// plus a `"\npub fn main("` arm the copies here did not have. Three answers to
/// one question is how they drift, and they had: the unanchored pair counted a
/// `fn main(` inside a STRING LITERAL. A library package embedding Almide source
/// as test data — a tool that processes source is the natural case — matched its
/// own fixture text, so no `fn main() {}` was appended and rustc's `E0601: main
/// function not found` reached the author under "codegen produced invalid Rust —
/// this is an Almide bug".
///
/// Anchoring is what separates a definition from a mention: a crate-root item
/// begins its line, and inside a literal the newlines are `\n` escapes, so the
/// fixture is one physical line starting with something else. The `pub` arms are
/// load-bearing once anchored — `contains` matched them by accident, as a
/// substring of `pub fn main(`.
///
/// What this still is NOT: a parse. It is a narrowed convention, not the
/// mechanism. The mechanism is the IR — `build.rs` asks
/// `ir_program.functions.iter().any(|f| f.name.as_str() == "main")` — and moving
/// this to that would mean threading the fact from codegen down to the two
/// consumers here — tracked as #2372, so the narrowing has an owner rather than
/// living only in this comment. Both ways the old spellings were wrong are gated
/// in this file's `mod tests`, and both fail against the unanchored predicate.
pub(super) fn defines_entry_point(code: &str) -> bool {
    code.lines().any(|l| {
        l.starts_with("fn main(")
            || l.starts_with("pub fn main(")
            || l.starts_with("fn almide_main(")
            || l.starts_with("pub fn almide_main(")
    })
}

/// Build generated Rust code using cargo.
/// Returns the path to the built binary on success.
pub(super) fn cargo_build_generated(rs_code: &str, project_dir: &std::path::Path, release: bool) -> Result<std::path::PathBuf, String> {
    cargo_build_generated_with_native(rs_code, project_dir, release, &[], None, &CrateInputs::default())
}

/// Build generated Rust code with optional native Rust dependencies and source files.
/// `cargo_build_generated_with_native`'s dependency-free rlib fast path:
/// link the precompiled runtime instead of recompiling its ~2000 lines per
/// build. The runtime is compiled at the same opt-level as the binary (3 for
/// `--release`, 1 for debug/`almide run`), so it is fully optimized; only
/// its compilation is amortized. Net: shipping builds drop from ~27-33s to
/// ~1-2s (~20x).
///
/// `--release` links with fat LTO and one codegen unit — the profile the
/// cargo path below writes (`lto = true`, `codegen-units = 1`) and the flags
/// the handwritten Rust references are measured with. Without it the runtime
/// and std sit behind a crate boundary nothing inlines across: measured
/// 2026-10-09 (arm64 macOS, best-of-7 medians), `onebrc agg` over 2M lines
/// ran 0.245 s without LTO against 0.203 s with it (thin LTO: 0.204 s;
/// `codegen-units=1` alone: 0.242 s — the boundary, not the unit count, is
/// the cost), `strchurn 4000000` 0.211 s against 0.194 s. A
/// `#[inline]` on the runtime wrappers would not recover it: a monolithic
/// non-LTO build of the same source measured the same as the rlib build.
/// The price is link time on release builds only — ~0.3 s → ~2.2 s for
/// these programs; the debug / `almide run` builds keep the fast link.
/// `ALMIDE_NO_RTLIB=1` still forces the monolithic cargo build.
///
/// Returns `None` on ANY failure (a `?`-propagated missing rlib/slim-main,
/// a write failure, or a nonzero rustc exit) — the caller falls through to
/// the cargo-based slow path unconditionally, so correctness never
/// regresses, only the speedup is forfeited. Extracted verbatim (the
/// original's `if let (Ok(_), Some(_))` tuple-match + nested `if`s become
/// this function's `?` chain — same "either piece missing → skip" semantics).
/// The link profile a `--release` fast-path build adds: the cargo path's
/// `[profile.release]` (`lto = true`, `codegen-units = 1`), spelled for rustc.
///
/// `strip=debuginfo` is the third half of that profile (#2092): cargo strips
/// debug info from a release binary whose profile asks for none (`debug = 0`,
/// cargo ≥ 1.77), but a bare rustc keeps the DWARF that std's precompiled
/// rlibs carry and links it into the binary. That DWARF was ~1.6 MB of every
/// fast-path release binary — a program that touched the heap shipped at
/// ~2.0 MB while one the cargo path built (no runtime use) shipped at 0.37 MB.
/// Only `.debug_*` sections go: the code, the symbol table (backtraces still
/// name their frames) and every message the program prints are unchanged.
pub(super) const FAST_PATH_RELEASE_ARGS: [&str; 6] = ["-C", "lto=fat", "-C", "codegen-units=1", "-C", "strip=debuginfo"];

/// The profile flags the rlib fast path compiles the PROGRAM crate with —
/// the standard codegen's normal native build. Nothing pins debug assertions
/// or overflow checks, so rustc's defaults decide both: off above opt-level 0.
/// The v1 program crate is held to these effective settings
/// (`v1_rustc_build`'s `the_program_crate_profile_is_the_standard_builds`).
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
    // The runtime is built for the same CPU as the main crate: fat LTO does
    // not inline across functions whose target features differ.
    let cpu = release.then(super::native_target::release_target_cpu).flatten();
    // The LLVM options reach the runtime too: a loop it vectorized before LTO
    // stays vectorized through it, and its own loops are unrolled like the
    // program's.
    let llvm = super::native_target::runtime_llvm_args(release);
    // Slim first: a source without the runtime boundary (a v1 render) has no
    // use for the v0 runtime rlib, so it must not pay for building one.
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
        // else: fall through to the self-contained cargo build
        None
    }
}

/// Write the generated Cargo.toml + `src/main.rs` for a cargo-based build:
/// creates `src/`, writes the manifest with every crate the program needs
/// ([`generated_crate_deps`], shared with the cdylib route), injects native
/// modules (`inputs`: the package's and its dependencies'), auto-generates
/// an empty `fn main()` for library-only code, and writes both files.
/// Matrix programs need NO extra deps: the flat AlmideMatrix runtime + the
/// embedded almide-kernel SIMD modules are pure Rust (the burn/BLAS splice
/// retired with the 0.28 flat-matrix runtime — its Vec<Vec<f64>> marker no
/// longer existed anywhere except inside the embedded kernel bridge, where
/// the splicer misfired, #739). Extracted verbatim — shared by
/// `cargo_build_generated_with_native` and `cargo_build_test_with_native`,
/// which had identical copies of this setup.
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

    // The package's and its dependencies' native modules + dependency
    // native-deps — exactly the inputs the cache key was computed from. The
    // manifest is edited in memory and written once, below (#4521).
    inputs.apply(&mut final_code, &src_dir, &mut cargo_toml)?;

    // A v1 render's runtime part becomes a crate of its own, under the
    // runtime's profile (`cargo_toml::split_runtime_crate`).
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
    // The `[native-deps]` closure is built at the versions `almide-native.lock` holds.
    inputs.seed_cargo_lock(project_dir)?;

    // Library modules may not define main — auto-generate an empty one
    if !defines_entry_point(&final_code) {
        final_code.push_str("\nfn main() {}\n");
    }

    let final_code = super::module_files::split_module_files(&final_code, &src_dir)?;
    std::fs::write(src_dir.join("main.rs"), &final_code)
        .map_err(|e| format!("failed to write main.rs: {}", e))?;

    Ok(src_dir)
}

/// Run `cargo build` in `project_dir` and locate the resulting binary.
/// Extracted verbatim from `cargo_build_generated_with_native`'s tail.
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
    // #2772: remove the previous build's binary first. Cargo re-links it into
    // place on every successful build (fresh or not), so this costs nothing —
    // and if anything ever sends the output elsewhere, the result is a loud
    // "expected binary not found" instead of the stale binary copied out as
    // though it were this build's.
    let _ = std::fs::remove_file(&bin_path);

    let mut cmd = super::rustc_floor::cargo_command()?;
    inject_almide_par_if_rayon(&mut cmd, project_dir);
    cmd.arg("build").current_dir(project_dir);
    // One non-incremental compile, as v0's rustc fast path makes. An
    // incremental session splits the program into per-module codegen units
    // that inline across nothing: a certified render's `map(..).collect()`
    // ran its closure through an outlined `from_iter`, 1.6x the same source
    // built in one session (#4006, mi1). This repo's CI sets the variable for
    // every job, so only a user's build saw it. A `CARGO_INCREMENTAL` the
    // caller set is theirs and stays (the stale-session recovery is staged
    // that way).
    if std::env::var_os("CARGO_INCREMENTAL").is_none() {
        cmd.env("CARGO_INCREMENTAL", "0");
    }
    // The binary is located under `project_dir/target` below; an inherited
    // `CARGO_TARGET_DIR` (a common user setting, and what `cargo test` hands
    // the harness's own child processes) would send it elsewhere and turn the
    // build into "expected binary not found" (#2228 hit it first-hand).
    cmd.arg("--target-dir").arg(project_dir.join("target"));
    if release {
        cmd.arg("--release");
    }
    append_codegen_rustflags(&mut cmd, release, split);
    inputs.set_cargo_env(&mut cmd);
    // Suppress cargo's chatty output
    cmd.arg("--quiet");
    // #2772: the target is stated (`--target` for a cross build) and an
    // inherited `CARGO_BUILD_TARGET` removed, so the binary lands at
    // `bin_path` and nowhere else.
    super::native_target::pin_cargo_target(&mut cmd, triple.as_deref());
    // The locked `[native-deps]` closure, checked before anything compiles.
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
    // An identifier, not a substring: a user literal spelling the prefix is
    // emitted verbatim and must not route the build off the fast path (#3486).
    let uses_matrix = almide_codegen::rust_idents::has_ident_with_prefix(rs_code, "almide_rt_matrix_");

    // The rlib fast path links a HOST-built runtime with a bare host rustc, so a
    // cross build (#2772) always takes the cargo path.
    let bare_rustc = !almide_base::env::flag("ALMIDE_NO_RTLIB")
        && super::native_target::cross_target().is_none()
        && !uses_matrix && !needs_runtime_crates(rs_code)
        && native_deps.is_empty() && source_root.is_none();
    super::phase_lap("route-scan");
    if bare_rustc {
        if let Some(built) = try_rlib_fast_build(rs_code, project_dir, release) {
            return built;
        }
        // No runtime boundary to slim at (a v1 render): the crate still
        // depends on nothing but std, so rustc builds it without cargo.
        if inputs.is_empty() {
            if let Some(built) = super::v1_rustc_build::try_build(rs_code, project_dir, release) {
                return built;
            }
        }
    }

    let src_dir = write_generated_cargo_project(rs_code, project_dir, native_deps, inputs)?;
    let written = std::fs::read_to_string(src_dir.join("main.rs"))
        .map_err(|e| format!("failed to read back {}: {}", src_dir.join("main.rs").display(), e))?;

    // `[build] allocator` or a native module's `#[global_allocator]` (#5130)
    // replaces the allocator as the program's own would: the split's printer
    // must not be linked.
    let split = if release && !inputs.sets_allocator() { release_split_for(rs_code) } else { None };
    let bin_path = run_cargo_build_and_locate_binary(project_dir, release, split, inputs)?;
    source_still_ours(&src_dir.join("main.rs"), &written)?;
    Ok(bin_path)
}

/// Is the generated source the build compiled still the one this process
/// wrote (#4269)? The scratch dir is shared and every writer holds its
/// `BuildDirLock`, but a process outside that protocol (another almide
/// version, a manual edit, a cache sweep) that rewrites the file while
/// rustc runs makes the binary someone else's program — and the build used
/// to report `Built` for it with exit 0. A changed file is a failed build:
/// the caller says so and exits non-zero instead of installing it.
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

/// Scrub rustc output when our codegen produces invalid Rust — replaces
/// generated paths with placeholders and prepends a bug-report banner so
/// users (and harness classifiers) don't mistake a compiler bug for a
/// user-facing language error. No-op when the output is clean.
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

/// A cargo build's codegen flags ([`super::native_target::codegen_rustc_args`]:
/// the LLVM options of every level, and for `--release` the `-C target-cpu`
/// and the release LLVM options), appended to the RUSTFLAGS the child already
/// has — set on `cmd` (the rayon cfg) or inherited — so neither replaces the
/// other, and ours come last.
///
/// `split` adds the backtrace-split sysroot and object ([`super::std_split`])
/// when its paths can be spelled in the space-separated RUSTFLAGS and the
/// inherited flags do not already name a sysroot.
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

/// The backtrace split ([`super::std_split`]) a `--release` link of `rs_code`
/// uses, if any. A program with its own `#[global_allocator]` (the heap-cap
/// allocator, a native dependency's) keeps the plain profile: the split's
/// precompiled printer allocates through its own copy of the default
/// allocator, which is the program's allocator only when the program has
/// not replaced it.
pub(super) fn release_split_for(rs_code: &str) -> Option<&'static super::std_split::StdSplit> {
    if rs_code.contains("global_allocator") {
        return None;
    }
    super::std_split::release_std_split()
}

/// Path to the precompiled `almide_rt` runtime rlib, built once per process.
///
/// The runtime (string/list/map/... ops, RcCow, AlmideConcat, the equality
/// macros) is identical across every compiled file, yet the inline-source model
/// makes rustc recompile all ~2000 lines of it for each one (~2.2s/file). The
/// rlib model — Rust's own — compiles it once into an `.rlib`; per-file rustc
/// then just links it (~0.4s/file).
///
/// Keyed by a hash of the runtime source + rustc version + opt profile, so a
/// compiler upgrade or a runtime edit transparently rebuilds. Cross-process
/// builders serialize on a per-dir advisory lock; a warm cache is a stat.
///
/// `opt_level` selects the optimization the runtime is compiled at: "1" for
/// tests/debug (where runtime speed is irrelevant), "3" for release shipping
/// (so the linked runtime keeps full optimization). Each level is cached
/// separately and built at most once per process. `cpu` is the release
/// `-C target-cpu` and `llvm` the release LLVM options (#3604), part of the
/// identity like the opt level.
fn ensure_runtime_rlib(opt_level: &str, cpu: Option<&str>, llvm: &[&str]) -> Result<std::path::PathBuf, String> {
    use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
    type Memo = std::collections::HashMap<String, Result<std::path::PathBuf, String>>;
    /// The per-process memo of built runtimes. The lock is held only across a
    /// map lookup or insert, neither of which can leave the map half-written,
    /// so a poisoned lock still guards a consistent memo.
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
        // This rlib is in use NOW: refresh its mtime (nothing else does — a
        // warm cache is a bare `exists()`), then let the daily sweep empty
        // the rlib dirs of runtimes and toolchains nobody has linked for a
        // week (#2504). The touch comes first, so the sweep can never evict
        // the dir this process is about to link against.
        super::build_dir::touch_used(rlib);
        if let Some(dir) = rlib.parent() {
            super::build_dir::sweep_rtlib_cache(dir);
        }
    }
    memo().insert(memo_key, result.clone());
    result
}

/// How the runtime rlib is code-generated (#3829): four codegen units and no
/// local ThinLTO pass. rustc's default (16 units, then ThinLTO across them)
/// spent ~1.7 s of the ~4.1 s cold runtime build in that ThinLTO pass at
/// opt-level 1 (`-Z time-passes`, c4-standard-8). Turning the pass off alone
/// saved ~0.75 s but cost programs at opt-level 1 the inlining between units
/// (decode +6.7%, binarytrees +3.8%); four units keep most of the
/// related code in one unit, recover that (within 1.5% on the perf rows), and
/// build faster still (lisp cold build 4.49 s -> 3.64 s). A `--release` link
/// runs fat LTO over the rlib's embedded bitcode, so the release binaries
/// measured within run-to-run noise (+-3%, both directions) while their cold
/// build went 7.76 s -> 6.50 s. Part of the cache key, so an rlib cached with
/// other flags is never linked.
const RUNTIME_RLIB_CODEGEN_ARGS: [&str; 4] = ["-C", "lto=off", "-C", "codegen-units=4"];

fn build_runtime_rlib(opt_level: &str, cpu: Option<&str>, llvm: &[&str]) -> Result<std::path::PathBuf, String> {
    let src = crate::codegen::emit_runtime_crate();
    let rustc = crate::find_rustc();
    // `-vV`, not `--version`: two toolchains of one version for different
    // hosts (x86_64 under Rosetta and arm64) must not share an rlib.
    let rustc_ver = toolchain_identity();
    // The profile string here MUST match the per-file rustc invocation that links it.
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
        return Ok(rlib); // another builder won the race while we waited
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

/// `cargo_build_test_with_native`'s dependency-free fast path: an rlib-linked
/// build first (falls through to the fully self-contained inline build on
/// any failure). Extracted verbatim — once entered, the original code
/// always returned before reaching the slow (cargo-based) path below, so
/// this is a genuine alternative branch, not a mid-body early exit.
fn cargo_build_test_fast_path(rs_code: &str, project_dir: &std::path::Path) -> Result<std::path::PathBuf, String> {
    let bin_path = project_dir.join("almide_test_bin");

    // rlib fast path: link the precompiled runtime instead of recompiling
    // its ~2000 lines per file (~2.2s → ~0.4s). Any failure (e.g. a runtime
    // vs. user type collision that only manifests cross-crate) falls through
    // to the inline path below, so this never regresses correctness — at
    // worst a file pays one extra rustc. Opt out with ALMIDE_NO_RTLIB=1.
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
                // opt-level=0 for the slim main: the runtime (the part that
                // benefits from optimization) is already compiled into the
                // rlib at opt-level=1, and test user code is short-lived, so
                // optimizing it just burns compile time. opt0 + rlib is ~2.7x
                // over the inline opt1 path; opt1 + rlib only ~1.6x.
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
                    // else: fall through to the self-contained inline build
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

/// `cargo_build_test_with_native`'s compiler-message renderer for the slow
/// (cargo-based) path: `--quiet` suppresses cargo's own error display, so
/// rustc messages must be read back out of the `--message-format=json`
/// stdout stream. Extracted verbatim — a pure formatting step over its
/// parameters.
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

/// Run `cargo test --no-run` in `project_dir` and locate the resulting test
/// binary from its `--message-format=json` output. Extracted verbatim from
/// `cargo_build_test_with_native`'s tail.
fn run_cargo_test_no_run_and_locate_binary(project_dir: &std::path::Path, inputs: &CrateInputs) -> Result<std::path::PathBuf, String> {
    // Use `cargo test --no-run` to build the test binary without running it
    let mut cmd = super::rustc_floor::cargo_command()?;
    inject_almide_par_if_rayon(&mut cmd, project_dir);
    cmd.arg("test").arg("--no-run").arg("--quiet").arg("--message-format=json")
        .current_dir(project_dir);
    // The crate's own target dir, as the bin and cdylib paths pin theirs. An
    // inherited `CARGO_TARGET_DIR` sent every test crate's build to one
    // shared dir, where each links the same `almide_out-<hash>` test binary:
    // two test files built at once each took whichever binary was there when
    // its build ended, so a file could run — and pass on — another file's
    // tests. The lock that orders a build and its copy-out is per crate dir.
    cmd.arg("--target-dir").arg(project_dir.join("target"));
    append_codegen_rustflags(&mut cmd, false, None);
    inputs.set_cargo_env(&mut cmd);
    // A test binary must run on this machine: never inherit a cross target.
    super::native_target::pin_cargo_target(&mut cmd, None);
    // The locked `[native-deps]` closure, checked before anything compiles.
    inputs.lock_cargo_build(project_dir, &mut cmd)?;

    let output = cmd.output().map_err(|e| format!("failed to run cargo: {}", e))?;
    if !output.status.success() {
        // --quiet suppresses cargo's own error display, but rustc messages
        // come through stdout as JSON (--message-format=json). Extract the
        // "rendered" field from each compiler-message so the user sees the
        // real error spans, not just "1 previous error; N warnings emitted".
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

/// The libtest harness among `cargo test --no-run --message-format=json`'s
/// artifacts: the one built with `profile.test == true`. `cargo test` also
/// builds the crate's plain `bin` (an executable too, whose `main` runs no
/// test), and taking the first executable artifact handed that one back —
/// every test file on the cargo route (a runtime crate: http, zlib, …) ran
/// zero tests and exited 0.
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
    // Fast path: the generated test crate is dependency-free (the runtime is
    // inlined as source). `cargo test --no-run` serializes concurrent builds on
    // cargo's global `~/.cargo/.package-cache` lock — even across separate
    // project dirs — so a parallel test run is effectively sequential. A bare
    // `rustc --test` has no such lock, so per-file builds run truly in parallel.
    if !needs_runtime_crates(rs_code) && native_deps.is_empty() && source_root.is_none() {
        return cargo_build_test_fast_path(rs_code, project_dir);
    }

    write_generated_cargo_project(rs_code, project_dir, native_deps, inputs)?;

    run_cargo_test_no_run_and_locate_binary(project_dir, inputs)
}

/// Detect rustc-style `error[E\d{4}]` codes leaking through our checker.
/// Almide's diagnostic codes are 3 digits (E001..E099); rustc uses 4 digits
/// (E0001..E9999). A 4-digit code in the output unambiguously means our
/// codegen produced invalid Rust — flag it for the bug-report wrapper so
/// dojo classifiers don't mistake it for a user-facing language error.
fn contains_rustc_error_code(text: &str) -> bool {
    let bytes = text.as_bytes();
    let needle = b"error[E";
    let mut i = 0;
    while i + needle.len() < bytes.len() {
        if &bytes[i..i + needle.len()] == needle {
            // Count consecutive digits after `error[E`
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

    /// `cargo test --no-run` lists the plain bin before the test harness; the
    /// harness (profile.test) is the binary a test run executes.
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

    // #2370: the question "does this crate define an entry point" is answered
    // once, by `defines_entry_point`. These pin the two ways the old spellings
    // were wrong, so the narrowing cannot be quietly widened back.

    /// The defect: a library crate whose only `fn main(` is inside a STRING
    /// LITERAL. `contains("fn main(")` said yes, no empty main was appended,
    /// and rustc's E0601 was reported to the author as a compiler bug.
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

    /// The other direction: anchoring must not LOSE a real entry point, or an
    /// empty `main` is appended next to the real one and the crate stops
    /// compiling. `pub` is load-bearing here — unanchored `contains` matched it
    /// only as a substring.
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

    /// An indented `fn main(` is not a crate-root item — it is inside a module
    /// or a block, and it is not the entry point rustc looks for.
    #[test]
    fn an_indented_main_is_not_the_crate_entry_point() {
        assert!(!defines_entry_point("mod inner {\n    pub fn main() {}\n}\n"));
    }

    /// The fast path short-circuits the cargo build; a `--release` binary it
    /// links must carry the profile the cargo path would have written.
    #[test]
    fn the_release_fast_path_links_with_the_cargo_release_profile() {
        let release = GENERATED_CARGO_TOML.split("[profile.release]").nth(1).expect("a release profile");
        assert!(release.contains("lto = true") && release.contains("codegen-units = 1"), "{release}");
        assert!(FAST_PATH_RELEASE_ARGS.contains(&"lto=fat"), "{FAST_PATH_RELEASE_ARGS:?}");
        assert!(FAST_PATH_RELEASE_ARGS.contains(&"codegen-units=1"), "{FAST_PATH_RELEASE_ARGS:?}");
        // #2092: the cargo release profile asks for no debug info, so cargo
        // strips it; the fast path has to say so to rustc itself.
        assert!(!release.contains("debug ="), "{release}");
        assert!(FAST_PATH_RELEASE_ARGS.contains(&"strip=debuginfo"), "{FAST_PATH_RELEASE_ARGS:?}");
    }
}
