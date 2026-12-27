use almide_base::intern::sym;
use almide_ir::meter_plan::{meter_plan, program_has_regions, MeterPlan, INLINED_CALLBACK_MODULES};
use almide_ir::visit_mut::{walk_expr_mut, IrMutVisitor};
use almide_ir::*;
use almide_lang::types::constructor::TypeConstructorId as C;
use almide_lang::types::Ty;
use std::collections::HashSet;
use super::pass::{NanoPass, PassResult, Target};

#[derive(Debug)]
pub struct MeterChargePass;

impl NanoPass for MeterChargePass {
    fn name(&self) -> &str { "MeterCharge" }
    fn targets(&self) -> Option<Vec<Target>> { Some(vec![Target::Rust]) }

    fn run_before(&self) -> Vec<&'static str> {
        vec![
            "PatternLiteralGuard", "ResolveCalls", "RegionWindow", "BoxDeref", "LICM",
            "EggSaturation", "MatrixShapeSpec", "ConstFold", "IntrinsicLowering", "BorrowInsertion",
        ]
    }

    fn run(&self, mut program: IrProgram, _target: Target) -> PassResult {
        if !program.codegen_annotations.meter_in_codegen || !program_has_regions(&program) {
            return PassResult { program, changed: false };
        }
        let registry = registry_impl_names();
        let plan = meter_plan(&program, &registry);
        let decls = program.type_decls.clone();
        let mut loops = HashSet::new();
        let IrProgram { functions, modules, .. } = &mut program;
        for f in functions.iter_mut().filter(|f| !f.is_test) {
            meter_fn(f, &plan, &decls, &mut loops);
        }
        for f in modules.iter_mut().flat_map(|m| m.functions.iter_mut()) {
            if plan.user.contains(f.name.as_str()) {
                meter_fn(f, &plan, &decls, &mut loops);
            }
        }
        program.codegen_annotations.metered_loop_vars = loops;
        PassResult { program, changed: true }
    }
}

fn registry_impl_names() -> HashSet<&'static str> {
    almide_lang::self_host_registry::self_host_runtime()
        .iter()
        .flat_map(|(_, maps)| maps.iter().map(|(impl_fn, _)| *impl_fn))
        .collect()
}

fn meter_fn(f: &mut IrFunction, plan: &MeterPlan, decls: &[IrTypeDecl], loops: &mut HashSet<VarId>) {
    if !f.extern_attrs.is_empty() || matches!(f.body.kind, IrExprKind::Hole) {
        return;
    }
    let active = !f.is_effect;
    Metering { active, loops }.visit_expr_mut(&mut f.body);
    let name = f.name.as_str();
    if active && plan.user.contains(name) && !plan.exempt.contains(name) {
        prepend(&mut f.body, tick());
    }
    if almide_ir::runtime_use::is_metered_region(name) {
        land_cuts(&mut f.body, zero_of(&f.ret_ty, decls, 0));
    }
}

/// The region's own fn is where a cut lands. With no value to hand back for a
/// cut, the region runs to its end and only its verdict says it was cut.
fn land_cuts(body: &mut IrExpr, unread: Option<IrExpr>) {
    let (ty, span) = (body.ty.clone(), body.span);
    let mut args = vec![(sym("b"), std::mem::take(body))];
    let template = match unread {
        Some(z) => {
            args.push((sym("z"), z));
            "__almd_meter_region(|| {b}, || {z})"
        }
        None => "__almd_meter_uncut(|| {b})",
    };
    *body = IrExpr { kind: IrExprKind::InlineRust { template: template.to_string(), args }, ty, span, def_id: None };
}

fn tick() -> IrStmt {
    let kind = IrExprKind::InlineRust { template: "__almd_meter_tick(1)".to_string(), args: Vec::new() };
    stmt_of(IrExpr { kind, ty: Ty::Unit, span: None, def_id: None })
}

struct Metering<'a> {
    active: bool,
    loops: &'a mut HashSet<VarId>,
}

impl IrMutVisitor for Metering<'_> {
    fn visit_expr_mut(&mut self, e: &mut IrExpr) {
        if matches!(e.kind, IrExprKind::Lambda { .. }) {
            return self.visit_lambda(e, false);
        }
        if let Some(args) = inline_callback_args(e) {
            for a in args.iter_mut() {
                match a.kind {
                    IrExprKind::Lambda { .. } => self.visit_lambda(a, true),
                    _ => self.visit_expr_mut(a),
                }
            }
            return;
        }
        walk_expr_mut(self, e);
        if self.active {
            self.charge_site(e);
        }
    }
}

fn inline_callback_args(e: &mut IrExpr) -> Option<&mut Vec<IrExpr>> {
    match &mut e.kind {
        IrExprKind::Call { target: CallTarget::Module { module, .. }, args, .. }
            if INLINED_CALLBACK_MODULES.contains(&module.as_str()) => Some(args),
        _ => None,
    }
}

impl Metering<'_> {
    fn visit_lambda(&mut self, e: &mut IrExpr, inline: bool) {
        let Ty::Fn { is_effect, .. } = &e.ty else {
            return walk_expr_mut(self, e);
        };
        let outer = std::mem::replace(&mut self.active, !*is_effect);
        walk_expr_mut(self, e);
        if let (true, false, IrExprKind::Lambda { body, .. }) = (self.active, inline, &mut e.kind) {
            prepend(&mut **body, tick());
        }
        self.active = outer;
    }

    fn charge_site(&mut self, e: &mut IrExpr) {
        match &mut e.kind {
            IrExprKind::While { cond, .. } => prepend(&mut **cond, tick()),
            IrExprKind::ForIn { var, .. } => {
                self.loops.insert(*var);
            }
            IrExprKind::BinOp { op: BinOp::ConcatStr, .. } => {
                let concat = std::mem::take(e);
                let (ty, span) = (concat.ty.clone(), concat.span);
                let template = "{ let __almd_s = {e}; __almd_meter_tick_len(__almd_s.len()); __almd_s }".to_string();
                *e = IrExpr { kind: IrExprKind::InlineRust { template, args: vec![(sym("e"), concat)] }, ty, span, def_id: None };
            }
            _ => {}
        }
    }
}

fn stmt_of(expr: IrExpr) -> IrStmt {
    let span = expr.span;
    IrStmt { kind: IrStmtKind::Expr { expr }, span }
}

fn prepend(e: &mut IrExpr, stmt: IrStmt) {
    let inner = std::mem::take(e);
    let (ty, span) = (inner.ty.clone(), inner.span);
    *e = IrExpr { kind: IrExprKind::Block { stmts: vec![stmt], expr: Some(Box::new(inner)) }, ty, span, def_id: None };
}

fn zero_of(ty: &Ty, decls: &[IrTypeDecl], depth: u32) -> Option<IrExpr> {
    if depth > 8 {
        return None;
    }
    let kind = match ty {
        Ty::Int => IrExprKind::LitInt { value: 0 },
        Ty::Float => IrExprKind::LitFloat { value: 0.0 },
        Ty::Bool => IrExprKind::LitBool { value: false },
        Ty::String => IrExprKind::LitStr { value: String::new() },
        Ty::Unit => IrExprKind::Unit,
        Ty::Applied(C::List, _) => IrExprKind::List { elements: Vec::new() },
        Ty::Applied(C::Option, _) => IrExprKind::OptionNone,
        Ty::Applied(C::Map, _) => IrExprKind::EmptyMap,
        Ty::Applied(C::Result, a) => IrExprKind::ResultOk { expr: Box::new(zero_of(a.first()?, decls, depth + 1)?) },
        Ty::Tuple(ts) => IrExprKind::Tuple { elements: zeros_of(ts, decls, depth)? },
        Ty::Named(name, args) if args.is_empty() => return named_zero(ty, *name, decls, depth),
        _ => return None,
    };
    Some(IrExpr { kind, ty: ty.clone(), span: None, def_id: None })
}

fn zeros_of(ts: &[Ty], decls: &[IrTypeDecl], depth: u32) -> Option<Vec<IrExpr>> {
    ts.iter().map(|t| zero_of(t, decls, depth + 1)).collect()
}

fn named_zero(ty: &Ty, name: almide_base::intern::Sym, decls: &[IrTypeDecl], depth: u32) -> Option<IrExpr> {
    let decl = decls.iter().find(|d| d.name == name && d.generics.as_ref().is_none_or(|g| g.is_empty()))?;
    let kind = match &decl.kind {
        IrTypeDeclKind::Alias { target } => return zero_of(target, decls, depth + 1),
        IrTypeDeclKind::Record { fields } => {
            let fields = fields.iter().map(|f| Some((f.name, zero_of(&f.ty, decls, depth + 1)?))).collect::<Option<Vec<_>>>()?;
            IrExprKind::Record { name: None, fields }
        }
        IrTypeDeclKind::Variant { cases, .. } => {
            let (ctor, args) = cases.iter().find_map(|c| match &c.kind {
                IrVariantKind::Unit => Some((c.name, Vec::new())),
                IrVariantKind::Tuple { fields } => Some((c.name, zeros_of(fields, decls, depth)?)),
                IrVariantKind::Record { .. } => None,
            })?;
            IrExprKind::Call { target: CallTarget::Named { name: ctor }, args, type_args: Vec::new() }
        }
    };
    Some(IrExpr { kind, ty: ty.clone(), span: None, def_id: None })
}
