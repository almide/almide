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

fn user_module_fn_name(module: &str, func: &str) -> String {
    format!(
        "almide_rt_{}_{}",
        almide_base::names::module_ident(module),
        func.replace('.', "_")
    )
}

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

fn dependency_package_of(name: &str, is_self: bool) -> Option<&str> {
    if is_self {
        return None;
    }
    name.split_once('.').map(|(pkg, _)| pkg)
}

fn resolve_user_module_calls(ir: &mut almide_ir::IrProgram) {
    resolve_user_module_calls_impl(ir, false)
}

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
        return;
    }
    struct Rw<'a> {
        user_mods: &'a std::collections::HashMap<String, std::collections::HashSet<String>>,
        root_fns: std::collections::HashSet<String>,
        enclosing: Option<String>,
        minted: Vec<(almide_base::intern::Sym, (almide_base::intern::Sym, almide_base::intern::Sym))>,
    }
    impl Rw<'_> {
        fn mint(&mut self, module: &str, f: &str) -> almide_base::intern::Sym {
            let name = sym(&user_module_fn_name(module, f));
            self.minted.push((name, (sym(module), sym(f))));
            name
        }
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
                continue;
            }
            path.last().map(|s| s.as_str()).unwrap_or_default()
        } else {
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

pub(crate) fn source_to_ir_for_certs(
    source: &str,
) -> Result<almide_ir::IrProgram, crate::lower::LowerError> {
    source_to_ir_with(source, &[])
}

fn skip_stdlib_module(name: &str) -> bool {
    almide_lang::stdlib_info::is_stdlib_module(name)
        && !almide_lang::stdlib_info::is_bundled_module(name)
}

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
    if let Some(wall) = unresolved_import_wall(&prog, modules) {
        return Err(wall);
    }
    let canon = canonicalize::canonicalize_program(
        &prog,
        modules.iter().map(|(n, p, s)| (n.as_str(), p, *s)),
    );
    let mut checker = Checker::from_env(canon.env);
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

    for (name, mod_prog, is_self) in modules {
        if skip_stdlib_module(name) {
            continue;
        }
        let mut mod_prog = mod_prog.clone();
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

fn prepare_checked_ir(
    mut ir: almide_ir::IrProgram,
    mut checker: Checker,
    native_bodies: bool,
) -> Result<almide_ir::IrProgram, LowerError> {
    let mut user_modules = std::collections::HashSet::new();
    if native_bodies {
        crate::native_foreign::check_exports(&ir)?;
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
    if native_bodies {
        crate::native_unbound_externs::prune_unreached(&mut ir);
        ir = native_bundled::flatten(ir, &user_modules)?;
        erase_freeze(&mut ir);
        crate::native_region::expand(&mut ir)?;
    } else {
        resolve_user_module_calls_round2(&mut ir);
    }
    almide_ir::entry_split::split_entry_callbacks(&mut ir);
    if native_bodies {
        let records = crate::lower::build_record_layouts(&ir.type_decls);
        let variants = crate::lower::build_variant_layouts(&ir.type_decls);
        crate::native_display::expand(&mut ir, &records, &variants);
    }
    crate::lower::erase_transparent_newtypes(&mut ir);
    crate::lower::fill_record_defaults(&mut ir);
    if !SLOT_HELD_GLOBALS.with(|c| c.get()) {
        crate::lower::inline_pure_call_globals(&mut ir);
    }
    crate::lower::inline_small_scalar_fns(&mut ir);
    if native_bodies {
        native_bundled::prepare_mutable_values(&mut ir);
    } else {
        almide_ir::mut_param::lower_mut_params_move_mode(&mut ir);
    }
    crate::lower::bind_heap_unwrap_or_literal_elems(&mut ir);
    crate::lower::hoist_block_call_args(&mut ir);
    crate::lower::desugar_list_rest_matches(&mut ir);
    crate::lower::discard_effect_main_payload(&mut ir);
    crate::lower::desugar_fn_body_guards(&mut ir);
    crate::lower::lift_stmt_arm_exits(&mut ir);
    crate::lower::normalize_tail_err_raise_ifs(&mut ir);
    crate::lower::hoist_assert_call_subjects(&mut ir);
    crate::lower::desugar_loop_early_returns(&mut ir);
    crate::lower::hoist_spread_call_bases(&mut ir);
    crate::lower::hoist_record_literal_args(&mut ir);
    crate::lower::settle_effect_abi(&mut ir);
    crate::lower::lift_poisoning_continuations(&mut ir);
    crate::lower::install_effect_abi_facts(&ir);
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
    static SLOT_HELD_GLOBALS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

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

/// `bytes.freeze(b)` answers the Buf it is handed as Bytes (#5509): the two
/// are one value once lowered, and the checker has made b unusable after the
/// call. On the native route, which renders no Almide body of `bytes`, the
/// call is the value itself.
fn erase_freeze(ir: &mut almide_ir::IrProgram) {
    use almide_ir::visit_mut::{walk_expr_mut, IrMutVisitor};
    use almide_ir::{CallTarget, IrExprKind};
    struct Erase;
    impl IrMutVisitor for Erase {
        fn visit_expr_mut(&mut self, e: &mut almide_ir::IrExpr) {
            walk_expr_mut(self, e);
            let IrExprKind::Call { target, args, .. } = &mut e.kind else { return };
            let freeze = match target {
                CallTarget::Module { module, func, .. } => module.as_str() == "bytes" && func.as_str() == "freeze",
                CallTarget::Named { name } => name.as_str() == "bytes.freeze",
                _ => false,
            };
            if !freeze || args.len() != 1 {
                return;
            }
            let arg = args.pop().expect("one argument");
            let ty = e.ty.clone();
            *e = almide_ir::IrExpr { ty, ..arg };
        }
    }
    for f in ir.functions.iter_mut().chain(ir.modules.iter_mut().flat_map(|m| m.functions.iter_mut())) {
        Erase.visit_expr_mut(&mut f.body);
    }
}
