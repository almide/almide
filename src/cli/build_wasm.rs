use crate::err;
use super::wasm_compile::compile_to_wasm_bytes_surfaced;
use super::wasm_debug::with_debug_lines;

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

pub(super) struct WasmBuild<'a> {
    pub file: &'a str,
    pub output: Option<&'a str>,
    pub allow_unverified: bool,
    pub verified: bool,
    pub wasm_opt: bool,
    pub component: bool,
    pub host: Option<&'a str>,
}

pub(super) fn cmd_build_wasm_direct(req: &WasmBuild) {
    let file = req.file;
    let default_output = default_wasm_output(file);
    let output = req.output.unwrap_or(&default_output);
    let js_host = js_host_requested(req.host, req.component);
    let _js_host = js_host.then(almide_wasm::host_exports::JsHostGuard::set);

    almide_wasm::witness::start_collecting();
    let (emitted, host_ops, surface, outside_guarantee) = match compile_to_wasm_bytes_surfaced(file, req.allow_unverified, req.verified, true, false) {
        Ok(b) => b,
        Err(()) => std::process::exit(1),
    };
    let proc_op = refuse_unpackageable(file, &host_ops, req.component, js_host);
    let shape = WasmPackage::decide(&host_ops, req.component);
    let (bytes, fmap) = shape.package(file, &emitted, &host_ops);
    super::phase_lap("package");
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
    let host_from_shipped = |shipped: &[u8]| if js_host { write_js_host(output, file, shipped, &surface) } else { String::new() };
    let mut note = super::build::guarantee_note(&outside_guarantee);
    if incomplete.is_some() {
        note.push_str(&format!(" — certificate INCOMPLETE, passed under {}", almide::certificate_gate::ALLOW_INCOMPLETE_FLAG));
    }
    report_built(output, &bytes, shape.leg(), req.wasm_opt, host_from_shipped, &note);
}

pub(super) type ShippedCore = (Vec<u8>, Option<Vec<Option<u32>>>);

pub(super) fn shipped_core_module(file: &str, bytes: &[u8], host_ops: &[i32]) -> Result<ShippedCore, &'static str> {
    let shape = WasmPackage::decide(host_ops, false);
    if shape.component {
        return Err(shape.leg());
    }
    Ok(shape.package(file, bytes, host_ops))
}

pub(super) fn default_wasm_output(file: &str) -> String {
    format!("{}.wasm", file.strip_suffix(".almd").unwrap_or("a.out"))
}

fn refuse_unpackageable(file: &str, host_ops: &[i32], component: bool, js_host: bool) -> Option<i32> {
    let proc_op = host_ops.iter().copied().find(|op| almide_wasm_run::wasi::is_proc_op(*op));
    if component && let Some(op) = proc_op {
        err(&format!(
            "error[E081]: process.* (host op {op}) needs the private almide:process/spawn capability, which no component world declares (ADR-0025)\n  \
             hint: build the core module (drop --component) for a host that implements almide:process/spawn, or run it with `almide run {file} --target wasm`"
        ));
        std::process::exit(1);
    }
    if serves_http(host_ops) && js_host {
        err("error[E081]: `http.serve` builds as a wasi:http/handler@0.3.0 component, which --host js does not write");
        std::process::exit(1);
    }
    proc_op
}

fn serves_http(host_ops: &[i32]) -> bool {
    host_ops.iter().any(|op| (70..=72).contains(op))
}

struct WasmPackage {
    component: bool,
    serve_export: bool,
    p3_default: bool,
    direct_p2: bool,
    direct_p3: bool,
}

impl WasmPackage {
    fn decide(host_ops: &[i32], component: bool) -> Self {
        let serve_export = serves_http(host_ops);
        let p3_default = !serve_export && almide_wasm_run::component_availability::needs_component(host_ops);
        let component = component || serve_export || p3_default;
        let direct_p2 = component && !serve_export && (p3_default || !almide_base::env::flag("ALMIDE_COMPONENT_ADAPTER"));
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
        if self.component {
            return (or_almide_bug(wrap_component(&bytes), "component encoding"), None);
        }
        (bytes, Some(fmap))
    }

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

fn fs_via_adapter(host_ops: &[i32], direct_p2: bool, direct_p3: bool) -> bool {
    use almide_wasm_run::wasi::{FS_SERVICE_OPS, P1_SERVED_OPS};
    direct_p2
        && !direct_p3
        && almide_wasm_run::component_availability::check(host_ops, false).is_err()
        && host_ops.iter().any(|op| FS_SERVICE_OPS.iter().any(|(o, _, _)| o == op))
        && host_ops.iter().all(|op| P1_SERVED_OPS.contains(op))
}

fn or_almide_bug<T, E: std::fmt::Display>(result: Result<T, E>, what: &str) -> T {
    result.unwrap_or_else(|e| {
        err(&format!("error: {what} failed — this is an Almide bug: {e}"));
        std::process::exit(1);
    })
}

fn report_built(output: &str, bytes: &[u8], leg: &str, wasm_opt: bool, host_from_shipped: impl Fn(&[u8]) -> String, note: &str) {
    let pre_size = bytes.len();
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

fn run_wasm_opt(path: &str) -> Result<usize, String> {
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

    fn routed(op: i32) -> bool {
        SOCKET_FAMILIES.iter().chain(HTTP_CLIENT_FAMILIES).any(|f| f.contains(&op))
    }

    fn before(host_ops: &[i32]) -> (bool, bool, bool, bool) {
        let serve_export = super::serves_http(host_ops);
        (serve_export, serve_export, false, false)
    }

    fn shape(p: &WasmPackage) -> (bool, bool, bool, bool) {
        (p.component, p.serve_export, p.direct_p2, p.direct_p3)
    }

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
