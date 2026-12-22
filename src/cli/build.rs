use std::process::Command;
use crate::{project, err};
use super::wasm_debug::debug_build_guard;

/// Flags for [`cmd_build`] — bundled into one struct (was 12 positional
/// params, a max-params violation on its own) so the function signature
/// stays under the params threshold. Field names match `Commands::Build`'s
/// clap fields 1:1, so the call site in `main.rs` builds it directly from
/// the destructured match arm.
pub struct BuildArgs<'a> {
    pub file: &'a str,
    pub output: Option<&'a str>,
    pub target: Option<&'a str>,
    pub release: bool,
    pub fast: bool,
    /// `--target-cpu` (#3604): the CPU a native `--release` build is tuned for.
    pub target_cpu: Option<&'a str>,
    /// `--print-release-rustflags`: print the release codegen flags, do not build.
    pub print_release_rustflags: bool,
    pub unchecked_index: bool,
    pub no_check: bool,
    pub repr_c: bool,
    pub cdylib: bool,
    pub emit_unverified: bool,
    pub verified: bool,
    pub native_verified: bool,
    pub wasm_opt: bool,
    pub component: bool,
    pub heap_cap: Option<u32>,
    /// `--host js` (#2265): write the JS host next to the wasm output.
    pub host: Option<&'a str>,
    /// `--debug` (#1315): DWARF line tables in the wasm output.
    pub debug: bool,
    /// `--explain-copies` (#5509): list the places a block may be copied.
    pub explain_copies: Option<&'a str>,
    /// `--buf-memory[=32|64]` (#5598, #5599): each module-level `var` Buf in
    /// a memory of its own, of that address width.
    pub buf_memory: Option<u8>,
}

fn reject_removed_target(target: Option<&str>) {
    if matches!(target, Some("npm" | "js" | "ts" | "javascript" | "typescript")) {
        let t = target.unwrap_or("npm");
        err(&format!(
            "error: the npm/JavaScript build target has been removed\n  \
             in `almide build --target {t}`\n  \
             supported targets: rust (default, native binary), wasm, linux-musl, or a rustc target triple\n  \
             hint: use `--target wasm` for a portable build"
        ));
        std::process::exit(2);
    }
}

fn compute_output_path(file: &str, output: Option<&str>, is_wasm: bool) -> Result<String, String> {
    let default_output = if output.is_some() {
        String::new()
    } else if is_wasm {
        format!("{}.wasm", file.strip_suffix(".almd").unwrap_or("a.out"))
    } else if std::path::Path::new("almide.toml").exists() {
        match project::manifest_package_name(std::path::Path::new("almide.toml")) {
            Some(name) => {
                project::check_plain_name(&name).map_err(|e| {
                    format!("refusing to name the build output after almide.toml's [package] name: {e}
  hint: fix the name, or pass `-o <path>`")
                })?;
                name
            }
            None => file.strip_suffix(".almd").unwrap_or("a.out").to_string(),
        }
    } else {
        file.strip_suffix(".almd").unwrap_or("a.out").to_string()
    };
    let output_raw = output.unwrap_or(&default_output);

    Ok(if cfg!(target_os = "windows") && !is_wasm
        && !output_raw.ends_with(".exe") && !output_raw.ends_with(".wasm")
    {
        format!("{}.exe", output_raw)
    } else {
        output_raw.to_string()
    })
}

fn native_crate_name(file: &str) -> String {
    let manifest = std::path::Path::new("almide.toml");
    let base = manifest.exists().then(|| project::manifest_package_name(manifest)).flatten()
        .unwrap_or_else(|| std::path::Path::new(file).file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default());
    sanitize_crate_name(&base)
}

fn sanitize_crate_name(name: &str) -> String {
    let clean: String = name.chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' })
        .collect();
    match clean.chars().next() {
        Some(c) if !c.is_ascii_digit() => clean,
        _ => format!("almide_{clean}"),
    }
}

fn cdylib_output_path(output: Option<&str>, crate_name: &str, triple: Option<&str>) -> std::path::PathBuf {
    match output {
        Some(o) => std::path::PathBuf::from(o),
        None => std::path::PathBuf::from(super::native_target::cdylib_file_name(crate_name, triple)),
    }
}

fn install_artifact(built: &std::path::Path, dest: &std::path::Path) -> std::io::Result<()> {
    if let Some(parent) = dest.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let file_name = dest.file_name().map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| dest.to_string_lossy().into_owned());
    let staged = dest.with_file_name(format!(".{}.staged-{}", file_name, std::process::id()));
    let copy_then_rename = std::fs::copy(built, &staged).and_then(|_| std::fs::rename(&staged, dest));
    if copy_then_rename.is_err() {
        let _ = std::fs::remove_file(&staged);
    }
    copy_then_rename
}

fn cmd_build_cdylib(rs_code: &str, crate_name: &str, dest: &std::path::Path, use_release: bool, native_deps: &[project::NativeDep], source_root: Option<&std::path::Path>, note: &str) {
    let project_dir = super::build_dir::cache_base().join("build-cdylib");
    let lib_code = rs_code.replace("fn main()", "fn __almide_unused_main()");
    let _ = std::fs::create_dir_all(&project_dir);
    let _flock = super::build_dir::BuildDirLock::acquire(&project_dir)
        .unwrap_or_else(|e| { err(&e); std::process::exit(1); });
    let built = super::cargo_ice::build_recovering_from_ice(&project_dir, || {
        super::cargo_build_cdylib(&lib_code, &project_dir, crate_name, use_release, native_deps, source_root)
    });
    match built {
        Ok(lib_path) => {
            if let Err(e) = install_artifact(&lib_path, dest) {
                err(&format!("Failed to copy library to {}: {}", dest.display(), e));
                std::process::exit(1);
            }
            err(&format!("Built {}{}", dest.display(), note));
        }
        Err(e) => {
            err(&format!("Compile error:\n{}", e));
            std::process::exit(1);
        }
    }
}

fn cmd_build_native(rs_code: &str, output: &str, use_release: bool, native_deps: &[project::NativeDep], source_root: Option<&std::path::Path>, note: &str) {
    let project_dir = super::build_dir::shared_run_project_dir();
    let _ = std::fs::create_dir_all(&project_dir);
    let flock = super::build_dir::BuildDirLock::acquire(&project_dir)
        .unwrap_or_else(|e| { err(&e); std::process::exit(1); });
    match super::run::build_native_cached_locked(rs_code, use_release, native_deps, source_root, &flock) {
        Ok(bin_path) => {
            if let Err(e) = install_artifact(&bin_path, std::path::Path::new(output)) {
                err(&format!("Failed to copy binary to {}: {}", output, e));
                std::process::exit(1);
            }
            super::phase_lap("install");
            err(&format!("Built {}{}", output, note));
        }
        Err(e) => {
            err(&format!("Compile error:\n{}", e));
            std::process::exit(1);
        }
    }
}

pub fn cmd_build(args: BuildArgs) {
    let BuildArgs {
        file, output, target, release, fast, target_cpu, print_release_rustflags, unchecked_index: _unchecked_index,
        no_check, repr_c, cdylib, emit_unverified, verified, native_verified, wasm_opt, component, heap_cap, host, debug, explain_copies, buf_memory,
    } = args;
    reject_removed_target(target);
    super::phase_lap("cli");
    let is_wasm = matches!(target, Some("wasm" | "wasm32" | "wasi"));
    let is_wasm_direct = matches!(target, Some("wasm"));
    let heap_cap = heap_cap.filter(|n| *n > 0);
    if is_wasm && target_cpu.is_some() {
        err("error: --target-cpu tunes a native --release build; a wasm module is CPU-independent");
        std::process::exit(2);
    }
    if is_wasm && print_release_rustflags {
        err("error: --print-release-rustflags describes a native --release build; a wasm module is not built by rustc");
        std::process::exit(2);
    }

    if is_wasm {
        super::mark_stock_artifact();
        let excepted = crate::project::permissions_project_for(file).is_some_and(|p| !p.except.fs.is_empty() || !p.except.net.is_empty());
        if excepted {
            err("error: [permissions.except] fs and net cannot be carried into a wasm module built for another host: an exception is judged at the place an operation ends up, and only the host that runs the module sees where a name or a link leads");
            err("  hint: run it with `almide run --target wasm` (the embedded host judges the exceptions), build natively, or list the places the program may reach in [permissions]");
            std::process::exit(1);
        }
    }

    if is_wasm_direct {
        let _cap = heap_cap.map(almide_wasm::heap_cap::HeapCapGuard::set);
        let _lines = debug.then(|| debug_build_guard(component, wasm_opt));
        let _copies = explain_copies.map(|_| almide_wasm::copy_sites::ExplainCopiesGuard::set());
        let _placed = buf_memory.map(almide_wasm::BufMemoryGuard::set);
        super::build_wasm::cmd_build_wasm_direct(&super::build_wasm::WasmBuild {
            file, output, allow_unverified: emit_unverified, verified, wasm_opt, component, host,
        });
        if let Some(how) = explain_copies {
            super::explain_copies::report(file, how == "all");
        }
        return;
    }
    if buf_memory.is_some() {
        err("error: --buf-memory is a wasm option: `almide build app.almd --target wasm --buf-memory`");
        std::process::exit(2);
    }
    if explain_copies.is_some() {
        err("error: --explain-copies is a wasm option: `almide build app.almd --target wasm --explain-copies`");
        std::process::exit(2);
    }
    if debug {
        err("error: --debug is a wasm option (DWARF line tables): `almide build app.almd --target wasm --debug`");
        std::process::exit(2);
    }
    if host.is_some() {
        err("error: --host is a wasm option: `almide build app.almd --target wasm --host js`");
        std::process::exit(2);
    }

    let _cross = (!is_wasm).then(|| {
        let env_target = std::env::var("CARGO_BUILD_TARGET").ok();
        match super::native_target::resolve_native_target(target, env_target.as_deref(), std::env::consts::ARCH) {
            Ok(triple) => {
                if let Err(e) = super::native_target::validate_target_cpu(target_cpu, triple.as_deref()) {
                    err(&e);
                    std::process::exit(2);
                }
                super::native_target::CrossTargetGuard::set(triple)
            }
            Err(e) => {
                err(&e);
                std::process::exit(2);
            }
        }
    });
    let _cpu = super::native_target::TargetCpuGuard::set(target_cpu.map(str::to_string));
    if print_release_rustflags {
        crate::out(&super::native_target::release_codegen_rustc_args().join(" "));
        return;
    }

    let requested_output = output;
    let output = compute_output_path(file, output, is_wasm).unwrap_or_else(|e| {
        crate::err(&format!("error: {e}"));
        std::process::exit(1)
    });

    let toolchain_probe = std::thread::Builder::new()
        .name("almide-rustc-probe".into())
        .spawn(super::crate_inputs::prefetch_toolchain_identity)
        .ok();
    let join_probe = || {
        if let Some(h) = toolchain_probe {
            let _ = h.join();
        }
    };

    let opts = crate::codegen::CodegenOptions { repr_c, allow_unverified: false, trace: false, meter_in_codegen: false };
    let (pending, metered, outside_guarantee) = crate::try_compile_pending(file, no_check, &opts)
        .unwrap_or_else(|_| std::process::exit(1));
    super::phase_lap("frontend-tail");

    if is_wasm {
        join_probe();
        if super::wasm_compile::check_wasi_rustc_availability(pending.ir(), &pending.package).is_err() {
            std::process::exit(1);
        }
        super::warn_unverified_route("`--target wasi` (the rustc wasm32-wasip1 route)");
        let rs_code = pending.generate();
        let rs_code = match heap_cap {
            Some(n) => inject_heap_cap(&rs_code, n),
            None => rs_code,
        };
        cmd_build_wasi_rustc(&rs_code, &output, &guarantee_note(&outside_guarantee));
        return;
    }

    if super::native_extern_gate::check(pending.ir(), file).is_err() {
        std::process::exit(1);
    }

    let rs_code = if native_verified && !repr_c && !cdylib {
        super::render_v1_native_or_fallback(pending, metered, &opts)
    } else {
        if repr_c || cdylib {
            super::warn_unverified_route(if cdylib { "`--cdylib`" } else { "`--repr-c`" });
        }
        pending.generate()
    };
    super::phase_lap("v1-render");
    join_probe();
    super::phase_lap("rustc-probe-wait");

    let rs_code = match heap_cap {
        Some(n) => {
            // SAFETY: the whole CLI runs sequentially on the one `almide-main`
            // worker thread and no other thread is alive to read the
            // environment concurrently.
            unsafe { almide_base::env::arm("ALMIDE_NO_RTLIB", "1") };
            inject_heap_cap(&rs_code, n)
        }
        None => rs_code,
    };
    let rs_code = arm_alloc_count(rs_code);
    let rs_code = inject_fs_scope(rs_code, super::fs_scope_for(file));

    let use_release = release || fast;
    let (native_deps, source_root) = super::load_native_build_config(file);
    super::phase_lap("source-prep");
    if let Err(e) = refuse_a_second_allocator(heap_cap, source_root.as_deref()) {
        crate::err(&e);
        std::process::exit(1);
    }

    if cdylib {
        let crate_name = native_crate_name(file);
        let triple = super::native_target::cross_target();
        let dest = cdylib_output_path(requested_output, &crate_name, triple.as_deref());
        cmd_build_cdylib(&rs_code, &crate_name, &dest, use_release, &native_deps, source_root.as_deref(), &guarantee_note(&outside_guarantee));
        return;
    }

    cmd_build_native(&rs_code, &output, use_release, &native_deps, source_root.as_deref(), &guarantee_note(&outside_guarantee));
}

fn refuse_a_second_allocator(heap_cap: Option<u32>, source_root: Option<&std::path::Path>) -> Result<(), String> {
    let counting = match heap_cap {
        Some(_) => "--heap-cap",
        None if alloc_count_armed() => "ALMIDE_ALLOC_COUNT",
        None => return Ok(()),
    };
    let Ok(inputs) = super::crate_inputs::CrateInputs::collect(source_root) else { return Ok(()) };
    let (other, without) = if inputs.manifest_sets_allocator() {
        ("[build] allocator in almide.toml sets it too for this target", "the [build] allocator key")
    } else if inputs.sets_allocator() {
        ("a native module of this project sets it too (a #[global_allocator] in native/*.rs)", "the native allocator")
    } else {
        return Ok(());
    };
    Err(format!(
        "error: {counting} sets the program's allocator, and {other}: a program has one allocator\n  \
         hint: build without {counting}, or without {without}, to measure the heap"
    ))
}

fn inject_heap_cap(rs_code: &str, cap: u32) -> String {
    let runtime = format!(
        r#"// --heap-cap runtime (#1530): hard ceiling on live heap bytes.
const __ALMIDE_HEAP_CAP: usize = {cap};
static __ALMIDE_HEAP_LIVE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static __ALMIDE_HEAP_TRIPPED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
struct __AlmideCapAlloc;
impl __AlmideCapAlloc {{
    fn charge(&self, n: usize) {{
        use std::sync::atomic::Ordering::Relaxed;
        let live = __ALMIDE_HEAP_LIVE.fetch_add(n, Relaxed) + n;
        // TRIPPED gates the abort to fire once; allocations made by the exit
        // path itself pass through instead of re-entering the abort.
        if live > __ALMIDE_HEAP_CAP && !__ALMIDE_HEAP_TRIPPED.swap(true, Relaxed) {{
            use std::io::Write;
            let _ = std::io::stderr().write_all(b"Error: out of memory\n");
            std::process::exit(1);
        }}
    }}
}}
unsafe impl std::alloc::GlobalAlloc for __AlmideCapAlloc {{
    unsafe fn alloc(&self, l: std::alloc::Layout) -> *mut u8 {{
        self.charge(l.size());
        std::alloc::System.alloc(l)
    }}
    unsafe fn alloc_zeroed(&self, l: std::alloc::Layout) -> *mut u8 {{
        self.charge(l.size());
        std::alloc::System.alloc_zeroed(l)
    }}
    unsafe fn dealloc(&self, p: *mut u8, l: std::alloc::Layout) {{
        __ALMIDE_HEAP_LIVE.fetch_sub(l.size(), std::sync::atomic::Ordering::Relaxed);
        std::alloc::System.dealloc(p, l)
    }}
    unsafe fn realloc(&self, p: *mut u8, l: std::alloc::Layout, new: usize) -> *mut u8 {{
        if new > l.size() {{
            self.charge(new - l.size());
        }} else {{
            __ALMIDE_HEAP_LIVE.fetch_sub(l.size() - new, std::sync::atomic::Ordering::Relaxed);
        }}
        std::alloc::System.realloc(p, l, new)
    }}
}}
#[global_allocator]
static __ALMIDE_CAP_ALLOC: __AlmideCapAlloc = __AlmideCapAlloc;
"#
    );
    splice_after_inner_attrs(rs_code, &runtime)
}

fn splice_after_inner_attrs(rs_code: &str, block: &str) -> String {
    let mut split = 0;
    for line in rs_code.split_inclusive('\n') {
        let l = line.trim_start();
        if l.trim().is_empty() || l.starts_with("#![") || l.starts_with("//") {
            split += line.len();
        } else {
            break;
        }
    }
    format!("{}{}{}", &rs_code[..split], block, &rs_code[split..])
}

pub(crate) fn alloc_count_armed() -> bool {
    almide_base::env::flag("ALMIDE_ALLOC_COUNT")
}

pub(crate) fn inject_fs_scope(rs_code: String, roots: Option<Vec<String>>) -> String {
    let Some(roots) = roots else { return rs_code };
    if rs_code.starts_with(almide_codegen::fs_scope::SCOPE_MARKER) || !almide_codegen::fs_scope::FsScope::applies_to(&rs_code) {
        return rs_code;
    }
    let marker = almide::codegen::RT_BOUNDARY_MARKER;
    let (head, user) = match rs_code.find(marker) {
        Some(i) => rs_code.split_at(i + marker.len()),
        None => ("", rs_code.as_str()),
    };
    let (rt_path, rt_use) = if head.is_empty() {
        (String::new(), String::new())
    } else {
        let m = almide::codegen::RUNTIME_MODULE;
        (format!("crate::{m}::"), format!("use crate::{m}::*;\n"))
    };
    let scope = almide_codegen::fs_scope::FsScope::new(&roots, &rt_path, &rt_use, user).unwrap_or_else(|e| {
        err(&format!("error: {e}"));
        std::process::exit(1)
    });
    let user = scope.wrap_calls(user).unwrap_or_else(|e| {
        err(&format!("error: {e}"));
        std::process::exit(1)
    });
    if head.is_empty() {
        splice_after_inner_attrs(&user, &scope.prelude)
    } else {
        format!("{head}{}{user}", scope.prelude)
    }
}

pub(crate) fn arm_alloc_count(rs_code: String) -> String {
    if !alloc_count_armed() {
        return rs_code;
    }
    // SAFETY: the whole CLI runs sequentially on the one `almide-main` worker
    // thread and no other thread is alive to read the environment concurrently.
    unsafe { almide_base::env::arm("ALMIDE_NO_RTLIB", "1") };
    inject_alloc_count(&rs_code)
}

pub(crate) fn inject_alloc_count(rs_code: &str) -> String {
    const RUNTIME: &str = r#"// ALMIDE_ALLOC_COUNT runtime (#2228): count every allocation of the program's own work.
struct __AlmideCountAlloc;
static __ALMIDE_ALLOCS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static __ALMIDE_DEALLOCS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static __ALMIDE_REALLOCS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static __ALMIDE_LIVE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static __ALMIDE_PEAK: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
impl __AlmideCountAlloc {
    fn grow(&self, n: usize) {
        use std::sync::atomic::Ordering::Relaxed;
        let live = __ALMIDE_LIVE.fetch_add(n, Relaxed) + n;
        __ALMIDE_PEAK.fetch_max(live, Relaxed);
    }
    fn reset() {
        use std::sync::atomic::Ordering::Relaxed;
        for c in [&__ALMIDE_ALLOCS, &__ALMIDE_DEALLOCS, &__ALMIDE_REALLOCS, &__ALMIDE_LIVE, &__ALMIDE_PEAK] {
            c.store(0, Relaxed);
        }
    }
    fn report() {
        use std::io::Write;
        use std::sync::atomic::Ordering::Relaxed;
        let line = format!(
            "__ALMD_ALLOC allocs={} deallocs={} reallocs={} peak={}
",
            __ALMIDE_ALLOCS.load(Relaxed), __ALMIDE_DEALLOCS.load(Relaxed),
            __ALMIDE_REALLOCS.load(Relaxed), __ALMIDE_PEAK.load(Relaxed),
        );
        let _ = std::io::stderr().write_all(line.as_bytes());
    }
}
unsafe impl std::alloc::GlobalAlloc for __AlmideCountAlloc {
    unsafe fn alloc(&self, l: std::alloc::Layout) -> *mut u8 {
        __ALMIDE_ALLOCS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.grow(l.size());
        std::alloc::System.alloc(l)
    }
    unsafe fn alloc_zeroed(&self, l: std::alloc::Layout) -> *mut u8 {
        __ALMIDE_ALLOCS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.grow(l.size());
        std::alloc::System.alloc_zeroed(l)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: std::alloc::Layout) {
        __ALMIDE_DEALLOCS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        __ALMIDE_LIVE.fetch_sub(l.size(), std::sync::atomic::Ordering::Relaxed);
        std::alloc::System.dealloc(p, l)
    }
    unsafe fn realloc(&self, p: *mut u8, l: std::alloc::Layout, new: usize) -> *mut u8 {
        __ALMIDE_REALLOCS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if new > l.size() {
            self.grow(new - l.size());
        } else {
            __ALMIDE_LIVE.fetch_sub(l.size() - new, std::sync::atomic::Ordering::Relaxed);
        }
        std::alloc::System.realloc(p, l, new)
    }
}
#[global_allocator]
static __ALMIDE_COUNT_ALLOC: __AlmideCountAlloc = __AlmideCountAlloc;
/// Armed as the FIRST local of `main`, so it drops LAST: every value main's
/// body allocated has been freed when the report is written.
struct __AlmideAllocGuard;
impl __AlmideAllocGuard {
    fn arm() -> Self { __AlmideCountAlloc::reset(); __AlmideAllocGuard }
}
impl Drop for __AlmideAllocGuard {
    fn drop(&mut self) { __AlmideCountAlloc::report(); }
}
"#;
    let spliced = splice_after_inner_attrs(rs_code, RUNTIME);
    match spliced.find("\nfn main() {\n") {
        Some(m) => {
            let at = m + "\nfn main() {\n".len();
            format!("{}    let __almide_alloc_guard = __AlmideAllocGuard::arm();\n{}", &spliced[..at], &spliced[at..])
        }
        None => spliced,
    }
}

fn cmd_build_wasi_rustc(rs_code: &str, output: &str, note: &str) {
    let stem = output.strip_suffix(".wasm").unwrap_or(output);
    let tmp_rs = format!("{}.rs", stem);
    if let Err(e) = std::fs::write(&tmp_rs, rs_code) {
        err(&format!("Failed to write {}: {}", tmp_rs, e));
        std::process::exit(1);
    }

    let rustc = Command::new(&crate::find_rustc())
        .arg(&tmp_rs)
        .arg("-o").arg(output)
        .arg("-C").arg("overflow-checks=no")
        .arg("--edition").arg("2021")
        .arg("--target").arg("wasm32-wasip1")
        .arg("-C").arg("opt-level=3")
        .arg("-C").arg("lto=yes")
        .arg("-C").arg("target-feature=+simd128")
        .output()
        .unwrap_or_else(|e| { err(&format!("Failed to run rustc: {}", e)); std::process::exit(1); });

    let _ = std::fs::remove_file(&tmp_rs);

    if !rustc.status.success() {
        let stderr = String::from_utf8_lossy(&rustc.stderr);
        err(&format!("Compile error:\n{}", stderr));
        std::process::exit(1);
    }

    err(&format!("Built {}{}", output, note));
}

pub(super) fn guarantee_note(sites: &[String]) -> String {
    match sites {
        [] => String::new(),
        _ => {
            let shown = sites.iter().take(3).cloned().collect::<Vec<_>>().join("; ");
            let more = if sites.len() > 3 { format!("; and {} more", sites.len() - 3) } else { String::new() };
            format!(" — outside the memory-safety guarantee: {shown}{more}")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_crate_name_is_an_identifier_whatever_the_package_is_called() {
        assert_eq!(sanitize_crate_name("almide_ui"), "almide_ui");
        assert_eq!(sanitize_crate_name("my-lib"), "my_lib");
        assert_eq!(sanitize_crate_name("out/libx.dylib"), "out_libx_dylib");
        assert_eq!(sanitize_crate_name("3d"), "almide_3d");
        assert_eq!(sanitize_crate_name(""), "almide_");
    }

    #[test]
    fn a_cdylib_output_is_the_path_given_else_the_target_named_default() {
        for o in ["x", "out/libx.dylib", "/abs/dir/libx.so", "x.dll"] {
            assert_eq!(cdylib_output_path(Some(o), "pkg", None), std::path::PathBuf::from(o));
        }
        assert_eq!(
            cdylib_output_path(None, "pkg", Some("x86_64-unknown-linux-gnu")),
            std::path::PathBuf::from("libpkg.so")
        );
        assert_eq!(
            cdylib_output_path(None, "pkg", Some("x86_64-pc-windows-gnu")),
            std::path::PathBuf::from("pkg.dll")
        );
    }
}
