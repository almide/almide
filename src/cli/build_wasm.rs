//! `almide build --target wasm`: render the module, package it for the
//! requested runtime (a WASI core module, a 0.2/0.3 component, or the
//! `wasi:http` serve export), write it, and say which leg produced it.

use crate::err;
use super::wasm_compile::compile_to_wasm_bytes_surfaced;
use super::wasm_debug::with_debug_lines;

/// `--host js` (#2265): write `<mod>.js` + `<mod>.d.ts` next to the module
/// (a refusal removes the module too, so a failed build leaves nothing) and
/// return the note the `Built` line appends.
fn write_js_host(output: &str, file: &str, bytes: &[u8], surface: &crate::cli::js_host::HostSurface) -> String {
    let base = output.strip_suffix(".wasm").unwrap_or(output);
    let (js_path, dts_path) = (format!("{base}.js"), format!("{base}.d.ts"));
    let wasm_name = std::path::Path::new(output).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| output.to_string());
    let notes = crate::cli::js_host::ExportNotes {
        owned: almide_wasm::host_exports::export_param_owned(),
        params: almide_wasm::host_exports::export_params_noted(),
        rets: almide_wasm::host_exports::export_rets(),
        imports: almide_wasm::host_exports::import_rets(),
    };
    let (js, dts) = match crate::cli::js_host::generate(&wasm_name, file, bytes, surface, &notes) {
        Ok(g) => g,
        Err(message) => {
            let _ = std::fs::remove_file(output);
            err(&message);
            std::process::exit(1);
        }
    };
    for (path, text) in [(&js_path, &js), (&dts_path, &dts)] {
        if let Err(e) = std::fs::write(path, text) {
            err(&format!("Failed to write {}: {}", path, e));
            std::process::exit(1);
        }
    }
    format!(" + {js_path} + {dts_path}")
}

/// The `--host` switch, validated: `js` or nothing; never with `--component`.
fn js_host_requested(host: Option<&str>, component: bool) -> bool {
    let js_host = match host {
        None => false,
        Some("js") => true,
        Some(other) => {
            err(&format!("error: `--host` accepts only `js` (got `{other}`)"));
            std::process::exit(2);
        }
    };
    if js_host && component {
        err("error: --host js writes a core-module host; it does not apply to --component");
        std::process::exit(2);
    }
    js_host
}

/// The `--target wasm` flags of `almide build`, as `cmd_build` hands them on.
pub(super) struct WasmBuild<'a> {
    pub file: &'a str,
    pub output: Option<&'a str>,
    pub allow_unverified: bool,
    pub verified: bool,
    pub wasm_opt: bool,
    pub component: bool,
    pub host: Option<&'a str>,
}

/// Direct WASM emit: parse → check → lower → optimize → monomorphize → emit WASM binary.
pub(super) fn cmd_build_wasm_direct(req: &WasmBuild) {
    let file = req.file;
    let default_output = default_wasm_output(file);
    let output = req.output.unwrap_or(&default_output);
    // `--host js` (#2265): the compiler writes the JS host next to the
    // module. The module exports its allocator + release under the guard,
    // and the emitter notes which exported params the callee owns.
    let js_host = js_host_requested(req.host, req.component);
    let _js_host = js_host.then(almide_wasm::host_exports::JsHostGuard::set);

    // The whole parse→check→lower→emit pipeline lives in `compile_to_wasm_bytes`
    // so `almide run --target wasm` produces the byte-identical module this
    // command writes — the cross-target equivalence guarantee depends on both
    // entry points sharing one code path. Any compile diagnostic was already
    // printed there; we just propagate the exit.
    // #4011 (row 3 of the security table): the build records its certificate
    // as it emits and the linked verifier judges it before anything is
    // written (verify.rs `gate_build`; #4836: on every build, not only when a
    // verifier binary happens to be installed).
    almide_wasm::witness::start_collecting();
    let (emitted, host_ops, surface, outside_guarantee) = match compile_to_wasm_bytes_surfaced(file, req.allow_unverified, req.verified, true, false) {
        Ok(b) => b,
        Err(()) => std::process::exit(1),
    };
    let (proc_op, wasmhost_op) = refuse_unpackageable(file, &host_ops, req.component, js_host);
    let shape = WasmPackage::decide(&host_ops, req.component);
    let (bytes, fmap) = shape.package(file, &emitted, &host_ops);
    super::phase_lap("package");
    // A component is not the core module the certificate describes
    // (`almide verify` refuses it the same way): the core module it
    // packages is judged before it is packaged (#4836).
    let (shipped, fmap): (&[u8], Option<&[Option<u32>]>) = if shape.component { (&emitted, None) } else { (&bytes, fmap.as_deref()) };
    let incomplete = match super::verify::gate_build(file, &emitted, shipped, fmap, &[]) {
        Ok(note) => note,
        Err(e) => {
            err(&format!("{}\n  {output} was not written", super::verify::refusal(file, &e)));
            std::process::exit(1);
        }
    };
    if let Some(warning) = &incomplete {
        err(warning);
    }

    super::phase_lap("certify");
    if let Err(e) = std::fs::write(output, &bytes) {
        err(&format!("Failed to write {}: {}", output, e));
        std::process::exit(1);
    }
    super::phase_lap("write");
    // The artifact needs a host that grants the subprocess capability: say
    // so at build time, since a stock runtime will refuse it at load.
    if shape.p3_default && almide_wasm::host_ops::names_socket_op(&host_ops) {
        err(&almide_wasm_run::component_availability::sockets_grant_note(output));
    }
    if shape.p3_default && almide_wasm::host_ops::names_http_client_op(&host_ops) {
        err(&almide_wasm_run::component_availability::http_grant_note(output));
    }
    if proc_op.is_some() {
        err(&format!(
            "note: {output} imports almide:process/spawn (process.*, ADR-0025): a stock WASI runtime refuses it at load; \
             it runs on a host that implements that import — `almide run {file} --target wasm` is one"
        ));
    }
    if wasmhost_op.is_some() {
        err(&format!(
            "note: {output} imports almide:wasmhost/run (wasmhost.*, ADR-0043): a stock WASI runtime refuses it at load; \
             it runs on a host that implements that import — `almide run {file} --target wasm` is one"
        ));
    }
    // The JS host is derived from the bytes that SHIP (#2276): after the
    // optional `wasm-opt` rewrite below, never from the pre-opt module.
    let host_from_shipped = |shipped: &[u8]| if js_host { write_js_host(output, file, shipped, &surface) } else { String::new() };
    // C-462: a pass under --allow-incomplete-verification is recorded on
    // the Built line, not only in the warning above it.
    let mut note = super::build::guarantee_note(&outside_guarantee);
    if incomplete.is_some() {
        note.push_str(&format!(" — certificate INCOMPLETE, passed under {}", almide::certificate_gate::ALLOW_INCOMPLETE_FLAG));
    }
    report_built(output, &bytes, shape.leg(), req.wasm_opt, host_from_shipped, &note);
}

/// The artifact that ships and, for a core module, where each defined body of
/// the rendered module ships in it (`to_wasi_mapped`'s map; `None` for a
/// component).
pub(super) type ShippedCore = (Vec<u8>, Option<Vec<Option<u32>>>);

/// The core module a plain `almide build --target wasm` writes for this
/// render (no `--component`), or — when the program ships as a component
/// (an `http.serve` export) — the leg it ships on, as the refusal. `almide
/// verify` pins the certificate to exactly these bytes.
pub(super) fn shipped_core_module(file: &str, bytes: &[u8], host_ops: &[i32]) -> Result<ShippedCore, &'static str> {
    let shape = WasmPackage::decide(host_ops, false);
    if shape.component {
        return Err(shape.leg());
    }
    Ok(shape.package(file, bytes, host_ops))
}

/// The file `almide build <file> --target wasm` writes without `-o`.
pub(super) fn default_wasm_output(file: &str) -> String {
    format!("{}.wasm", file.strip_suffix(".almd").unwrap_or("a.out"))
}

/// Refuse the two host-op shapes no requested packaging can carry, before
/// anything is written; returns the subprocess op and the `wasmhost` op the
/// module imports, if any.
///
/// #2589 (ADR-0025): the subprocess family rides the private
/// `almide:process/spawn` import, which the p1 core module carries and no
/// component world declares — refuse the component build by name rather
/// than let a transform fail on an import it cannot place. `wasmhost`
/// (ADR-0043) rides `almide:wasmhost/run` the same way.
fn refuse_unpackageable(file: &str, host_ops: &[i32], component: bool, js_host: bool) -> (Option<i32>, Option<i32>) {
    let proc_op = host_ops.iter().copied().find(|op| almide_wasm_run::wasi::is_proc_op(*op));
    if component && let Some(op) = proc_op {
        err(&format!(
            "error[E081]: process.* (host op {op}) needs the private almide:process/spawn capability, which no component world declares (ADR-0025)\n  \
             hint: build the core module (drop --component) for a host that implements almide:process/spawn, or run it with `almide run {file} --target wasm`"
        ));
        std::process::exit(1);
    }
    let wasmhost_op = host_ops.iter().copied().find(|op| almide_wasm_run::wasi::is_wasmhost_op(*op));
    if component && let Some(op) = wasmhost_op {
        err(&format!(
            "error[E081]: wasmhost.* (host op {op}) needs the private almide:wasmhost/run capability, which no component world declares (ADR-0043)\n  \
             hint: build the core module (drop --component) for a host that implements almide:wasmhost/run, or run it with `almide run {file} --target wasm`"
        ));
        std::process::exit(1);
    }
    if serves_http(host_ops) && js_host {
        err("error[E081]: `http.serve` builds as a wasi:http/handler@0.3.0 component, which --host js does not write");
        std::process::exit(1);
    }
    (proc_op, wasmhost_op)
}

/// #2659 (C-375): a program that reaches `http.serve` (its main
/// serve-shaped — checked in `compile_to_wasm_bytes_surfaced`) builds as
/// the stock serve export, a `wasi:http/handler@0.3.0` component, with or
/// without `--component`.
fn serves_http(host_ops: &[i32]) -> bool {
    host_ops.iter().any(|op| (70..=72).contains(op))
}

/// Which artifact a build ships. The module imports `almide.*` (the embedded
/// host's surface); a BUILD artifact must run on stock runtimes, so it ships in
/// one of the forms below.
struct WasmPackage {
    component: bool,
    serve_export: bool,
    /// The op set names a socket op (tcp, udp, name lookup) or an http
    /// client op: WASI preview 1 has neither, so the default build is the
    /// WASI 0.3 component (`component_availability::needs_component`, the
    /// net/tcp design step 4 and ADR-0023 §4.3).
    p3_default: bool,
    direct_p2: bool,
    direct_p3: bool,
}

impl WasmPackage {
    /// The packaging the op set and the flags call for. A direct p2/p3
    /// component whose op set its shim cannot serve ends the run (E081).
    ///
    /// `--component` (#1628 stage 1): the DIRECT p2 path — canonical-ABI
    /// imports straight off the almide.* module, no preview1 adapter (~25 KB
    /// lighter, and the only shape the stage-2 fan/async lowering can build
    /// on). `ALMIDE_COMPONENT_ADAPTER=1` is the switch back to the stage-0
    /// adapter wrap over the `to_wasi` module (#2752 keeps it: the adapter
    /// route is also what an fs program takes below).
    fn decide(host_ops: &[i32], component: bool) -> Self {
        let serve_export = serves_http(host_ops);
        let p3_default = !serve_export && almide_wasm_run::component_availability::needs_component(host_ops);
        let component = component || serve_export || p3_default;
        let direct_p2 = component && !serve_export && (p3_default || !almide_base::env::flag("ALMIDE_COMPONENT_ADAPTER"));
        // `ALMIDE_COMPONENT_P3=1` (#1628 stage 2, experimental): the WASI 0.3
        // component — stdio over component-model streams on the async
        // canonical ABI. Needs a p3-capable runtime (wasmtime 46+); stays an
        // env opt-in until the fan lowering lands on the same plumbing and
        // the corpus gates cover it.
        // A socket or http client program is the p3 component without the switch.
        let direct_p3 = direct_p2 && (p3_default || almide_base::env::flag("ALMIDE_COMPONENT_P3"));
        let direct_p2 = direct_p2 && !fs_via_adapter(host_ops, direct_p2, direct_p3);
        if direct_p2
            && let Err(message) = almide_wasm_run::component_availability::check(host_ops, direct_p3)
        {
            err(&message);
            std::process::exit(1);
        }
        WasmPackage { component, serve_export, p3_default, direct_p2, direct_p3 }
    }

    /// Turn the renderer's `almide.*` module into the artifact that ships,
    /// with, for a core module, where each defined body of `bytes` ships in
    /// it (`to_wasi_mapped`'s map; `None` for a component).
    ///
    /// The artifact ends with the permissions the gate checked it against
    /// (ADR-0042), when the gate passed this entry.
    fn package(&self, file: &str, bytes: &[u8], host_ops: &[i32]) -> ShippedCore {
        let (shipped, fmap) = self.package_bare(file, bytes, host_ops);
        (super::permission_section::sealed(file, shipped), fmap)
    }

    fn package_bare(&self, file: &str, bytes: &[u8], host_ops: &[i32]) -> ShippedCore {
        use almide_wasm_run::{wasi, wasi_p2, wasi_p3};
        if self.serve_export {
            return (or_almide_bug(wasi_p3::to_p3_service(bytes, host_ops), "p3 serve export transform"), None);
        }
        if self.direct_p3 {
            return (or_almide_bug(wasi_p3::to_p3(bytes, host_ops), "p3 component transform"), None);
        }
        if self.direct_p2 {
            return (or_almide_bug(wasi_p2::to_p2(bytes), "p2 component transform"), None);
        }
        let wasi = or_almide_bug(wasi::to_wasi_mapped(bytes, host_ops), "WASI transform");
        let fmap = wasi.1.clone();
        let bytes = with_debug_lines(file, bytes, wasi);
        // Stage-0 adapter wrap: the WASI core module + the Cargo-pinned
        // preview1 adapter. Packaging, not a rewrite.
        if self.component {
            return (or_almide_bug(wrap_component(&bytes), "component encoding"), None);
        }
        (bytes, Some(fmap))
    }

    /// Name the LEG in the one line every build prints: "which renderer
    /// produced these bytes" was invisible by default (the line said
    /// v1-verified even for structural output), and that opacity cost real
    /// diagnosis time — a "wasm doesn't work" report cannot be split
    /// between legs without it.
    fn leg(&self) -> &'static str {
        match self.component {
            true if self.serve_export => "structural leg, WASI 0.3 wasi:http/handler export — serve it with `wasmtime serve`",
            false => "structural leg",
            true if self.direct_p3 => "structural leg, WASI 0.3 component (direct, async ABI)",
            true if self.direct_p2 => "structural leg, WASI 0.2 component (direct)",
            true => "structural leg, WASI 0.2 component (adapter)",
        }
    }
}

/// #2742: a WASI 0.2 component that reaches the p1 fs service keeps the
/// stage-0 adapter route whenever the p1 shim serves its whole op set.
/// Those programs used to reach that route through the incumbent (the
/// p1 op audit rerouted every fs op there); the fs service plus the
/// preview1 adapter now serve them from the structural module, so the
/// direct shim's E081 must not claim a program that built before. An op
/// set without an fs op keeps the direct shim's verdict (#2113).
fn fs_via_adapter(host_ops: &[i32], direct_p2: bool, direct_p3: bool) -> bool {
    use almide_wasm_run::wasi::{FS_SERVICE_OPS, P1_SERVED_OPS};
    direct_p2
        && !direct_p3
        && almide_wasm_run::component_availability::check(host_ops, false).is_err()
        && host_ops.iter().any(|op| FS_SERVICE_OPS.iter().any(|(o, _, _)| o == op))
        && host_ops.iter().all(|op| P1_SERVED_OPS.contains(op))
}

/// A packaging transform's result; its failure is a compiler defect, reported
/// as one, and ends the run.
fn or_almide_bug<T, E: std::fmt::Display>(result: Result<T, E>, what: &str) -> T {
    result.unwrap_or_else(|e| {
        err(&format!("error: {what} failed — this is an Almide bug: {e}"));
        std::process::exit(1);
    })
}

/// The `Built …` line, after the optional `--wasm-opt` rewrite.
///
/// The trust-spine ships the bytes ITS OWN rendering process produced —
/// reachability DCE and the name-section trim already ran inside that
/// pipeline (docs/wasm/WASM-OUTPUT.md). `wasm-opt` is a different kind of
/// thing: an EXTERNAL, unverified transform applied to the renderer's
/// finished output, so running it replaces bytes the trust-spine produced
/// with bytes a separate, un-certified tool rewrote. That is why it stays
/// an explicit, default-off opt-in (`--wasm-opt`) rather than automatic —
/// see the wasm-opt parity leg (`tests/wasm_runtime_opt_parity.rs::wasm_opt_parity_spec`) for the
/// differential-testing evidence backing this tier's own guarantee.
fn report_built(output: &str, bytes: &[u8], leg: &str, wasm_opt: bool, host_from_shipped: impl Fn(&[u8]) -> String, note: &str) {
    let pre_size = bytes.len();
    // The trust word belongs to what earned it: the structural leg is
    // trusted end to end with its certificate PENDING (#1696,
    // docs/contracts/proven-vs-trusted.md). `verified` on output no
    // certificate covers is how #2154's run-time trap shipped (#2184).
    let trust = "trusted, certificate pending";
    if !wasm_opt {
        let host_note = host_from_shipped(bytes);
        err(&format!(
            "Built {}{} ({} bytes, {}, {} — wasm-opt skipped; pass --wasm-opt for a smaller build rewritten outside the renderer){}",
            output, host_note, pre_size, leg, trust, note
        ));
        return;
    }
    match run_wasm_opt(output) {
        Ok(post_size) => {
            let shipped = std::fs::read(output).unwrap_or_else(|e| { err(&format!("Failed to read back {}: {}", output, e)); std::process::exit(1); });
            let host_note = host_from_shipped(&shipped);
            let pct = if pre_size > 0 { 100.0 * (pre_size - post_size) as f64 / pre_size as f64 } else { 0.0 };
            err(&format!(
                "Built {}{} ({} bytes → {} bytes, -{:.1}%, {}) — wasm-opt applied: these are NOT the renderer's own bytes{}",
                output, host_note, pre_size, post_size, pct, leg, note
            ));
        }
        Err(why) => {
            let host_note = host_from_shipped(bytes);
            err(&format!(
                "Built {}{} ({} bytes, {}, {}) — --wasm-opt requested but not applied: {}; shipped the renderer's own module unoptimized{}",
                output, host_note, pre_size, leg, trust, why, note
            ));
        }
    }
}

/// Wrap a WASI-preview1 core module into a WASI 0.2 component: the
/// wit-component encoder + the adapter the provider crate pins. The
/// spike evidence (issue #1628): hello-world and the stdin family run
/// byte-identically core vs component on wasmtime 47.
fn wrap_component(core: &[u8]) -> Result<Vec<u8>, String> {
    wit_component::ComponentEncoder::default()
        .module(core)
        .map_err(|e| format!("module: {e}"))?
        .adapter(
            "wasi_snapshot_preview1",
            wasi_preview1_component_adapter_provider::WASI_SNAPSHOT_PREVIEW1_COMMAND_ADAPTER,
        )
        .map_err(|e| format!("adapter: {e}"))?
        .encode()
        .map_err(|e| format!("encode: {e}"))
}

/// Run `wasm-opt -Oz` on the output file, in-place.
/// Returns the new file size on success.
fn run_wasm_opt(path: &str) -> Result<usize, String> {
    // `-Oz`, matching the flag's documented contract: `--wasm-opt` exists to
    // shrink the module (the published size tables are -Oz numbers), and the
    // implementation silently ran `-O3 --enable-simd` instead — a speed
    // profile with a feature the v1 renderer does not emit (no v128 in the
    // default output, #864/#916), so the documented numbers were not
    // reproducible through the flag.
    // --enable-nontrapping-float-to-int: float→int renders as
    // `i64.trunc_sat_f64_s` (the saturating truncate, lib_b.rs).
    // --enable-tail-call: mutual/self tail recursion renders `return_call`.
    // --enable-bulk-memory: the STRUCTURAL leg renders `memory.copy`
    // (#1616 — without the flag wasm-opt refuses the module, and the old
    // message blamed a missing install).
    // --enable-mutable-globals: the structural leg EXPORTS mutable
    // globals; newer binaryen accepts that by default but older releases
    // (CI's) validate the MVP restriction unless told otherwise — the
    // first CI run of the honest-refusal path caught exactly this.
    // --enable-simd: a module with a byte window copy carries the window
    // move's `v128.load` / `v128.store` (bytes_copy.rs, #5022).
    let out = std::process::Command::new("wasm-opt")
        .args([
            "-Oz",
            "--enable-nontrapping-float-to-int",
            "--enable-tail-call",
            "--enable-bulk-memory",
            "--enable-mutable-globals",
            "--enable-simd",
            path,
            "-o",
            path,
        ])
        .output()
        .map_err(|e| format!("wasm-opt is not installed ({})", e))?;
    if !out.status.success() {
        // The tool RAN and refused — a different failure class than a
        // missing install, and its stderr names the real cause (#1616:
        // "not installed" sent users to reinstall a tool they had).
        return Err(format!(
            "wasm-opt ran and refused (exit {:?}): {}",
            out.status.code(),
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    let meta = std::fs::metadata(path).map_err(|e| format!("stat {}: {}", path, e))?;
    Ok(meta.len() as usize)
}

#[cfg(test)]
mod tests {
    use super::WasmPackage;
    use almide_wasm::host_ops::{FAMILIES, HTTP_CLIENT_FAMILIES, SOCKET_FAMILIES};

    /// The families the default build routes to the WASI 0.3 component.
    fn routed(op: i32) -> bool {
        SOCKET_FAMILIES.iter().chain(HTTP_CLIENT_FAMILIES).any(|f| f.contains(&op))
    }

    /// The packaging `decide` chose before the component route (the 0.69 rule),
    /// for a build without `--component` and with no switch set.
    fn before(host_ops: &[i32]) -> (bool, bool, bool, bool) {
        let serve_export = super::serves_http(host_ops);
        (serve_export, serve_export, false, false)
    }

    fn shape(p: &WasmPackage) -> (bool, bool, bool, bool) {
        (p.component, p.serve_export, p.direct_p2, p.direct_p3)
    }

    /// Every op of every family outside the routed ones packages as it did
    /// before the component route, alone and beside an http.serve op: a
    /// program with no socket or http client op builds the artifact it built
    /// before.
    #[test]
    fn an_op_set_with_no_socket_or_http_client_op_packages_as_before() {
        let ops: Vec<i32> = FAMILIES.iter().flat_map(|(_, r)| r.clone()).filter(|op| !routed(*op)).collect();
        assert!(ops.len() > 50, "the family table shrank to {} unrouted ops", ops.len());
        for op in ops {
            for set in [vec![op], vec![op, 70]] {
                let p = WasmPackage::decide(&set, false);
                assert!(!p.p3_default, "{set:?} read as a component program");
                assert_eq!(shape(&p), before(&set), "{set:?} changed its packaging");
            }
        }
    }

    /// Every op the p3 shim serves of a socket or http client family makes
    /// the default build the WASI 0.3 component; beside http.serve it stays
    /// the serve export (whose own audit refuses it).
    #[test]
    fn a_socket_or_http_client_op_makes_the_default_build_the_p3_component() {
        let served: Vec<i32> = FAMILIES
            .iter()
            .flat_map(|(_, r)| r.clone())
            .filter(|op| routed(*op) && almide_wasm_run::component_availability::serves(*op, true))
            .collect();
        assert!(served.len() >= 16 + 14, "only {} routed ops are served", served.len());
        for op in served {
            let p = WasmPackage::decide(&[op, 30], false);
            assert!(p.p3_default && p.component && p.direct_p3 && !p.serve_export, "op {op}: {:?}", shape(&p));
            let s = WasmPackage::decide(&[op, 70], false);
            assert!(!s.p3_default && s.serve_export && !s.direct_p3, "op {op} beside serve: {:?}", shape(&s));
        }
    }
}
