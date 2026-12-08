//! v1 execution pipeline: a real `.almd` **source** program → a COMPLETE wasm module (WAT text)
//! via the v1 MIR renderer — the library form of the `render_program` example's `main()`, so the
//! `almide` CLI can drive the v1 path (opt-in `--verified` codegen) with a v0 fallback.
//!
//! The ONLY caller-supplied input beyond the source is `self_modules` — the resolved cross-module
//! `import self.<submodule>` siblings (the caller runs the canonical driver discovery, which uses
//! the `almide` crate and therefore cannot live in this library). Everything downstream of that
//! resolution lives here.
//!
//! Totality: every failure path returns `Err(LowerError::Unsupported(..))` (a clean WALL), NEVER a
//! process abort — so a caller can fall back to v0 codegen when v1 declines.

use crate::lower::LowerError;
use crate::MirProgram;
use almide_frontend::canonicalize;
use almide_frontend::check::Checker;
use almide_frontend::lower::lower_program;
use almide_lang::lexer::Lexer;
use almide_lang::parser::Parser;
use std::collections::HashMap;

#[path = "pipeline_native_bundled.rs"]
mod native_bundled;

/// The mangled flat name a user-module function gets when resolved to a user `CallFn`
/// (`bindgen` + `get_str` → `almide_rt_bindgen_get_str`) — the v1 analogue of v0's
/// `ir_link_flatten` module-fn renaming, and the call-site target this resolution emits.
fn user_module_fn_name(module: &str, func: &str) -> String {
    format!(
        "almide_rt_{}_{}",
        almide_base::names::module_ident(module),
        func.replace('.', "_")
    )
}

/// Resolve a USER-package/-module call (`bindgen.get_str(…)` via `import self as bindgen`,
/// `self.classifier.classify(…)`) to a real user `CallFn`. WITHOUT this, the MIR lowering
/// sees `CallTarget::Module { module: "bindgen", … }` and walls it as an "effectful/impure
/// stdlib Module call" — but `bindgen` is a USER module whose function is right here in
/// `ir.modules` (thanks to the sibling-link). This rewrites the CALL TARGET only (no IR-level
/// flatten — that would collide the per-module VarId regions; the sibling DEFINITIONS are
/// lowered separately to MIR with the same mangled name):
///   • a `CallTarget::Module { m, f }` where `m` is a user module that defines `f` becomes
///     `CallTarget::Named { name: "almide_rt_<m>_<f>" }` — an ORDINARY user call.
/// SOUNDNESS (caps): the resolved name carries NO dot, so the transitive caps gate treats it
/// as a user call (analyzed via the in-profile map / tainted if unknown), NOT as a pure
/// dotted stdlib call (`is_known_free`). A self-pkg call to an EFFECTFUL user fn therefore
/// surfaces its capability transitively, exactly like any direct user call. A STDLIB module
/// (`string`, bundled `json`, …) is NOT rewritten. No-op when there are no linked user modules.

/// A function with a real Almide body and no host boundary — linkable as an
/// ordinary sibling fn.
fn is_pure_almide_fn(f: &almide_ir::IrFunction) -> bool {
    f.extern_attrs.is_empty()
        && !f.attrs.iter().any(|a| {
            matches!(
                a.name.as_str(),
                "intrinsic" | "inline_rust" | "wasm_intrinsic"
            )
        })
        && !matches!(f.body.kind, almide_ir::IrExprKind::Hole)
}

/// Every `module.fn` the self-host registry already serves. A bundled module's
/// own Almide body must NOT shadow a registered self-host: the registry entry is
/// the proven, rc-audited implementation the renderer links.
fn registry_served_names() -> &'static std::collections::HashSet<&'static str> {
    use std::sync::OnceLock;
    static NAMES: OnceLock<std::collections::HashSet<&'static str>> = OnceLock::new();
    NAMES.get_or_init(|| {
        crate::mir_ops::self_host_runtime()
            .iter()
            .flat_map(|(_, pairs)| pairs.iter().map(|(_, call_name)| *call_name))
            .collect()
    })
}

/// The function names of `m` that resolve like ordinary user siblings.
///
/// A wholly-pure module contributes all of them ([`is_linkable_module`]). An
/// INTRINSIC-BEARING bundled module (`list`, `string`, …) contributes its
/// pure-Almide extensions only — `list.split_at`/`iterate`/`bundled_probe` have
/// real Almide bodies and no registry entry, so before this they resolved to
/// nothing and walled as "unlinked stdlib call" even though their source ships
/// in the binary. Its intrinsic-backed fns keep registry-backed dispatch.
pub fn linkable_module_fns(m: &almide_ir::IrModule) -> std::collections::HashSet<String> {
    let all = |m: &almide_ir::IrModule| {
        m.functions
            .iter()
            .map(|f| f.name.as_str().to_string())
            .collect()
    };
    let n = m.name.as_str();
    if !almide_lang::stdlib_info::is_any_stdlib(n) {
        return all(m);
    }
    if !almide_lang::stdlib_info::is_bundled_module(n) {
        return std::collections::HashSet::new();
    }
    if m.functions.iter().all(is_pure_almide_fn) {
        return all(m);
    }
    let served = registry_served_names();
    m.functions
        .iter()
        .filter(|f| is_pure_almide_fn(f))
        .map(|f| f.name.as_str().to_string())
        .filter(|f| !served.contains(format!("{n}.{f}").as_str()))
        .collect()
}

/// The package a resolved sibling module belongs to, if it is a DEPENDENCY's
/// submodule.
///
/// The MIR pipeline re-runs the frontend from source, so it has to re-derive
/// what the CLI driver knows from the resolver: a dependency's modules are
/// registered under package-qualified names (`ceangal.render`), and inside such
/// a module `import self.layout` must resolve against the PACKAGE, not against
/// the module itself. Without that, `resolve_import_canonical` built the fqn
/// `ceangal.render.layout`, found it unregistered, fell back to the bare leaf
/// `layout`, and the sibling call's signature was never found — the call typed
/// `Unknown` and the function walled with "Unknown type reached MIR lowering",
/// which the consumer then saw as an unlinked
/// `almide_rt_ceangal_render_render_at` (#904). The package's OWN build never
/// hit this: standalone, its modules are named bare, so the leaf fallback
/// happened to be right.
///
/// A `self` module (the project's own `src/*.almd`) keeps its leaf-name
/// registration and needs no package scope.
fn dependency_package_of(name: &str, is_self: bool) -> Option<&str> {
    if is_self {
        return None;
    }
    name.split_once('.').map(|(pkg, _)| pkg)
}

fn resolve_user_module_calls(ir: &mut almide_ir::IrProgram) {
    resolve_user_module_calls_impl(ir, false)
}

/// The post-link ROUND 2 (#1557 leg 2): mono (inside link_ir) mints bare
/// Named calls to sibling convention impls that round 1 could not see —
/// mangle them so the link set carries them. Scoped to STRICTLY-USER modules:
/// after link_ir the bundled stdlib self-hosts sit in `ir.modules` too, and
/// an unrestricted second pass rewrote `list.*`-style Module calls into
/// mangled Named ones, bypassing the name-table routing (`tracked_calls`) —
/// the rc-placement snapshot caught the changed link set
/// (`list.drop_hshare` newly pulled in on a single-file fixture).
fn resolve_user_module_calls_round2(ir: &mut almide_ir::IrProgram) {
    resolve_user_module_calls_impl(ir, true)
}

fn resolve_user_module_calls_impl(ir: &mut almide_ir::IrProgram, user_only: bool) {
    use almide_ir::{walk_expr_mut, CallTarget, IrExprKind, IrMutVisitor};
    use almide_lang::intern::sym;
    let user_mods: std::collections::HashMap<String, std::collections::HashSet<String>> = ir
        .modules
        .iter()
        .filter(|m| !user_only || !almide_lang::stdlib_info::is_any_stdlib(m.name.as_str()))
        .map(|m| (m.name.as_str().to_string(), linkable_module_fns(m)))
        .filter(|(_, fns)| !fns.is_empty())
        .collect();
    if user_mods.is_empty() {
        return; // single-file / stdlib-only — strict no-op.
    }
    struct Rw<'a> {
        user_mods: &'a std::collections::HashMap<String, std::collections::HashSet<String>>,
        root_fns: std::collections::HashSet<String>,
        /// The module whose body is being rewritten, if any. A dependency's
        /// modules are registered under their PACKAGE-QUALIFIED names
        /// (`ceangal.layout`), but a call BETWEEN them still names the sibling
        /// the way that package's own source does — bare `layout.layout`. With
        /// no enclosing scope the bare name matched no user module, the call
        /// stayed a `CallTarget::Module`, and the MIR walled it as an
        /// "effectful/impure stdlib Module call layout.layout" (#904).
        enclosing: Option<String>,
        /// Each minted call symbol with the module fn it names
        /// (`CodegenAnnotations::minted_call_symbols`): the fan pass asks
        /// that fn's declaration, never the symbol's spelling (#4893).
        minted: Vec<(almide_base::intern::Sym, (almide_base::intern::Sym, almide_base::intern::Sym))>,
    }
    impl Rw<'_> {
        fn mint(&mut self, module: &str, f: &str) -> almide_base::intern::Sym {
            let name = sym(&user_module_fn_name(module, f));
            self.minted.push((name, (sym(module), sym(f))));
            name
        }
        /// The user module a call's `module` segment refers to: an exact match,
        /// or — inside a package — the sibling under the enclosing module's own
        /// package prefix.
        fn resolve_module<'m>(&'m self, m: &'m str, f: &str) -> Option<&'m str> {
            if self.user_mods.get(m).is_some_and(|fs| fs.contains(f)) {
                return Some(m);
            }
            let prefix = self.enclosing.as_deref()?.rsplit_once('.')?.0;
            let qualified = format!("{prefix}.{m}");
            let (k, _) = self
                .user_mods
                .get_key_value(&qualified)
                .filter(|(_, fs)| fs.contains(f))?;
            Some(k.as_str())
        }
    }
    impl IrMutVisitor for Rw<'_> {
        fn visit_expr_mut(&mut self, e: &mut almide_ir::IrExpr) {
            walk_expr_mut(self, e);
            if let IrExprKind::Call { target, .. } = &mut e.kind {
                if let CallTarget::Module { module, func, .. } = target {
                    let (m, f) = (module.as_str(), func.as_str());
                    if let Some(owner) = self.resolve_module(m, f).map(str::to_string) {
                        let name = self.mint(&owner, f.to_string().as_str());
                        *target = CallTarget::Named { name };
                    }
                } else if let CallTarget::Named { name } = target {
                    // A module body's BARE call of a fn its own module defines is that fn, by
                    // definition (#3831): it takes the module fn's mangled def name whatever the
                    // root or another module spells the same way.
                    let f = name.as_str().to_string();
                    let f = f.as_str();
                    if let Some(own) = self
                        .enclosing
                        .clone()
                        .filter(|m| self.user_mods.get(m.as_str()).is_some_and(|fs| fs.contains(f)))
                    {
                        *target = CallTarget::Named { name: self.mint(&own, f) };
                        return;
                    }
                    // A BARE Named call to a fn that lives in exactly ONE linked user module: the
                    // frontend resolves an `import self as g` call to the bare name when the target is
                    // the package's own module — rewrite to the module fn's mangled def name. Ambiguity
                    // (two modules defining the name, or a root fn shadowing it) leaves the call
                    // untouched — the unlinked gate then walls it honestly instead of guessing.
                    if !self.root_fns.contains(f) {
                        let mut owners = self.user_mods.iter().filter(|(_, fs)| fs.contains(f));
                        if let (Some((m, _)), None) = (owners.next(), owners.next()) {
                            let m = m.clone();
                            *target = CallTarget::Named { name: self.mint(&m, f) };
                        }
                    }
                }
            }
        }
    }
    let root_fns: std::collections::HashSet<String> = ir
        .functions
        .iter()
        .map(|f| f.name.as_str().to_string())
        .collect();
    let mut rw = Rw {
        user_mods: &user_mods,
        root_fns,
        enclosing: None,
        minted: Vec::new(),
    };
    for func in &mut ir.functions {
        rw.visit_expr_mut(&mut func.body);
    }
    for tl in &mut ir.top_lets {
        rw.visit_expr_mut(&mut tl.value);
    }
    for m in &mut ir.modules {
        rw.enclosing = Some(m.name.as_str().to_string());
        for func in &mut m.functions {
            rw.visit_expr_mut(&mut func.body);
        }
        for tl in &mut m.top_lets {
            rw.visit_expr_mut(&mut tl.value);
        }
    }
    ir.codegen_annotations.minted_call_symbols.extend(rw.minted);
}

/// The #1052 pre-inference import audit: every non-stdlib import must have a
/// resolved module in `modules` (matched on the full name or its first/last
/// dot-segment — CLI resolvers register both bare and package-qualified
/// spellings). `import self as pkg` aliases the file's own package and needs
/// no module. Returns the one-line feature wall for the first unsatisfied
/// import, `None` when every import is covered.
fn unresolved_import_wall(
    prog: &almide_lang::ast::Program,
    modules: &[(String, almide_lang::ast::Program, bool)],
) -> Option<LowerError> {
    for imp in &prog.imports {
        let almide_lang::ast::Decl::Import { path, span, .. } = imp else {
            continue;
        };
        let Some(root) = path.first() else { continue };
        let wanted = if root.as_str() == "self" {
            if path.len() < 2 {
                // `import self as pkg` — the file's own package, no module.
                continue;
            }
            // The BINDING segment — the LAST path element. A flat sibling
            // (`import self.money`) and a nested one
            // (`import self.application.place_order`) both register in
            // `modules` under that final name (#1557 leg 3: the first-segment
            // match walled every nested package path while the resolver had
            // already delivered the module as `place_order`).
            path.last().map(|s| s.as_str()).unwrap_or_default()
        } else {
            // Hardcoded AND bundled stdlib both type from stdlib info /
            // bundled sigs — `import prim` (bundled-only) must not wall.
            if almide_lang::stdlib_info::is_any_stdlib(root.as_str()) {
                continue;
            }
            root.as_str()
        };
        let satisfied = modules.iter().any(|(n, _, _)| {
            n == wanted
                || n.split('.').next() == Some(wanted)
                || n.rsplit('.').next() == Some(wanted)
        });
        if !satisfied {
            let spelled = path
                .iter()
                .map(|s| s.as_str())
                .collect::<Vec<_>>()
                .join(".");
            let kind = if root.as_str() == "self" {
                "package sibling"
            } else {
                "dependency module"
            };
            let have: Vec<&str> = modules.iter().map(|(n, _, _)| n.as_str()).collect();
            return Some(LowerError::at(
                *span,
                format!(
                    "import {spelled} — {kind} not resolved by this render's front-end \
                     (feature wall, not a type error; cf. #943 for the linking-stage wall; \
                     resolved modules: [{}])",
                    have.join(", ")
                ),
            ));
        }
    }
    None
}

/// Lower `.almd` source to a linked `IrProgram` (`parse → check → lower → optimize → mono →
/// ir_link`) — the SAME frontend cut point emit_cert_from_source uses. `modules` are the resolved
/// cross-module siblings (empty ⇒ the single-file path); each is inferred + `lower_module`d into
/// `ir.modules` so a cross-module record/variant type reaches `build_record_layouts`. A parse or
/// type error is a clean WALL (`Err`), never an abort.
/// `source_to_ir_with` for the certificate pre-flight (test bodies included).
pub(crate) fn source_to_ir_for_certs(
    source: &str,
) -> Result<almide_ir::IrProgram, crate::lower::LowerError> {
    source_to_ir_with(source, &[])
}

/// A NON-bundled stdlib module contributes nothing to lower: its defs come from
/// the runtime / self-host registry, not from a carried AST.
fn skip_stdlib_module(name: &str) -> bool {
    almide_lang::stdlib_info::is_stdlib_module(name)
        && !almide_lang::stdlib_info::is_bundled_module(name)
}

/// Type-check the program, or wall with the error diagnostics.
fn infer_or_wall(
    checker: &mut Checker,
    prog: &mut almide_lang::ast::Program,
) -> Result<(), LowerError> {
    let diags = checker.infer_program(prog);
    let errors: Vec<_> = diags
        .iter()
        .filter(|d| d.level == almide_frontend::diagnostic::Level::Error)
        .map(|d| d.message.clone())
        .collect();
    if errors.is_empty() {
        return Ok(());
    }
    Err(LowerError::Unsupported(format!("type errors: {errors:?}")))
}

/// Parse `source`, or wall with every recorded diagnostic.
///
/// `Parser::parse()` is a recovery parser: it can return `Ok` with a partial
/// `Program` (unparseable top-level items dropped) while still recording the
/// failures in `.errors` — the CLI's own `parse_file` checks this separately
/// (main.rs). Skipping the check here would silently compile a TRUNCATED program
/// instead of walling honestly.
fn parse_or_wall(source: &str) -> Result<almide_lang::ast::Program, LowerError> {
    parse_tokens_or_wall(source, Lexer::tokenize(source))
}

fn parse_tokens_or_wall(
    source: &str,
    tokens: Vec<almide_lang::lexer::Token>,
) -> Result<almide_lang::ast::Program, LowerError> {
    let mut parser = Parser::new(tokens);
    let prog = parser
        .parse()
        .map_err(|e| LowerError::Unsupported(format!("parse error: {e:?}")))?;
    if parser.errors.is_empty() {
        return Ok(prog);
    }
    let messages: Vec<String> = parser.errors.iter().map(|d| d.display()).collect();
    let nlines = source.lines().count();
    let head: String = source
        .lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("")
        .chars()
        .take(60)
        .collect();
    Err(LowerError::Unsupported(format!(
        "parse error [{nlines} lines, head {head:?}]: {}",
        messages.join("\n")
    )))
}

/// The IR the native rungs lower, for unit tests of an IR stage (fan_native.rs).
#[cfg(test)]
pub(crate) fn source_to_ir_for_tests(source: &str) -> Result<almide_ir::IrProgram, LowerError> {
    source_to_ir_with(source, &[])
}

fn source_to_ir_with(
    source: &str,
    modules: &[(String, almide_lang::ast::Program, bool)],
) -> Result<almide_ir::IrProgram, LowerError> {
    program_to_ir_with(parse_or_wall(source)?, modules)
}

fn program_to_ir_with(
    prog: almide_lang::ast::Program,
    modules: &[(String, almide_lang::ast::Program, bool)],
) -> Result<almide_ir::IrProgram, LowerError> {
    program_to_ir_mode(prog, modules, false)
}

fn program_to_ir_mode(
    mut prog: almide_lang::ast::Program,
    modules: &[(String, almide_lang::ast::Program, bool)],
    native_bodies: bool,
) -> Result<almide_ir::IrProgram, LowerError> {
    // #1052: an import this render was NOT handed a module for can never
    // type-check — every reference through it would surface as "undefined
    // function" and the wall would land in the "type errors" bucket, the one
    // category the walled-real ledgers audit as empty-by-construction. A
    // missing module is a FEATURE gap of the caller (the native rung passes no
    // siblings), so classify it as one, before inference, without the cascade.
    // Adjacent but distinct from #943: that wall HAS the module and fails to
    // link it. Stdlib imports are typed from stdlib info and need no module.
    if let Some(wall) = unresolved_import_wall(&prog, modules) {
        return Err(wall);
    }
    let canon = canonicalize::canonicalize_program(
        &prog,
        modules.iter().map(|(n, p, s)| (n.as_str(), p, *s)),
    );
    let mut checker = Checker::from_env(canon.env);
    // #785 parity with the CLI drivers: module top-let types must be fully
    // inferred BEFORE the entry program reads them. Without this pre-pass a
    // cross-module reader of a generic-ctor top-let (`let MAYBE = some(Cfg
    // {…})`) sees the registration seed `Option[Unknown]`, the match payload
    // binding stays Unknown, and the whole program walls.
    for (name, mod_prog, is_self_mod) in modules {
        if skip_stdlib_module(name) {
            continue;
        }
        let saved_self = checker.env.self_module_name;
        checker.env.self_module_name =
            dependency_package_of(name, *is_self_mod).map(almide_lang::intern::sym);
        checker.refresh_module_top_lets(mod_prog, name);
        checker.env.self_module_name = saved_self;
    }
    infer_or_wall(&mut checker, &mut prog)?;
    let mut ir = lower_program(&prog, &checker.env, &checker.type_map);

    // Lower each resolved sibling MODULE into `ir.modules` — the SAME sequence the real driver runs
    // after `lower_program` (infer_module → per-module import table → lower_module → push). Bundled
    // stdlib modules carried by `resolve` are skipped (their defs come from the runtime/self-host
    // registry); only real user siblings contribute their type_decls + fns.
    for (name, mod_prog, is_self) in modules {
        if skip_stdlib_module(name) {
            continue;
        }
        let mut mod_prog = mod_prog.clone();
        // Scope the module to its PACKAGE while it is inferred and lowered, so
        // `import self.<sibling>` inside a dependency resolves to the
        // package-qualified sibling the resolver registered (#904).
        let saved_self = checker.env.self_module_name;
        checker.env.self_module_name =
            dependency_package_of(name, *is_self).map(almide_lang::intern::sym);
        checker.infer_module(&mut mod_prog, name);
        let self_name = checker.env.self_module_name.map(|s| s.to_string());
        let import_table_name = self_name.as_deref().unwrap_or(name.as_str());
        let (mod_table, _) = almide_frontend::import_table::build_import_table(
            &mod_prog,
            Some(import_table_name),
            &checker.env.user_modules,
        );
        let saved_table = std::mem::replace(&mut checker.env.import_table, mod_table);
        let mod_ir = almide_frontend::lower::lower_module(
            name,
            &mod_prog,
            &checker.env,
            &checker.type_map,
            None,
            None,
        );
        checker.env.import_table = saved_table;
        checker.env.self_module_name = saved_self;
        ir.modules.push(mod_ir);
    }

    prepare_checked_ir(ir, checker, native_bodies)
}

/// Shared preparation after checking and lowering, before optimization/linking.
/// The CLI can hand over its existing IR and checker, including resolved user
/// modules and package identities, instead of rebuilding a second frontend.
fn prepare_checked_ir(
    mut ir: almide_ir::IrProgram,
    mut checker: Checker,
    native_bodies: bool,
) -> Result<almide_ir::IrProgram, LowerError> {
    let mut user_modules = std::collections::HashSet::new();
    if native_bodies {
        // A module's C export can be unreferenced by Almide but still be
        // required by an external caller. Check before reachability pruning.
        crate::native_foreign::check_exports(&ir)?;
        // The modules the program itself brought, read before the link loads
        // the bundled ones: a package may carry a library module's name.
        // The driver registers the library modules it loaded from their
        // bundled source as modules too; those stay the library's. A module
        // named like a library one is the program's own when it is the
        // package itself or comes from a package (a versioned name).
        let env = &checker.env;
        user_modules = env.user_modules.iter()
            .filter(|m| !almide_lang::stdlib_info::is_any_stdlib(m.as_str())
                || env.self_module_name == Some(**m)
                || env.module_versioned_names.contains_key(*m))
            .copied()
            .collect();
        native_bundled::link(&mut ir, &mut checker)?;
    } else {
        resolve_user_module_calls(&mut ir);
        almide_driver::link_ir(&mut ir);
    }
    // #1557 leg 2, round 2: mono (inside link_ir) mints bare Named calls to
    // sibling convention impls the round-1 pass could not see; mangle them so
    // the link set carries them (user modules only — see the impl doc).
    if native_bodies {
        // Before the link: a library body only a dropped fn called is then
        // never linked, so no orphan reaches the render or its certificate.
        crate::native_unbound_externs::prune_unreached(&mut ir);
        ir = native_bundled::flatten(ir, &user_modules)?;
        crate::native_region::expand(&mut ir)?;
    } else {
        resolve_user_module_calls_round2(&mut ir);
    }
    // R-map-09: a call whose self-hosted body takes a callback's tuple parameter
    // spread (`map_core`'s `f(k, v)`) gets its callback adapted to that protocol
    // (almide_ir::entry_split, read from the registered body's declaration).
    almide_ir::entry_split::split_entry_callbacks(&mut ir);
    if native_bodies {
        // One generated type per declared record: a structural record type a
        // declared record matches is that record, before any type is derived.
        crate::native_structural_records::expand(&mut ir);
        // Display uses nominal field types: after transparent erasure, an HTTP
        // value is only its carrier and its private headers cannot be recovered
        // as a declared repr. Generated helpers are ordinary checked IR and go
        // through the same erasure and lowering as user functions.
        let records = crate::lower::build_record_layouts(&ir.type_decls);
        let variants = crate::lower::build_variant_layouts(&ir.type_decls);
        crate::native_display::expand(&mut ir, &records, &variants);
    }
    // Transparent-newtype erasure LAST (post-link, pre-lowering): `mod type X = String`
    // ctor calls/patterns/Ty tags become the inner type (see newtype_erase.rs).
    crate::lower::erase_transparent_newtypes(&mut ir);
    // Record default-field fill (Opts {} materializes its declared defaults) — the
    // SAME program-level pass classify runs (desugar-before-both).
    crate::lower::fill_record_defaults(&mut ir);
    // Pure call-bearing GLOBAL inits inline at their use sites (the lazy-static value
    // semantics — see inline_pure_call_globals; shared with classify: desugar-before-both).
    // The native render holds every call-bearing global in a storage slot,
    // evaluated once before main (#4006 family I), so it takes no inlining:
    // an inlined copy re-runs the initializer (and its prints) at each use.
    if !SLOT_HELD_GLOBALS.with(|c| c.get()) {
        crate::lower::inline_pure_call_globals(&mut ir);
    }
    // #806 step 2: small pure-scalar fns inline as reduced expressions at their
    // call sites (shared with classify: desugar-before-both).
    crate::lower::inline_small_scalar_fns(&mut ir);
    // C-132 move-mode write-back: `mut` param fns return their mutated buffer and
    // call sites assign it back — the SAME rewrite the v0 wasm pipeline runs
    // (almide_ir::mut_param), applied pre-lowering so both v1 legs and the caps
    // counter see one tree. Rewritten fns drop `mutated_params` (the wall keys on
    // it); excluded shapes (multi-mut-param, same-name, non-Unit effect) keep it
    // and keep walling.
    if native_bodies {
        native_bundled::prepare_mutable_values(&mut ir);
    } else {
        almide_ir::mut_param::lower_mut_params_move_mode(&mut ir);
    }
    // Block call-arguments absorb their call (shared with classify: desugar-before-both).
    // BEFORE the guard restructure: a `guard … else err(m)!` inside an argument block
    // (`f({ let g = r!; guard c else err("g")!; g })`) only reaches the fn-body tail
    // chain once the block has absorbed its call — run after, the guard desugar never
    // saw it and the raw Guard stmt survived to the lowering, whose fallback emitted
    // the scalar continuation against the Result ABI: invalid wasm (#1968).
    // A heap `??` literal element binds first; its block is absorbed just below.
    crate::lower::bind_heap_unwrap_or_literal_elems(&mut ir);
    crate::lower::hoist_block_call_args(&mut ir);
    // #3058: list-rest matches become the length-test chain the lowering runs.
    crate::lower::desugar_list_rest_matches(&mut ir);
    // Guard → if restructure at the fn-body tail chain (conditional early return
    // expressed without early-return control flow — see desugar_guard.rs; shared
    // with classify: desugar-before-both).
    // #2885: an effect main's declared Ok payload is discarded (the E044 rule).
    crate::lower::discard_effect_main_payload(&mut ir);
    crate::lower::desugar_fn_body_guards(&mut ir);
    // An exit in an arm of a branch STATEMENT: the branch becomes the tail, the
    // rest of the block in each arm (the certified native render; arm_exit.rs).
    crate::lower::lift_stmt_arm_exits(&mut ir);
    // Tail err-raise ifs normalize to the proven bind-position `!` shape (fed by the
    // guard restructure above; shared with classify: desugar-before-both).
    crate::lower::normalize_tail_err_raise_ifs(&mut ir);
    // Call-bearing assert subjects bind first (shared with classify: desugar-before-both;
    // must precede the never-err/auto-wrap classification so the bind rewraps like a
    // user-written `let`).
    crate::lower::hoist_assert_call_subjects(&mut ir);
    crate::lower::desugar_loop_early_returns(&mut ir);
    crate::lower::hoist_spread_call_bases(&mut ir);
    crate::lower::hoist_record_literal_args(&mut ir);
    // #1147: poison-oracle-driven continuation lift, LAST in the shared chain
    // so the oracle lowers exactly what the real lowering will see (shared
    // with classify: desugar-before-both) — outlines the loop-bearing
    // `!`-continuations whose UN-lifted certificate actually poisons,
    // restoring kernel-witness coverage. Transactional: any chain piece that
    // walls or still poisons rolls the fn back untouched.
    // #3058: the effect-fn ABI facts, derived from this IR (the lift below
    // lowers fns, and every fn is lowered against them).
    crate::lower::settle_effect_abi(&mut ir);
    crate::lower::lift_poisoning_continuations(&mut ir);
    crate::lower::install_effect_abi_facts(&ir);
    // Debug aid: `ALMIDE_DUMP_IR=<substr>` dumps the post-chain body of matching fns.
    if let Some(pat) = almide_base::env::var("ALMIDE_DUMP_IR") {
        for f in ir
            .functions
            .iter()
            .chain(ir.modules.iter().flat_map(|m| m.functions.iter()))
        {
            if f.name.as_str().contains(&pat) {
                crate::trace::trace("ALMIDE_DUMP_IR", || {
                    format!("=== ALMIDE_DUMP_IR {} ===\n{:#?}", f.name.as_str(), f.body)
                });
            }
        }
    }
    Ok(ir)
}

/// `verbose` gates the honest per-function "outside the lowering subset" diagnostics to stderr.
///
/// Returns `Ok(wat)` when the WHOLE program lowers (every function in-subset, `main` present, no
/// unlinked call), else `Err(LowerError::Unsupported(..))` — a clean WALL the caller can fall back
/// from (v0 codegen). NEVER a wrong module: honest-wall.
/// Resolve the BUNDLED stdlib modules a single-file program needs — the
/// standalone-harness subset of the CLI resolver (`src/resolve.rs`): every
/// explicitly imported bundled module, plus every auto-import bundled module
/// the program reaches (`almide_frontend::bundled_reach`, #4071),
/// each with its bundled dependencies, depth-first in import order (the same
/// visit order `load_bundled_module` produces — deterministic, deduped).
/// Callers with a real resolver (the CLI) never need this; the wasmgen
/// harnesses do, so a fixture with `import path` renders instead of walling.
pub fn bundled_self_modules(source: &str) -> Vec<(String, almide_lang::ast::Program, bool)> {
    use std::collections::HashSet;
    fn add(
        name: &str,
        out: &mut Vec<(String, almide_lang::ast::Program, bool)>,
        seen: &mut HashSet<String>,
    ) {
        if seen.contains(name) {
            return;
        }
        let Some(src) = almide_lang::stdlib_info::bundled_source(name) else {
            return;
        };
        let Some(prog) = almide_lang::parse_cached(src) else {
            return;
        };
        let prog = prog.clone();
        seen.insert(name.to_string());
        for imp in &prog.imports {
            if let almide_lang::ast::Decl::Import { path, .. } = imp {
                if let Some(dep) = path.first() {
                    add(dep.as_str(), out, seen);
                }
            }
        }
        out.push((name.to_string(), prog, false));
    }
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    // The top source is caller-owned (not 'static) — parse directly instead
    // of through the 'static-keyed AST cache.
    let tokens = almide_lang::lexer::Lexer::tokenize(source);
    let mut parser = almide_lang::parser::Parser::new(tokens);
    let Ok(prog) = parser.parse() else { return out };
    for imp in &prog.imports {
        if let almide_lang::ast::Decl::Import { path, .. } = imp {
            if let Some(root) = path.first() {
                add(root.as_str(), &mut out, &mut seen);
            }
        }
    }
    // #4071: the auto-imported modules the entry (or an imported bundled
    // module) reaches — the resolver's rule, from the same function.
    let reached = almide_frontend::bundled_reach::reached_auto_bundled(
        std::iter::once(&prog).chain(out.iter().map(|(_, p, _)| p)),
    );
    for name in reached {
        add(name, &mut out, &mut seen);
    }
    out
}



include!("pipeline_tail.rs");

thread_local! {
    /// Set while the native render builds its IR: see [`SlotHeldGlobalsGuard`].
    static SLOT_HELD_GLOBALS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// While alive, IR construction leaves call-bearing top-level initializers in
/// place instead of inlining them at their uses: the native render evaluates
/// each once, in declaration order, into its storage slot (#4006 family I),
/// the way the wasm leg evaluates them before main. Restores the previous
/// mode on drop.
#[must_use = "the guard restores the previous mode when dropped"]
pub(crate) struct SlotHeldGlobalsGuard(bool);

impl SlotHeldGlobalsGuard {
    pub(crate) fn set(on: bool) -> Self {
        Self(SLOT_HELD_GLOBALS.with(|c| c.replace(on)))
    }
}

impl Drop for SlotHeldGlobalsGuard {
    fn drop(&mut self) {
        SLOT_HELD_GLOBALS.with(|c| c.set(self.0));
    }
}
