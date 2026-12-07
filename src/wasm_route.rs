//! The wasm ROUTING decision as a library entry (#2554): ONE implementation
//! that both the CLI (`almide run/build/check --target wasm`,
//! src/cli/build.rs) and a library consumer (the playground) call, so the
//! rules never live in two places (the #2397 bug class).
//!
//! Since #2752 there is one leg: the structural emitter (`crates/almide-wasm`).
//! A program it declines is a WALL — a hard, named error ([`RouteError::Wall`],
//! E082 at the CLI) — never a silent hand-over to another renderer. The
//! incumbent WAT renderer this module used to fall back to is no longer
//! reachable from any route (#2739, #1696 step 5).
//!
//! The env probe switches (`ALMIDE_WASM_SKIP_STOCK_AUDIT` / `ALMIDE_COMPONENT_P3`
//! / `ALMIDE_VERIFIED_DEBUG`) are read by the CLI and arrive here as
//! [`RouteOptions`] fields; this module reads no environment, prints
//! nothing, and exits nowhere. Every refusal is a [`RouteError`] the caller
//! renders; the debug narration goes through the `trace` callback.
//!
//! Builds for `wasm32-unknown-unknown`: nothing here touches the embedded
//! host (`almide-wasm-run`, wasmtime). The stock-WASI form a browser runner
//! needs comes from [`RoutedWasm::stock_wasi`] (`almide_wasi::to_wasi`).

use crate::ir::IrProgram;

/// The stock-p1 audit (decision row `verify.wasm-e081-availability`): the
/// first emitted host op the preview-1 shim does not serve
/// (`almide_wasi::P1_SERVED_OPS`), which the build and check routes refuse
/// as a wall. It reads the ops the module EMITS, so a stdlib fn the
/// availability table has no row for is judged by what it does: an op no
/// stock runtime can answer is refused here whatever the table says. The
/// subprocess family is in the served set by design (host-capability,
/// ADR-0025: the artifact carries the private `almide:process/spawn` import
/// and builds with a note), as for a listed process fn.
pub fn stock_p1_unserved<'a>(host_ops: impl IntoIterator<Item = &'a i32>) -> Option<i32> {
    host_ops.into_iter().copied().find(|op| !almide_wasi::P1_SERVED_OPS.contains(op))
}
pub use crate::wasm_leg::ModuleSource;

/// The switches the route honours — the CLI fills them from the environment
/// ([`RouteOptions::from_env`]); a library consumer sets them explicitly.
#[derive(Clone, Copy, Debug, Default)]
pub struct RouteOptions {
    /// `almide build`'s LIBRARY form (#881): a main-less `pub fn` module is
    /// admitted, and the emitted host ops are audited against the stock-p1
    /// service set (an unserved op is a wall: the artifact would be refused
    /// by a stock runtime). `false` is the `run` form: `main` required,
    /// every host op served by the embedded host.
    pub library: bool,
    /// `ALMIDE_WASM_SKIP_STOCK_AUDIT=1`: skip the stock-p1 op audit — the probe
    /// switch measures the EMITTER frontier, not stock service.
    pub skip_stock_audit: bool,
    /// `ALMIDE_COMPONENT_P3=1`: the build ships through the p3 transform,
    /// whose shim carries the fs surface — the stock-p1 op audit is skipped.
    pub component_p3: bool,
    /// `ALMIDE_VERIFIED_DEBUG=1`: the route narration through `trace`.
    pub debug: bool,
    /// The stock serve export (#2659, C-375): `main` is serve-shaped and is
    /// rewritten into the per-request body the `wasi:http/handler@0.3.0`
    /// export calls ([`crate::serve_export::rewrite_main_for_export`]). Set
    /// by the BUILD route of a program that reaches `http.serve`.
    pub serve_export: bool,
}

impl RouteOptions {
    /// The CLI's reading of the probe switches — the ONE place the route's
    /// environment is read.
    pub fn from_env(library: bool) -> Self {
        RouteOptions {
            library,
            skip_stock_audit: almide_base::env::flag("ALMIDE_WASM_SKIP_STOCK_AUDIT"),
            component_p3: almide_base::env::flag("ALMIDE_COMPONENT_P3"),
            debug: almide_base::env::flag("ALMIDE_VERIFIED_DEBUG"),
            serve_export: false,
        }
    }
}

/// The program facts the route decides on — read from the IR, never from a
/// failure. The CLI reads them from the v0 IR its own gates already built;
/// [`route_wasm`] reads them from the structural front's IR when the caller
/// has none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RouteInputs {
    pub has_main: bool,
}

impl RouteInputs {
    /// The single rule for reading the routing facts off a lowered program.
    pub fn of_ir(ir: &IrProgram) -> Self {
        RouteInputs { has_main: ir.functions.iter().any(|f| f.name.as_str() == "main") }
    }

    /// The fallback when the structural front could not lower the program
    /// (a parse, resolve or type failure): `main` is read off the
    /// declarations.
    fn of_ast(program: &crate::ast::Program) -> Self {
        let has_main = program
            .decls
            .iter()
            .any(|d| matches!(d, crate::ast::Decl::Fn { name, .. } if name.as_str() == "main"));
        RouteInputs { has_main }
    }
}

/// A routed module: the structural leg's bytes, importing `almide.*` (the
/// embedded host's surface).
#[derive(Clone, Debug)]
pub struct RoutedWasm {
    pub bytes: Vec<u8>,
    /// The emitted host-op set: what `to_wasi` shims and what the p2/p3
    /// transforms audit.
    pub host_ops: Vec<i32>,
}

impl RoutedWasm {
    /// The module in the form a STOCK WASI preview-1 runtime (wasmtime,
    /// wasmer, a browser p1 shim) loads: the bytes through the `to_wasi`
    /// transform.
    pub fn stock_wasi(&self) -> Result<Vec<u8>, String> {
        almide_wasi::to_wasi(&self.bytes, &self.host_ops).map_err(|e| e.to_string())
    }
}

/// Why the route produced no module.
#[derive(Clone, Debug)]
pub enum RouteError {
    /// The entry program did not parse or resolve.
    Front(String),
    /// The `run` form on a program without `main`: there is nothing to run.
    /// (The library form, `almide build`, admits a main-less module.)
    NoMain,
    /// The structural leg declined the program (`why`, a census key without
    /// a location — `almide_wasm::decline_site` carries the site). There is
    /// no second leg: this is the wasm verdict (E082 at the CLI).
    Wall { why: String },
    /// E083 (#1996): a compiler ownership defect on the structural leg.
    OwnershipLowering(almide_wasm::OwnDefect),
}

/// Route one program through the structural leg. `inputs` are the routing
/// facts the caller already knows (the CLI's v0 IR); `None` reads them off
/// the structural front's own lowering. `trace` receives the debug
/// narration lines (the CLI prints them to stderr under
/// `ALMIDE_VERIFIED_DEBUG`), in order.
pub fn route_wasm(
    file: &str,
    source_text: &str,
    modules: ModuleSource<'_>,
    inputs: Option<RouteInputs>,
    opts: RouteOptions,
    trace: &mut dyn FnMut(&str),
) -> Result<RoutedWasm, RouteError> {
    let mut program = crate::wasm_leg::parse_entry(file, source_text).map_err(RouteError::Front)?;
    if opts.serve_export {
        crate::serve_export::rewrite_main_for_export(&mut program).map_err(|why| RouteError::Wall { why })?;
    }
    let resolved = crate::wasm_leg::resolve_modules(file, &program, modules).map_err(RouteError::Front)?;
    // #1315: a debug build's line table names each module's own file.
    for (name, (path, _)) in &resolved.sources {
        almide_wasm::debug_lines::note_unit_file(name, path);
    }
    let ast_inputs = RouteInputs::of_ast(&program);
    let generic_export = generic_wasm_export(&program, &resolved);
    let lowered = crate::wasm_leg::lower_resolved(file, source_text, program, resolved, None);
    let RouteInputs { has_main } = match (inputs, &lowered) {
        (Some(i), _) => i,
        (None, Ok(ir)) => RouteInputs::of_ir(ir),
        (None, Err(_)) => ast_inputs,
    };
    let library = opts.library;
    // `almide run --target wasm` on a main-less file: nothing to run, and
    // no leg is needed to say so (#2752).
    if !has_main && !library {
        return Err(RouteError::NoMain);
    }
    let wall = |why: String, trace: &mut dyn FnMut(&str)| -> RouteError {
        if opts.debug {
            trace(&format!("[almide] structural leg declined ({why})"));
        }
        RouteError::Wall { why }
    };
    let ir = match &lowered {
        Ok(ir) => ir,
        Err(e) => return Err(wall(format!("front: {e}"), trace)),
    };
    if let Some(why) = generic_export {
        return Err(wall(why, trace));
    }
    let emitted = if has_main || !library {
        almide_wasm::emit_program_with_ops(ir)
    } else {
        almide_wasm::emit_library_with_ops(ir)
    };
    let (bytes, host_ops) = match emitted {
        Ok(x) => x,
        Err(almide_wasm::EmitError::Unsupported(reason)) => return Err(wall(reason, trace)),
        Err(almide_wasm::EmitError::OwnershipLowering(d)) => return Err(RouteError::OwnershipLowering(d)),
    };
    // Emit-time validation: never ship bytes wasmtime would refuse at load.
    if let Err(e) = wasmparser::validate(&bytes) {
        return Err(wall(format!("validation: {}", e.message()), trace));
    }
    // BUILD artifacts run on stock runtimes through to_wasi: an emitted host
    // op the p1 shim cannot serve would be a RUNTIME refusal there (the
    // env.set lesson) — refuse at build time. Not under skip_stock_audit (the
    // switch probes the emitter frontier, not stock service), and not under
    // component_p3 (the p3 transform's shim carries the fs surface the p1 set
    // does not; an op it cannot map still fails loudly there).
    // Nor under serve_export: the artifact is the p3 service component, and
    // the CLI audits its op set against that shim (`check_service`). Nor for
    // an op set that names a socket or http client op: it ships as the WASI
    // 0.3 component (preview 1 has neither; the net/tcp design step 4,
    // ADR-0023 §4.3): its op set is
    // audited against that shim instead, so `check --target wasm` refuses
    // what the build refuses.
    let sockets = almide_wasm::host_ops::names_component_op(&host_ops);
    if library
        && !opts.skip_stock_audit
        && !opts.component_p3
        && !opts.serve_export
        && !sockets
        && let Some(op) = stock_p1_unserved(&host_ops)
    {
        return Err(wall(
            format!("host op {op} has no stock-WASI service (the embedded host — `almide run --target wasm` — serves it)"),
            trace,
        ));
    }
    #[cfg(feature = "embedded-host")]
    if library
        && !opts.skip_stock_audit
        && !opts.serve_export
        && sockets
        && let Some(op) = host_ops.iter().find(|op| !almide_wasm_run::component_availability::serves(**op, true))
    {
        return Err(wall(
            format!(
                "host op {op} has no service in the WASI 0.3 component this program builds as \
                 (the embedded host — `almide run --target wasm` — serves it)"
            ),
            trace,
        ));
    }
    if opts.debug {
        trace(&format!("[almide] structural leg emitted the module ({} bytes)", bytes.len()));
    }
    Ok(RoutedWasm { bytes, host_ops: host_ops.iter().copied().collect() })
}

/// #3285: `@export(wasm, "sym")` on a generic fn, in the entry file or any
/// linked module. A wasm export is one function with one signature; a
/// generic fn has none until it is instantiated, and its instances are not
/// the declaration the host was promised. The emitter used to skip it, so
/// the artifact shipped without the export — refused here instead (E082),
/// read off the source so monomorphization cannot hide the generic.
fn generic_wasm_export(program: &crate::ast::Program, resolved: &crate::resolve::ResolvedModules) -> Option<String> {
    let entry = std::iter::once((None, program));
    let modules = resolved.modules.iter().map(|(name, prog, _, _)| (Some(name.as_str()), prog));
    entry.chain(modules).find_map(|(module, prog)| {
        prog.decls.iter().find_map(|d| match d {
            crate::ast::Decl::Fn { name, generics: Some(g), export_attrs, .. } if !g.is_empty() => {
                let attr = export_attrs.iter().find(|a| a.target.as_str() == "wasm")?;
                let fn_name = module.map_or_else(|| name.to_string(), |m| format!("{m}.{name}"));
                Some(format!(
                    "exported function `{fn_name}` is generic: a wasm export needs a concrete signature — \
                     write a non-generic fn for `@export(wasm, \"{}\")` that calls `{name}` at the types the host passes",
                    attr.symbol
                ))
            }
            _ => None,
        })
    })
}

/// The library form: [`route_wasm`] with the routing facts read off the
/// program itself and no narration — what a consumer without the CLI's v0
/// front (the playground) calls.
pub fn render_wasm_routed(
    file: &str,
    source_text: &str,
    modules: ModuleSource<'_>,
    opts: RouteOptions,
) -> Result<RoutedWasm, RouteError> {
    route_wasm(file, source_text, modules, None, opts, &mut |_| {})
}

/// The TEST lane's module (#2179): a file that declares tests lowers with the
/// shared `__test_runner` synthesis (`lower_to_ir_tests_with_deps`), a
/// main-only file as its program, through the same structural leg, emitted
/// and validated. `gate` judges the lowered program before emission (the
/// CLI's `[permissions]` refusal). `almide test --target wasm` renders
/// through here, and so does the stdlib-test leg of proofs/structural-wall.sh
/// (crates/almide-wasm/examples/emit_structural_bundle.rs `--tests`): the
/// module the wall judges is the module the test lane runs. A refusal names
/// its stage (`lower`, `permissions`, `emit`, `validate`).
pub fn route_wasm_tests(
    file: &str,
    source_text: &str,
    dep_paths: &[(crate::project::PkgId, std::path::PathBuf)],
    run_filter: Option<&str>,
    tests: bool,
    gate: &dyn Fn(&IrProgram) -> Result<(), String>,
) -> Result<RoutedWasm, (&'static str, String)> {
    let refused = std::cell::Cell::new(false);
    let judged = |ir: &IrProgram| gate(ir).inspect_err(|_| refused.set(true));
    let lowered = if tests {
        crate::wasm_leg::lower_to_ir_tests_with_deps(file, source_text, dep_paths, run_filter, &judged)
    } else {
        crate::wasm_leg::lower_to_ir_with_deps(file, source_text, dep_paths)
    };
    let ir = lowered.map_err(|e| (if refused.get() { "permissions" } else { "lower" }, e))?;
    if !tests {
        gate(&ir).map_err(|e| ("permissions", e))?;
    }
    let (bytes, host_ops) = almide_wasm::emit_program_with_ops(&ir).map_err(|e| ("emit", format!("{e:?}")))?;
    wasmparser::validate(&bytes).map_err(|e| ("validate", e.to_string()))?;
    Ok(RoutedWasm { bytes, host_ops: host_ops.iter().copied().collect() })
}
