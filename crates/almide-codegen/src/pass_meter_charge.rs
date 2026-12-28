use almide_base::intern::sym;
use almide_ir::meter_plan::{is_library_module, meter_plan, program_has_regions, MeterPlan, INLINED_CALLBACK_MODULES};
use almide_ir::visit_mut::{walk_expr_mut, IrMutVisitor};
use almide_ir::*;
use almide_lang::types::Ty;
use std::collections::HashSet;
use super::pass::{NanoPass, PassResult, Target};
use super::meter_landing::land_cuts;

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
        let mut loops = HashSet::new();
        let IrProgram { functions, modules, var_table, .. } = &mut program;
        for f in functions.iter_mut().filter(|f| !f.is_test) {
            meter_fn(f, &plan, &mut loops);
        }
        land_cuts(functions, var_table);
        for m in modules.iter_mut().filter(|m| !is_library_module(m.name.as_str())) {
            for f in m.functions.iter_mut().filter(|f| plan.user.contains(f.name.as_str())) {
                meter_fn(f, &plan, &mut loops);
            }
            land_cuts(&mut m.functions, var_table);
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

fn meter_fn(f: &mut IrFunction, plan: &MeterPlan, loops: &mut HashSet<VarId>) {
    if !f.extern_attrs.is_empty() || matches!(f.body.kind, IrExprKind::Hole) {
        return;
    }
    let io = plan.inside_io.contains(f.name.as_str());
    let active = !f.is_effect || io;
    Metering { active, io: !plan.inside_io.is_empty(), loops }.visit_expr_mut(&mut f.body);
    let name = f.name.as_str();
    if active && plan.user.contains(name) && !plan.exempt.contains(name) {
        prepend(&mut f.body, tick());
    }
}

fn tick() -> IrStmt {
    let kind = IrExprKind::InlineRust { template: "__almd_meter_tick(1)".to_string(), args: Vec::new() };
    stmt_of(IrExpr { kind, ty: Ty::Unit, span: None, def_id: None })
}

fn before_a_wait() -> IrStmt {
    let kind = IrExprKind::InlineRust { template: "__almd_wait_before()".to_string(), args: Vec::new() };
    stmt_of(IrExpr { kind, ty: Ty::Unit, span: None, def_id: None })
}

struct Metering<'a> {
    active: bool,
    io: bool,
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
        } else {
            walk_expr_mut(self, e);
        }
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
        let outer = std::mem::replace(&mut self.active, !*is_effect || self.io);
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
            IrExprKind::Call { target: CallTarget::Module { module, func, .. }, .. }
                if self.io && runtime_use::starts_within_a_deadline(module.as_str(), func.as_str()) =>
            {
                if e.ty == Ty::Never {
                    return prepend(e, before_a_wait());
                }
                let call = std::mem::take(e);
                let (ty, span) = (call.ty.clone(), call.span);
                let template = "{ __almd_wait_before(); let __almd_r = {e}; __almd_wait_after(); __almd_r }".to_string();
                *e = IrExpr { kind: IrExprKind::InlineRust { template, args: vec![(sym("e"), call)] }, ty, span, def_id: None };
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
