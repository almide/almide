use std::collections::HashSet;
use almide_ir::*;
use almide_ir::visit::{walk_stmt, IrVisitor};
use almide_base::intern::{Sym, sym};
use super::pass::{NanoPass, PassResult, Postcondition, Target};
use super::pass_rust_lowering_stmts::rewrite_stmts_in_expr;

#[derive(Debug)]
pub struct RustLoweringPass;

impl NanoPass for RustLoweringPass {
    fn name(&self) -> &str { "RustLowering" }
    fn targets(&self) -> Option<Vec<Target>> { Some(vec![Target::Rust]) }

    fn depends_on(&self) -> Vec<&'static str> { vec!["CloneInsertion", "StdlibLowering"] }
    fn run_before(&self) -> Vec<&'static str> { vec!["FanLowering"] }
    fn postconditions(&self) -> Vec<Postcondition> { vec![Postcondition::Custom(verify_push_targets_are_places)] }

    fn run(&self, mut program: IrProgram, _target: Target) -> PassResult {
        let mut changed = false;
        if lower_flat_map_arrays(&mut program) { changed = true; }
        if route_static_closure_twins(&mut program) { changed = true; }
        if super::pass_fan_lowering::route_send_free_twins(&mut program) { changed = true; }
        if super::pass_rust_lowering_fan::route_fan_parallel(&mut program) { changed = true; }
        if box_closures_program(&mut program) { changed = true; }
        if rebox_var_thunk_lists(&mut program) { changed = true; }
        let shared = collect_assign_exempt_vars(&program);
        if apply_rewrite_stmts_program(&mut program, &shared) { changed = true; }
        PassResult { program, changed }
    }
}

fn collect_assign_exempt_vars(program: &IrProgram) -> HashSet<VarId> {
    let mut shared: HashSet<VarId> = program.codegen_annotations.shared_mut_vars.clone();
    for tl in &program.top_lets {
        if tl.mutable { shared.insert(tl.var); }
    }
    for m in &program.modules {
        for tl in &m.top_lets {
            if tl.mutable { shared.insert(tl.var); }
        }
    }
    shared
}

/// Postcondition (#2186, the #501 island): after the rewrite, every
/// `xs.push(v)` STATEMENT writes a var that is a direct Rust place. A push
/// whose object is one of [`collect_assign_exempt_vars`] would render as
/// `xs.get().push(v)` / `UPPER.with(|c| (**c.borrow()).clone()).push(v)` —
/// a write onto a discarded clone that rustc accepts and the program never
/// sees. The allowlist keeps such vars as `Assign`; this check is the
/// IR-level witness that it did, independent of the rewrite's own guard.
pub fn verify_push_targets_are_places(program: &IrProgram) -> Vec<String> {
    struct PushTargets<'a> {
        exempt: &'a HashSet<VarId>,
        vt: &'a VarTable,
        out: Vec<String>,
    }
    impl IrVisitor for PushTargets<'_> {
        fn visit_stmt(&mut self, stmt: &IrStmt) {
            if let IrStmtKind::Expr { expr } = &stmt.kind
                && let IrExprKind::Call { target: CallTarget::Method { object, method }, .. } = &expr.kind
                && method.as_str() == "push"
                && let IrExprKind::Var { id } = &object.kind
                && self.exempt.contains(id)
            {
                let name = self.vt.entries.get(id.0 as usize).map_or("?", |v| v.name.as_str());
                self.out.push(format!(
                    "RustLowering: `{name}.push(..)` targets a shared cell / mutable top-let — the write would land on a discarded clone (#501)"
                ));
            }
            walk_stmt(self, stmt);
        }
    }
    let exempt = collect_assign_exempt_vars(program);
    let mut check = PushTargets { exempt: &exempt, vt: &program.var_table, out: Vec::new() };
    let bodies = program.functions.iter().map(|f| &f.body)
        .chain(program.top_lets.iter().map(|tl| &tl.value))
        .chain(program.modules.iter().flat_map(|m| m.functions.iter().map(|f| &f.body)))
        .chain(program.modules.iter().flat_map(|m| m.top_lets.iter().map(|tl| &tl.value)));
    for body in bodies {
        check.visit_expr(body);
    }
    check.out
}

fn apply_rewrite_stmts_program(program: &mut IrProgram, shared: &HashSet<VarId>) -> bool {
    let mut changed = false;
    let IrProgram { functions, top_lets, modules, var_table, .. } = program;
    for func in functions.iter_mut() {
        if rewrite_stmts_in_expr(&mut func.body, var_table, shared) { changed = true; }
    }
    for tl in top_lets.iter_mut() {
        if rewrite_stmts_in_expr(&mut tl.value, var_table, shared) { changed = true; }
    }
    for module in modules.iter_mut() {
        for func in module.functions.iter_mut() {
            if rewrite_stmts_in_expr(&mut func.body, var_table, shared) { changed = true; }
        }
    }
    changed
}

fn box_closures_program(program: &mut IrProgram) -> bool {
    let mut changed = false;
    for f in program.functions.iter_mut() {
        let body = std::mem::replace(&mut f.body, unit_ir());
        f.body = box_closures_expr(body, true, &mut changed);
    }
    for tl in program.top_lets.iter_mut() {
        let v = std::mem::replace(&mut tl.value, unit_ir());
        tl.value = box_closures_expr(v, true, &mut changed);
    }
    for m in program.modules.iter_mut() {
        for f in m.functions.iter_mut() {
            let body = std::mem::replace(&mut f.body, unit_ir());
            f.body = box_closures_expr(body, true, &mut changed);
        }
        for tl in m.top_lets.iter_mut() {
            let v = std::mem::replace(&mut tl.value, unit_ir());
            tl.value = box_closures_expr(v, true, &mut changed);
        }
    }
    changed
}

fn unit_ir() -> IrExpr {
    IrExpr { kind: IrExprKind::Unit, ty: almide_lang::types::Ty::Unit, span: None, def_id: None }
}

const FLAT_MAP_ARRAY_MAX_ARITY: usize = 8;

fn lower_flat_map_arrays(program: &mut IrProgram) -> bool {
    use almide_ir::visit_mut::{IrMutVisitor, walk_expr_mut};

    struct Lower { changed: bool }
    impl IrMutVisitor for Lower {
        fn visit_expr_mut(&mut self, expr: &mut IrExpr) {
            walk_expr_mut(self, expr);
            if try_flat_map_array(expr) { self.changed = true; }
        }
    }

    let mut l = Lower { changed: false };
    for f in program.functions.iter_mut() { l.visit_expr_mut(&mut f.body); }
    for tl in program.top_lets.iter_mut() { l.visit_expr_mut(&mut tl.value); }
    for m in program.modules.iter_mut() {
        for f in m.functions.iter_mut() { l.visit_expr_mut(&mut f.body); }
        for tl in m.top_lets.iter_mut() { l.visit_expr_mut(&mut tl.value); }
    }
    l.changed
}

fn static_closure_twin(symbol: &str) -> Option<&'static str> {
    match symbol {
        "almide_rt_map_upsert" => Some("almide_rt_map_upsert_fn"),
        _ => None,
    }
}

pub(super) fn is_closure_literal(e: &IrExpr) -> bool {
    match &e.kind {
        IrExprKind::Lambda { .. } | IrExprKind::FnRef { .. } => true,
        IrExprKind::Block { expr: Some(tail), .. } => is_closure_literal(tail),
        _ => false,
    }
}

fn route_static_closure_twins(program: &mut IrProgram) -> bool {
    use almide_ir::visit_mut::{IrMutVisitor, walk_expr_mut};

    struct Route { changed: bool }
    impl IrMutVisitor for Route {
        fn visit_expr_mut(&mut self, expr: &mut IrExpr) {
            walk_expr_mut(self, expr);
            let IrExprKind::RuntimeCall { symbol, args } = &mut expr.kind else { return };
            let Some(twin) = static_closure_twin(symbol.as_str()) else { return };
            if args.last().is_some_and(is_closure_literal) {
                *symbol = sym(twin);
                self.changed = true;
            }
        }
    }

    let mut r = Route { changed: false };
    for f in program.functions.iter_mut() { r.visit_expr_mut(&mut f.body); }
    for tl in program.top_lets.iter_mut() { r.visit_expr_mut(&mut tl.value); }
    for m in program.modules.iter_mut() {
        for f in m.functions.iter_mut() { r.visit_expr_mut(&mut f.body); }
        for tl in m.top_lets.iter_mut() { r.visit_expr_mut(&mut tl.value); }
    }
    r.changed
}

fn try_flat_map_array(expr: &mut IrExpr) -> bool {
    let IrExprKind::RuntimeCall { symbol, args } = &mut expr.kind else { return false };
    if symbol.as_str() != "almide_rt_list_flat_map" || args.len() != 2 { return false; }
    let Some(IrExpr { kind: IrExprKind::Lambda { body, .. }, .. }) = args.get_mut(1) else { return false };
    if !rewrite_tail_list_to_array(body) { return false; }
    *symbol = sym("almide_rt_list_flat_map_arr");
    true
}

pub(crate) fn rewrite_tail_list_to_array(e: &mut IrExpr) -> bool {
    match &mut e.kind {
        IrExprKind::Block { expr: Some(tail), .. } => return rewrite_tail_list_to_array(tail),
        IrExprKind::List { elements } => {
            let arity = elements.len();
            if arity == 0 || arity > FLAT_MAP_ARRAY_MAX_ARITY { return false; }
            let template = format!(
                "[{}]",
                (0..arity).map(|i| format!("{{e{}}}", i)).collect::<Vec<_>>().join(", "),
            );
            let named: Vec<(Sym, IrExpr)> = std::mem::take(elements).into_iter()
                .enumerate()
                .map(|(i, el)| (sym(&format!("e{}", i)), el))
                .collect();
            e.kind = IrExprKind::InlineRust { template, args: named };
            true
        }
        _ => false,
    }
}

fn unbox_consumed(e: &mut IrExpr) -> bool {
    match &mut e.kind {
        IrExprKind::RcWrap { expr, .. }
            if matches!(&expr.kind, IrExprKind::Lambda { .. } | IrExprKind::FnRef { .. }) =>
        {
            let inner = std::mem::replace(expr.as_mut(), unit_ir());
            *e = inner;
            true
        }
        IrExprKind::Block { expr: Some(tail), .. } => unbox_consumed(tail),
        _ => false,
    }
}

fn fan_method(expr: &IrExpr) -> Option<String> {
    match &expr.kind {
        IrExprKind::Call { target: CallTarget::Module { module, func, .. }, .. }
            if module.as_str() == "fan" => Some(func.as_str().to_string()),
        IrExprKind::RuntimeCall { symbol, .. } =>
            symbol.as_str().strip_prefix("almide_rt_fan_").map(str::to_string),
        _ => None,
    }
}

fn rebox_var_thunk_lists(program: &mut IrProgram) -> bool {
    use almide_ir::visit::{IrVisitor, walk_expr};
    use almide_ir::visit_mut::{IrMutVisitor, walk_stmt_mut};
    use std::collections::HashSet;

    fn fan_list_var(e: &IrExpr) -> Option<u32> {
        let (func, args) = match &e.kind {
            IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. }
                if module.as_str() == "fan" => (func.as_str().to_string(), args),
            IrExprKind::Call { target: CallTarget::Named { name }, args, .. }
                if name.as_str().starts_with("almide_rt_fan_") =>
                (name.as_str().trim_start_matches("almide_rt_fan_").to_string(), args),
            _ => return None,
        };
        if matches!(func.as_str(), "race" | "any" | "settle") {
            if let Some(IrExpr { kind: IrExprKind::Var { id }, .. }) = args.first() {
                return Some(id.0);
            }
        }
        None
    }

    struct Collect { vars: HashSet<u32> }
    impl IrVisitor for Collect {
        fn visit_expr(&mut self, e: &IrExpr) {
            if let Some(id) = fan_list_var(e) { self.vars.insert(id); }
            walk_expr(self, e);
        }
    }
    let mut c = Collect { vars: HashSet::new() };
    for func in &program.functions { c.visit_expr(&func.body); }
    for m in &program.modules { for func in &m.functions { c.visit_expr(&func.body); } }
    if c.vars.is_empty() { return false; }

    struct Rebox { vars: HashSet<u32>, changed: bool }
    impl IrMutVisitor for Rebox {
        fn visit_stmt_mut(&mut self, stmt: &mut IrStmt) {
            if let IrStmtKind::Bind { var, value, .. } = &mut stmt.kind {
                if self.vars.contains(&var.0) {
                    if let IrExprKind::List { elements } = &mut value.kind {
                        for el in elements.iter_mut() {
                            self.changed |= box_fan_thunk(el, FnBox::BoxSendSync);
                        }
                    }
                }
            }
            walk_stmt_mut(self, stmt);
        }
    }
    let mut r = Rebox { vars: c.vars, changed: false };
    for func in &mut program.functions { r.visit_expr_mut(&mut func.body); }
    for m in &mut program.modules { for func in &mut m.functions { r.visit_expr_mut(&mut func.body); } }
    r.changed
}

fn box_fan_thunk_list(arg: &mut IrExpr, to: FnBox) -> bool {
    if let IrExprKind::List { elements } = &mut arg.kind {
        let mut c = false;
        for el in elements.iter_mut() { c |= box_fan_thunk(el, to); }
        return c;
    }
    false
}

fn box_fan_thunk(slot: &mut IrExpr, to: FnBox) -> bool {
    match &mut slot.kind {
        IrExprKind::Block { expr: Some(tail), .. } => return box_fan_thunk(tail, to),
        IrExprKind::RcWrap { wrap, .. } => {
            if *wrap != to { *wrap = to; return true; }
            return false;
        }
        IrExprKind::Lambda { .. } | IrExprKind::FnRef { .. } => {  }
        _ => return false,
    }
    let inner = std::mem::replace(slot, unit_ir());
    let fn_ty = inner.ty.clone();
    *slot = IrExpr {
        ty: fn_ty.clone(),
        span: inner.span,
        kind: IrExprKind::RcWrap { expr: Box::new(inner), cast_ty: Some(Box::new(fn_ty)), wrap: to },
        def_id: None,
    };
    true
}

fn box_closures_expr(expr: IrExpr, box_here: bool, changed: &mut bool) -> IrExpr {
    if let IrExprKind::Borrow { expr: inner, mutable: false, .. } = &expr.kind
        && matches!(inner.kind, IrExprKind::Lambda { .. })
    {
        let IrExpr { kind, ty, span, def_id } = expr;
        let IrExprKind::Borrow { expr: inner, as_str, mutable } = kind else { unreachable!("matched above") };
        let lambda = inner.map_children(&mut |c| box_closures_expr(c, box_here, changed));
        return IrExpr { kind: IrExprKind::Borrow { expr: Box::new(lambda), as_str, mutable }, ty, span, def_id };
    }
    let mut e = expr.map_children(&mut |c| box_closures_expr(c, box_here, changed));
    if box_here && box_node(&mut e) { *changed = true; }
    e
}

fn box_node(expr: &mut IrExpr) -> bool {
    if let Some(result) = try_box_closure_literal(expr) { return result; }
    if let Some(result) = try_box_fan_thunks(expr) { return result; }
    box_node_unbox_consumed(expr)
}

fn try_box_closure_literal(expr: &mut IrExpr) -> Option<bool> {
    use almide_lang::types::Ty;
    let node_ty = expr.ty.clone();
    if matches!(&expr.kind, IrExprKind::Lambda { .. } | IrExprKind::FnRef { .. })
        && matches!(&node_ty, Ty::Fn { .. })
    {
        return Some(box_closure_value(expr, &node_ty));
    }
    None
}

fn try_box_fan_thunks(expr: &mut IrExpr) -> Option<bool> {
    let method = fan_method(expr)?;
    let args = match &mut expr.kind {
        IrExprKind::Call { args, .. } | IrExprKind::RuntimeCall { args, .. } => args,
        _ => return Some(false),
    };
    Some(match method.as_str() {
        "race" | "settle" => args.first_mut()
            .map(|a| box_fan_thunk_list(a, FnBox::BoxSendSync))
            .unwrap_or(false),
        "any" => args.first_mut()
            .map(|a| box_fan_thunk_list(a, FnBox::Box))
            .unwrap_or(false),
        "map" | "any_map" => args.get_mut(1)
            .map(|f| box_fan_thunk(f, FnBox::Rc))
            .unwrap_or(false),
        "map_par" | "map_wait" => args.get_mut(1)
            .map(unbox_fan_thunk)
            .unwrap_or(false),
        _ => false,
    })
}

fn unbox_fan_thunk(slot: &mut IrExpr) -> bool {
    match &mut slot.kind {
        IrExprKind::Block { expr: Some(tail), .. } => unbox_fan_thunk(tail),
        _ => unbox_consumed(slot),
    }
}

fn box_node_unbox_consumed(expr: &mut IrExpr) -> bool {
    match &mut expr.kind {
        IrExprKind::IterChain { steps, collector, .. } => {
            let mut c = false;
            for step in steps.iter_mut() {
                match step {
                    IterStep::Map { lambda } | IterStep::Filter { lambda }
                    | IterStep::FlatMap { lambda } | IterStep::FilterMap { lambda } => {
                        c |= unbox_consumed(lambda);
                    }
                    IterStep::Take { .. } | IterStep::Enumerate => {}
                }
            }
            match collector {
                IterCollector::Fold { lambda, .. } | IterCollector::Any { lambda }
                | IterCollector::All { lambda } | IterCollector::Find { lambda }
                | IterCollector::Count { lambda } | IterCollector::FindIndex { lambda }
                | IterCollector::FindMap { lambda } => c |= unbox_consumed(lambda),
                IterCollector::Collect | IterCollector::Sum { .. } | IterCollector::Len => {}
            }
            c
        }
        IrExprKind::Call { target: CallTarget::Named { name }, args, .. }
            if crate::generated::runtime_fn_modes::takes_raw_fn_last_arg(name.as_str()) =>
        {
            args.last_mut().map(fill_raw_fn_slot).unwrap_or(false)
        }
        IrExprKind::RuntimeCall { symbol, args }
            if crate::generated::runtime_fn_modes::takes_raw_fn_last_arg(symbol.as_str()) =>
        {
            args.last_mut().map(fill_raw_fn_slot).unwrap_or(false)
        }
        _ => false,
    }
}

fn fill_raw_fn_slot(slot: &mut IrExpr) -> bool {
    if unbox_consumed(slot) {
        return true;
    }
    if is_closure_literal(slot)
        || !matches!(slot.ty, almide_lang::types::Ty::Fn { .. })
        || matches!(slot.kind, IrExprKind::Borrow { .. })
    {
        return false;
    }
    let (ty, span) = (slot.ty.clone(), slot.span);
    let value = match std::mem::replace(slot, unit_ir()) {
        IrExpr { kind: IrExprKind::Clone { expr }, .. } => *expr,
        v => v,
    };
    let deref = IrExpr { kind: IrExprKind::Deref { expr: Box::new(value) }, ty: ty.clone(), span, def_id: None };
    *slot = IrExpr {
        kind: IrExprKind::Borrow { expr: Box::new(deref), as_str: false, mutable: false },
        ty,
        span,
        def_id: None,
    };
    true
}

pub(super) fn box_closure_value(slot: &mut IrExpr, fn_ty: &almide_lang::types::Ty) -> bool {
    match &mut slot.kind {
        IrExprKind::If { then, else_, .. } => {
            let a = box_closure_value(then, fn_ty);
            let b = box_closure_value(else_, fn_ty);
            return a || b;
        }
        IrExprKind::Match { arms, .. } => {
            let mut c = false;
            for arm in arms.iter_mut() { c |= box_closure_value(&mut arm.body, fn_ty); }
            return c;
        }
        IrExprKind::Block { expr: Some(tail), .. } => {
            return box_closure_value(tail, fn_ty);
        }
        IrExprKind::Lambda { .. } | IrExprKind::FnRef { .. } => {  }
        _ => return false,
    }
    let inner = std::mem::replace(slot, unit_ir());
    *slot = IrExpr {
        ty: inner.ty.clone(),
        span: inner.span,
        kind: IrExprKind::RcWrap { expr: Box::new(inner), cast_ty: Some(Box::new(fn_ty.clone())), wrap: FnBox::Rc },
        def_id: None,
    };
    true
}
