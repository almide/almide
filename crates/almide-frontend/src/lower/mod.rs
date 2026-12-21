use std::collections::HashMap;
use almide_lang::ast;
use almide_base::intern::{Sym, sym};
use almide_ir::*;
use crate::types::{Ty, TypeEnv, TypeMap};

mod expressions;
mod calls;
mod statements;
mod types;
mod record_defaults;
pub use types::lower_bundled_type_decl;
mod derive;
mod derive_codec;
mod auto_try;
mod declared_repr;
mod secret_eq;
mod effect_slot_sweep;
mod element_args;
pub(crate) mod buf_erase;
mod span_cut;
mod ir_signatures;
pub mod place_guard;
pub use ir_signatures::{entry_fn_ir_signatures, stdlib_fn_ir_signatures};

use expressions::lower_expr;
pub(crate) use calls::{qualify_callee_module_idents, substitute_call_params};
use types::resolve_type_expr;
use derive::generate_auto_derives;

pub struct LowerCtx<'a> {
    pub var_table: VarTable,
    scopes: Vec<HashMap<Sym, VarId>>,
    env: &'a TypeEnv,
    type_map: &'a TypeMap,
    fn_defaults: HashMap<Sym, Vec<Option<ast::Expr>>>,
    /// This module's record field defaults (`record_defaults.rs`, #3167).
    field_defaults: HashMap<Sym, Vec<(Sym, ast::Expr)>>,
    type_conventions: HashMap<Sym, std::collections::HashSet<Sym>>,
    /// `Type.convention` names the user wrote explicitly (vs auto-derived).
    explicit_convention_fns: std::collections::HashSet<Sym>,
    protocol_bounds: HashMap<Sym, Vec<Sym>>,
    lambda_id_counter: u32,
    /// Maps const param name → VarId for value parameter lowering.
    pub const_param_vars: HashMap<Sym, VarId>,
    /// Definition table for cross-package resolution.
    pub def_table: almide_ir::DefTable,
    /// Maps qualified name (e.g. "snaidhm.web.gpu.STORAGE") → DefId.
    pub def_map: HashMap<Sym, almide_ir::DefId>,
    /// The module currently being lowered (its prefix), or None for the root
    /// program. Used to pin a struct-literal constructor to its qualified
    /// canonical name `mod.Type` (#433), mirroring `lower_type_decl`.
    pub current_module: Option<Sym>,
    /// The module is a TEST FILE of the native test run's one program
    /// (#4441): what it prints must read as it did when the file was the
    /// entry, so a name it declares is shown as declared, unqualified.
    pub test_file: bool,
    /// True while lowering a `test` block body. The assert family desugars to
    /// the ALS-T18 abort form OUTSIDE tests only — test blocks keep the
    /// harness assertion forms (cargo / the wasm test runner report them).
    pub in_test: bool,
    /// Where the expression about to be lowered stands: a STATEMENT (its value
    /// is dropped, #4655) or a BODY's value (what returns, #4678). `lower_stmt`
    /// and `lower_body` set them, `lower_expr` consumes them, and an `if` /
    /// `match` / `if let` / block hands them on to its branches — so a `guard
    /// let` knows how its else leaves the fn (`lower_block_body_in`).
    stmt_pos: bool,
    tail_pos: bool,
    /// Vars whose binding carried an EXPLICIT `Result[..]` annotation
    /// (`let r: Result[Int, String] = step()`). auto_try keeps these as
    /// Result instead of inserting `?`. Only the annotation distinguishes
    /// them in the IR: an un-annotated `let v = boom()` where boom DECLARES
    /// `-> Result[..]` has the identical Bind.ty but must auto-unwrap (#485)
    /// — a shape the checker rejects as E041 since ADR-0008, so it is now
    /// recovery-only (#2182).
    pub annotated_result_vars: std::collections::HashSet<VarId>,
    /// A span cut from bytes and bound by a `let` (#5509): the variable holds
    /// where the span starts; the bytes it was cut from, and its length.
    pub(crate) span_cuts: HashMap<VarId, (VarId, i64)>,
    /// Functions synthesized during expression lowering (fan.bounded outlining).
    pub synthesized_fns: Vec<almide_ir::IrFunction>,
    /// Declared-repr walkers being synthesized (`declared_repr.rs`, #4107):
    /// a recursive type names its own walker before the body exists.
    declared_repr_pending: Vec<Sym>,
    /// `testing.assert_aborts` sites lifted so far (ADR-0029), in declaration
    /// order: whether each lifted site fn is an effect fn. The dispatcher is
    /// synthesized from it once the program is lowered.
    pub abort_sites: Vec<bool>,
    /// Counter for synthesized fan.bounded function names.
    pub bounded_counter: u32,
    /// #3483: the source names of the program's fns whose IR name is escaped
    /// out of the compiler's `__` fn-name space
    /// ([`almide_ir::escape_user_fn_name`]) — the entry program's, or a user
    /// module's (#3504); empty for the stdlib.
    escaped_fns: std::collections::HashSet<Sym>,
    declaring_modules: HashMap<Sym, Option<String>>,
    open_places: Vec<element_args::OpenPlace>,
}

impl<'a> LowerCtx<'a> {
    pub fn new(env: &'a TypeEnv, type_map: &'a TypeMap) -> Self {
        LowerCtx {
            var_table: VarTable::new(),
            scopes: vec![HashMap::new()],
            env,
            type_map,
            fn_defaults: HashMap::new(),
            field_defaults: HashMap::new(),
            type_conventions: HashMap::new(),
            explicit_convention_fns: std::collections::HashSet::new(),
            protocol_bounds: HashMap::new(),
            lambda_id_counter: 0,
            const_param_vars: HashMap::new(),
            def_table: env.def_table.clone(),
            def_map: env.def_map.iter().map(|(k, v)| (*k, *v)).collect(),
            current_module: None,
            test_file: false,
            in_test: false,
            stmt_pos: false,
            tail_pos: false,
            annotated_result_vars: std::collections::HashSet::new(),
            span_cuts: HashMap::new(),
            synthesized_fns: Vec::new(),
            declared_repr_pending: Vec::new(),
            bounded_counter: 0,
            abort_sites: Vec::new(),
            escaped_fns: std::collections::HashSet::new(),
            declaring_modules: HashMap::new(),
            open_places: Vec::new(),
        }
    }

    pub(super) fn ir_fn_name(&self, name: Sym) -> Sym {
        if let Some(synth) = almide_ir::ast_synth_ir_name(name.as_str()) {
            return synth;
        }
        if self.escaped_fns.contains(&name) { almide_ir::escape_user_fn_name(name) } else { name }
    }

    pub(super) fn ir_call_target(&self, target: CallTarget) -> CallTarget {
        match target {
            CallTarget::Named { name } => CallTarget::Named { name: self.ir_fn_name(name) },
            CallTarget::Module { module, func, def_id }
                if self.env.escaped_module_fns.contains(&sym(&format!("{module}.{func}"))) =>
            {
                CallTarget::Module { module, func: almide_ir::escape_user_fn_name(func), def_id }
            }
            other => other,
        }
    }

    pub(super) fn find_explicit_convention_fn(&self, ty: &Ty, convention: &str) -> Option<Sym> {
        declared_repr::explicit_convention_fn(self.env, &self.explicit_convention_fns, ty, convention)
    }

    pub(super) fn find_convention_fn(&self, ty: &Ty, convention: &str) -> Option<Sym> {
        if let Ty::Named(type_name, _) = ty {
            let fn_name = sym(&format!("{}.{}", type_name, convention));
            if let Some(key) = crate::canonicalize::registration::convention_emit_key(self.env, &type_name.to_string(), convention) {
                return Some(key);
            }
            let conv_upper = match convention {
                "eq" => "Eq", "repr" => "Repr", "ord" => "Ord", "hash" => "Hash",
                _ => return None,
            };
            if self.type_conventions.get(&sym(conv_upper)).map_or(false, |types| types.contains(type_name)) {
                return Some(fn_name);
            }
        }
        None
    }

    pub(super) fn next_lambda_id(&mut self) -> u32 {
        let id = self.lambda_id_counter;
        self.lambda_id_counter += 1;
        id
    }

    pub(super) fn push_scope(&mut self) { self.scopes.push(HashMap::new()); }
    pub(super) fn pop_scope(&mut self) {
        debug_assert!(self.scopes.len() > 1, "scope underflow");
        self.scopes.pop();
    }

    pub(super) fn define_var(&mut self, name: &str, ty: Ty, mutability: Mutability, span: Option<ast::Span>) -> VarId {
        let s = sym(name);
        let id = self.var_table.alloc_source(s, ty, mutability, span);
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(s, id);
        }
        id
    }

    pub(super) fn lookup_var(&self, name: &str) -> Option<VarId> {
        let s = sym(name);
        for scope in self.scopes.iter().rev() {
            if let Some(&id) = scope.get(&s) {
                return Some(id);
            }
        }
        None
    }

    pub(super) fn expr_ty(&self, expr: &ast::Expr) -> Ty {
        let ty = self.type_map.get(&expr.id).cloned().unwrap_or_else(|| {
            match &expr.kind {
                ast::ExprKind::Int { .. } => Ty::Int,
                ast::ExprKind::Float { .. } => Ty::Float,
                ast::ExprKind::String { .. } | ast::ExprKind::InterpolatedString { .. } => Ty::String,
                ast::ExprKind::Bool { .. } => Ty::Bool,
                ast::ExprKind::Unit => Ty::Unit,
                ast::ExprKind::None => Ty::option(Ty::Unknown),
                _ => Ty::Unknown,
            }
        });
        if ty == Ty::Unknown {
            if let ast::ExprKind::Member { object, field, .. } = &expr.kind {
                let parent_ty = self.expr_ty(object);
                let resolved = self.env.resolve_named(&parent_ty);
                match &resolved {
                    Ty::Record { fields } | Ty::OpenRecord { fields } =>
                        return fields.iter().find(|(n, _)| n == field)
                            .map(|(_, t)| t.clone())
                            .unwrap_or(Ty::Unknown),
                    _ => {}
                }
            }
        }
        ty
    }

    pub(super) fn resolve_field_ty(&self, obj_ty: &Ty, field: &str) -> Ty {
        match obj_ty {
            Ty::Record { fields } | Ty::OpenRecord { fields } => {
                fields.iter().find(|(n, _)| n == field).map(|(_, t)| t.clone()).unwrap_or(Ty::Unknown)
            }
            Ty::Named(name, _) => {
                if let Some(def) = self.env.types.get(name) {
                    self.resolve_field_ty(def, field)
                } else { Ty::Unknown }
            }
            Ty::TypeVar(tv) => {
                if let Some(bound) = self.env.structural_bounds.get(tv) {
                    self.resolve_field_ty(bound, field)
                } else { Ty::Unknown }
            }
            _ => Ty::Unknown,
        }
    }

    pub(super) fn mk(&self, kind: IrExprKind, ty: Ty, span: Option<ast::Span>) -> IrExpr {
        IrExpr { kind, ty, span, def_id: None }
    }

    pub(super) fn mk_def(&self, kind: IrExprKind, ty: Ty, span: Option<ast::Span>, def_id: DefId) -> IrExpr {
        IrExpr { kind, ty, span, def_id: Some(def_id) }
    }
}

/// Lower an entry program. Its fns spelled in the compiler's `__` fn-name
/// space are escaped (#3483) — unless the entry is a bundled stdlib module
/// compiled on its own, whose `__` fns ARE that space.
pub fn lower_program(prog: &ast::Program, env: &TypeEnv, type_map: &TypeMap) -> IrProgram {
    let escaped = if env.entry_bundled_module.is_none() { escaped_entry_fns(prog) } else { Default::default() };
    place_guard::apply_to_entry(lower_program_with_prefix(prog, env, type_map, None, escaped, false), env.entry_bundled_module.is_some())
}

/// Lower a stdlib source (a self-host registry body) as an entry program,
/// keeping its `__` fns — the compiler's own helpers — under their names.
pub fn lower_stdlib_program(prog: &ast::Program, env: &TypeEnv, type_map: &TypeMap) -> IrProgram {
    lower_program_with_prefix(prog, env, type_map, None, Default::default(), false)
}

fn lower_program_with_prefix(prog: &ast::Program, env: &TypeEnv, type_map: &TypeMap, module_prefix: Option<&str>, escaped_fns: std::collections::HashSet<Sym>, test_file: bool) -> IrProgram {
    let mut ctx = LowerCtx::new(env, type_map);
    ctx.current_module = module_prefix.map(sym);
    ctx.test_file = test_file;
    ctx.escaped_fns = escaped_fns;

    register_cross_package_top_lets(&mut ctx, env);
    collect_type_conventions(&mut ctx, prog);
    collect_explicit_convention_fns(&mut ctx, prog);
    collect_fn_defaults(&mut ctx, prog);
    record_defaults::collect_field_defaults(&mut ctx, prog);

    let mut functions = Vec::new();
    let mut top_lets = Vec::new();
    let mut type_decls = Vec::new();

    preregister_top_lets(&mut ctx, prog, module_prefix);
    lower_decls(&mut ctx, prog, module_prefix, &mut functions, &mut top_lets, &mut type_decls);
    append_auto_derives(&mut ctx, &type_decls, &mut functions);
    effect_slot_sweep::adapt_effect_slots(&mut ctx, &mut functions, &mut top_lets);

    let annotated_result_vars = std::mem::take(&mut ctx.annotated_result_vars);
    let mut program = build_ir_program(ctx, functions, top_lets, type_decls, env);
    finalize_ir_program(&mut program, env, &annotated_result_vars);
    normalize_effect_fn_types(&mut program);
    buf_erase::erase_program(&mut program);

    program
}

include!("effect_fn_types.rs");

fn escaped_entry_fns(prog: &ast::Program) -> std::collections::HashSet<Sym> {
    prog.decls.iter().filter_map(|d| match d {
        ast::Decl::Fn { name, extern_attrs, attrs, .. } if user_fn_needs_escape(name.as_str(), extern_attrs, attrs) => Some(*name),
        _ => None,
    }).collect()
}

pub(crate) fn user_fn_needs_escape(name: &str, extern_attrs: &[ast::ExternAttr], attrs: &[ast::Attribute]) -> bool {
    almide_ir::is_reserved_fn_name(name)
        && extern_attrs.is_empty()
        && !attrs.iter().any(|a| matches!(a.name.as_str(), "inline_rust" | "wasm_intrinsic"))
}

pub(crate) fn is_user_module(name: &str) -> bool {
    !name.starts_with("__") && !crate::stdlib::is_any_stdlib(name)
}

fn register_cross_package_top_lets(ctx: &mut LowerCtx, env: &TypeEnv) {
    for (qual_name, ty) in &env.top_lets {
        if ctx.def_map.contains_key(qual_name) { continue; }
        let qual = qual_name.as_str();
        if let Some(dot_pos) = qual.rfind('.') {
            let module = &qual[..dot_pos];
            let name = &qual[dot_pos + 1..];
            let package = module.split('.').next().unwrap_or(module);
            let def_id = ctx.def_table.alloc(
                sym(package), sym(module), sym(name),
                almide_ir::DefKind::TopLet, ty.clone(),
            );
            ctx.def_map.insert(*qual_name, def_id);
        }
    }
}

fn collect_type_conventions(ctx: &mut LowerCtx, prog: &ast::Program) {
    for decl in &prog.decls {
        if let ast::Decl::Type { name, deriving: Some(derives), .. } = decl {
            for conv in derives {
                ctx.type_conventions.entry(*conv).or_default().insert(*name);
            }
        }
    }
}

fn collect_explicit_convention_fns(ctx: &mut LowerCtx, prog: &ast::Program) {
    for decl in &prog.decls {
        match decl {
            ast::Decl::Fn { name, body: Some(_), .. } if name.as_str().contains('.') => {
                ctx.explicit_convention_fns.insert(*name);
            }
            _ => {}
        }
    }
}

fn collect_fn_defaults(ctx: &mut LowerCtx, prog: &ast::Program) {
    for decl in &prog.decls {
        if let ast::Decl::Fn { name, params, .. } = decl {
            if params.iter().any(|p| p.default.is_some()) {
                let defaults: Vec<Option<ast::Expr>> = params.iter()
                    .map(|p| p.default.as_ref().map(|d| *d.clone()))
                    .collect();
                ctx.fn_defaults.insert(*name, defaults);
            }
        }
    }
}

fn preregister_top_lets(ctx: &mut LowerCtx, prog: &ast::Program, module_prefix: Option<&str>) {
    for decl in &prog.decls {
        if let ast::Decl::TopLet { name, value, mutable, .. } = decl {
            let prefixed_key = module_prefix
                .map(|p| almide_base::intern::sym(&format!("{}.{}", p, name.as_str())));
            let val_ty = prefixed_key
                .and_then(|k| ctx.env.top_lets.get(&k).cloned())
                .or_else(|| ctx.env.top_lets.get(name).cloned())
                .unwrap_or_else(|| ctx.expr_ty(value));
            let mutability = if *mutable { Mutability::Var } else { Mutability::Let };
            ctx.define_var(name, val_ty, mutability, None);
        }
    }
}

fn lower_decls(
    ctx: &mut LowerCtx,
    prog: &ast::Program,
    module_prefix: Option<&str>,
    functions: &mut Vec<IrFunction>,
    top_lets: &mut Vec<IrTopLet>,
    type_decls: &mut Vec<IrTypeDecl>,
) {
    let file_test_wheres: Vec<ast::TestWhere> = prog.decls.iter().filter_map(|d| {
        if let ast::Decl::TestWhereDef { clauses, .. } = d { Some(clauses.clone()) } else { None }
    }).flatten().collect();
    let mut test_names = test_fn_names(prog).into_iter().map(|(ir_name, _)| ir_name);

    for (decl_idx, decl) in prog.decls.iter().enumerate() {
        let doc = prog.doc_map.get(decl_idx).cloned().flatten();
        let blank_lines = prog.blank_lines_map.get(decl_idx).copied().unwrap_or(0);

        match decl {
            ast::Decl::Fn { name, params, body: Some(body), effect, scoped, span, generics, extern_attrs, export_attrs, attrs, visibility, return_type, .. } => {
                let synthesized_before = ctx.synthesized_fns.len();
                let mut f = lower_fn(ctx, &FnToLower {
                    name, params, body: body, effect, span, generics,
                    extern_attrs, export_attrs, attrs, visibility, module_prefix,
                });
                if f.declares_effect() {
                    IrFunction::mark_effect_origin(&mut ctx.synthesized_fns[synthesized_before..]);
                }
                if *scoped {
                    f.attrs.push(IrFunction::scoped_marker(almide_ir::SCOPED_FN_ATTR));
                }
                let declared_result_effect = f.is_effect
                    && f.ret_ty.is_result()
                    && !matches!(f.body.kind, IrExprKind::Hole);
                if declared_result_effect
                    || matches!(return_type, ast::TypeExpr::Generic { name: g, .. } if g.as_str() == "!")
                {
                    let err_ty = match &f.ret_ty {
                        Ty::Applied(crate::types::TypeConstructorId::Result, a) if a.len() == 2 => {
                            a[1].clone()
                        }
                        _ => Ty::String,
                    };
                    f.body = wrap_fallible_value_tail(f.body, &err_ty);
                    let ret_ty = f.ret_ty.clone();
                    statements::coerce_literal_to_sized(&mut f.body, &ret_ty, ctx.env);
                }
                f.doc = doc;
                f.blank_lines_before = blank_lines;
                functions.push(f);
            }
            ast::Decl::Fn { name, params, body: None, effect, span, generics, extern_attrs, export_attrs, attrs, visibility, .. }
                if !extern_attrs.is_empty()
                    || attrs.iter().any(|a| matches!(a.name.as_str(), "inline_rust" | "wasm_intrinsic")) =>
            {
                let hole_body = ast::Expr::new(ast::ExprId(0), span.clone(), ast::ExprKind::Hole);
                let mut f = lower_fn(ctx, &FnToLower {
                    name, params, body: &hole_body, effect, span, generics,
                    extern_attrs, export_attrs, attrs, visibility, module_prefix,
                });
                f.doc = doc;
                f.blank_lines_before = blank_lines;
                functions.push(f);
            }
            ast::Decl::Type { name, ty, deriving, visibility, generics, .. } => {
                let mut td = types::lower_type_decl(ctx, &types::TypeToLower {
                    name, ty, deriving, visibility, generics: generics.as_ref(), module_prefix,
                });
                td.doc = doc;
                td.blank_lines_before = blank_lines;
                type_decls.push(td);
            }
            ast::Decl::TopLet { name, ty: _, value, mutable, .. } => {
                let var = ctx.lookup_var(name).expect("top-level let pre-registered");
                let val_ty = ctx.var_table.get(var).ty.clone();
                let mut ir_value = expressions::lower_body(ctx, value);
                statements::coerce_literal_to_sized(&mut ir_value, &val_ty, ctx.env);
                let kind = classify_top_let_kind(&ir_value);
                let tl_def_id = ctx.def_map.get(&sym(name)).copied();
                top_lets.push(IrTopLet { var, ty: val_ty, value: ir_value, kind, mutable: *mutable, doc, blank_lines_before: blank_lines, def_id: tl_def_id });
            }
            ast::Decl::TestWhereDef { .. } => {}
            ast::Decl::Test { body, where_clauses, .. } => {
                let cases: Vec<_> = where_clauses.iter()
                    .filter_map(|wc| match wc { ast::TestWhere::Case { bindings, .. } => Some(bindings.clone()), _ => None })
                    .collect();
                let mut top_binds: Vec<_> = file_test_wheres.clone();
                top_binds.extend(where_clauses.iter()
                    .filter(|wc| !matches!(wc, ast::TestWhere::Case { .. }))
                    .cloned());
                if cases.is_empty() {
                    let ir_name = test_names.next().expect("test_fn_names enumerates every test");
                    let test_fn = lower_test_with_where(ctx, &ir_name, body, &top_binds);
                    functions.push(test_fn);
                } else {
                    for case_binds in &cases {
                        let ir_name = test_names.next().expect("test_fn_names enumerates every case");
                        let mut merged = top_binds.clone();
                        merged.extend(case_binds.iter().cloned());
                        let test_fn = lower_test_with_where(ctx, &ir_name, body, &merged);
                        functions.push(test_fn);
                    }
                }
            }
            _ => {}
        }
    }
}

fn append_auto_derives(ctx: &mut LowerCtx, type_decls: &[IrTypeDecl], functions: &mut Vec<IrFunction>) {
    let mut auto_derived = generate_auto_derives(ctx, type_decls, functions);
    for f in &mut auto_derived {
        f.attrs.push(ast::Attribute { name: sym("derived"), args: vec![], span: None });
    }
    functions.extend(auto_derived);
}

fn build_ir_program(mut ctx: LowerCtx, functions: Vec<IrFunction>, top_lets: Vec<IrTopLet>, type_decls: Vec<IrTypeDecl>, env: &TypeEnv) -> IrProgram {
    let effect_fn_names: std::collections::HashSet<almide_base::intern::Sym> = env.functions.iter()
        .filter(|(_, sig)| sig.is_effect)
        .map(|(name, _)| *name)
        .collect();

    let mut functions = functions;
    let mut effect_fn_names = effect_fn_names;
    if let Some(dispatch) = calls::abort_site_dispatcher(&mut ctx) {
        ctx.synthesized_fns.push(dispatch);
    }
    for f in functions.iter().chain(&ctx.synthesized_fns) {
        if f.is_effect {
            effect_fn_names.insert(f.name);
        }
    }
    functions.append(&mut ctx.synthesized_fns);
    let operator_requirements = operator_requirement_targets(&mut ctx, env);
    let declared_reprs = if ctx.current_module.is_none() { ctx.declared_repr_table() } else { Default::default() };
    let mut program = IrProgram { functions, top_lets, type_decls, var_table: ctx.var_table, def_table: ctx.def_table, modules: Vec::new(), type_registry: crate::types::TypeConstructorRegistry::new(), effect_fn_names, effect_map: Default::default(), codegen_annotations: Default::default(), used_stdlib_modules: Default::default(), protocol_conformance_args: Default::default(), operator_requirements, declared_reprs };

    for td in &program.type_decls {
        let arity = td.generics.as_ref().map_or(0, |g| g.len());
        program.type_registry.register_user_type(&*td.name, arity);
    }
    for (ty, protos) in &env.type_protocol_args {
        for (proto, args) in protos {
            program.protocol_conformance_args.insert((*ty, *proto), args.clone());
        }
    }

    program
}

fn operator_requirement_targets(
    ctx: &mut LowerCtx, env: &TypeEnv,
) -> std::collections::HashMap<(almide_base::intern::Sym, almide_base::intern::Sym), CallTarget> {
    use crate::canonicalize::protocols::{NEG_REQUIREMENT, OPERATOR_REQUIREMENTS, ORDER_REQUIREMENT};
    let methods: Vec<&str> = OPERATOR_REQUIREMENTS.iter().map(|(_, m)| *m)
        .chain([NEG_REQUIREMENT, ORDER_REQUIREMENT])
        .collect();
    let required_ops = |name: &str| -> Vec<&str> {
        let bare = name.rsplit_once('.').map_or(name, |(_, b)| b);
        let protos: Vec<&almide_base::intern::Sym> = [name, bare].iter()
            .filter_map(|n| env.type_protocols.get(&sym(n)))
            .flatten()
            .collect();
        methods.iter().copied().filter(|m| protos.iter().any(|p| {
            env.protocols.get(*p).is_some_and(|d| d.methods.iter().any(|x| x.name.as_str() == *m))
        })).collect()
    };
    let mut names: Vec<(almide_base::intern::Sym, Vec<&str>)> = env.type_protocols.keys()
        .filter_map(|n| { let ops = required_ops(n.as_str()); (!ops.is_empty()).then_some((*n, ops)) })
        .collect();
    names.sort_by(|a, b| a.0.as_str().cmp(b.0.as_str()));
    let mut out = std::collections::HashMap::new();
    for (name, ops) in names {
        let ty = Ty::Named(name, Default::default());
        for method in &ops {
            let Some(target) = expressions::requirement_call_target(ctx, &ty, method) else { continue };
            let bare = name.as_str().rsplit_once('.').map_or(name.as_str(), |(_, b)| b);
            out.insert((name, sym(method)), target.clone());
            out.entry((sym(bare), sym(method))).or_insert(target);
        }
    }
    out
}

fn finalize_ir_program(program: &mut IrProgram, env: &TypeEnv, annotated_result_vars: &std::collections::HashSet<VarId>) {
    compute_use_counts(program);
    let own: std::collections::HashMap<String, Vec<usize>> = program.functions.iter()
        .filter(|f| !f.mutated_params.is_empty())
        .map(|f| (f.name.as_str().to_string(), f.mutated_params.clone()))
        .collect();
    let callee_mut = |t: &CallTarget| -> Option<Vec<usize>> {
        let (key, sig_key) = match t {
            CallTarget::Module { module, func, .. } => {
                if almide_lang::stdlib_info::is_bundled_module(module.as_str()) {
                    return almide_ir::mut_args::stdlib_mut_positions(module.as_str(), func.as_str());
                }
                (None, format!("{}.{}", module.as_str(), func.as_str()))
            }
            CallTarget::Named { name } => (Some(name.as_str()), almide_ir::user_fn_source_name(name.as_str()).to_string()),
            _ => return None,
        };
        key.and_then(|k| own.get(k).cloned()).or_else(|| {
            env.functions.get(&almide_base::intern::sym(&sig_key))
                .map(|s| s.mut_params.clone())
                .filter(|m| !m.is_empty())
        })
    };
    almide_ir::demote_unused_mut_with(program, &callee_mut);

    resolve_inference_typevars(program);

    auto_try::insert_auto_try(program, annotated_result_vars);

    program.used_stdlib_modules = collect_stdlib_modules(program);
}

include!("module_lowering.rs");
include!("test_lowering.rs");
include!("fallible_tail.rs");
