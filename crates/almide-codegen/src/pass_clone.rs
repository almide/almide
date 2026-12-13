use std::collections::{HashSet, HashMap};
use std::rc::Rc;
use almide_ir::*;
use almide_base::Span;
use almide_lang::types::Ty;
use super::pass::{NanoPass, PassResult, Target};
use super::pass_clone_places::{insert_clones_index_access, insert_clones_map_access, insert_clones_member, map_insert_value_first};
use super::pass_clone_loops::{insert_clones_for_in, insert_clones_while, LoopMarks};
use super::use_kind::{ExplicitBorrows, Site, UseSites};

#[path = "pass_clone_calls.rs"]
mod calls;
use calls::{insert_clones_call, insert_clones_runtime_call};

#[derive(Debug)]
pub struct CloneInsertionPass;

impl NanoPass for CloneInsertionPass {
    fn name(&self) -> &str { "CloneInsertion" }

    fn targets(&self) -> Option<Vec<Target>> {
        Some(vec![Target::Rust])
    }

    fn depends_on(&self) -> Vec<&'static str> { vec!["BorrowInsertion", "CaptureClone", "TailCallOpt", "BoxDeref", "LICM"] }
    fn run_before(&self) -> Vec<&'static str> { vec!["MatchSubject", "StdlibLowering"] }

    fn run(&self, mut program: IrProgram, _target: Target) -> PassResult {
        let all_top_lets: HashSet<VarId> = program.top_lets.iter().chain(program.modules.iter().flat_map(|m| &m.top_lets)).map(|tl| tl.var).collect();
        let bound_by_ref: HashSet<VarId> = program.codegen_annotations.infer_binding_tys.iter().copied().collect();
        let IrProgram { functions, modules, var_table, .. } = &mut program;
        let mut ref_lets = HashSet::new();
        for f in functions.iter_mut().chain(modules.iter_mut().flat_map(|m| &mut m.functions)) {
            ref_lets.extend(super::pass_clone_head::rewrite(f, var_table, &all_top_lets));
            let by_ref: HashSet<VarId> = ref_lets.union(&bound_by_ref).copied().collect();
            ref_lets.extend(super::pass_clone_select::rewrite(f, var_table, &all_top_lets, &by_ref));
            super::pass_clone_projection::fold_bindings(&mut f.body);
        }
        program.codegen_annotations.infer_binding_tys.extend(ref_lets.iter().copied());
        compute_use_counts(&mut program);
        let top_let_vars: HashSet<VarId> = program.top_lets.iter().map(|tl| tl.var).collect();
        let syntactic = SyntacticCounts::of(&program.functions, &program.top_lets);

        let marks = CloneMarks {
            always: program.codegen_annotations.always_clone_vars.clone(),
            tco_owned: program.codegen_annotations.tco_owned_params.clone(),
            ref_lets,
        };
        let sets = ClassSets::split(&program.var_table, &top_let_vars, &syntactic.total, &marks);
        let mut loops = LoopMarks::default();
        rewrite_bodies(&mut program.functions, &mut program.top_lets, &syntactic, &sets, &marks, &mut loops);

        let IrProgram { modules, var_table, .. } = &mut program;
        for module in modules.iter_mut() {
            let module_top_lets: HashSet<VarId> = module.top_lets.iter().map(|tl| tl.var).collect();
            let module_syntactic = SyntacticCounts::of(&module.functions, &module.top_lets);
            let m_sets = ClassSets::split(var_table, &module_top_lets, &module_syntactic.total, &marks);
            rewrite_bodies(&mut module.functions, &mut module.top_lets, &module_syntactic, &m_sets, &marks, &mut loops);
        }
        program.codegen_annotations.borrowed_loop_vars = loops.borrowed;
        program.codegen_annotations.consumed_loop_vars = loops.consumed;
        program.codegen_annotations.infer_binding_tys.extend(loops.infer);
        PassResult { program, changed: true }
    }
}

struct SyntacticCounts {
    total: HashMap<VarId, u32>,
    fn_bodies: Vec<HashMap<VarId, u32>>,
    top_let_bodies: Vec<HashMap<VarId, u32>>,
}

impl SyntacticCounts {
    fn of(functions: &[IrFunction], top_lets: &[IrTopLet]) -> SyntacticCounts {
        let mut total = HashMap::new();
        let count = |body: &IrExpr, total: &mut HashMap<VarId, u32>| {
            let counts = count_syntactic(body);
            for (id, n) in &counts {
                *total.entry(*id).or_insert(0) += n;
            }
            counts
        };
        let fn_bodies = functions.iter().map(|f| count(&f.body, &mut total)).collect();
        let top_let_bodies = top_lets.iter().map(|tl| count(&tl.value, &mut total)).collect();
        SyntacticCounts { total, fn_bodies, top_let_bodies }
    }
}

struct CloneMarks {
    always: HashSet<VarId>,
    tco_owned: HashSet<VarId>,
    ref_lets: HashSet<VarId>,
}

struct ClassSets {
    always: HashSet<VarId>,
    eligible: HashSet<VarId>,
    bumped: HashSet<VarId>,
}

impl ClassSets {
    fn split(vt: &VarTable, top_let_vars: &HashSet<VarId>, syntactic: &HashMap<VarId, u32>, marks: &CloneMarks) -> ClassSets {
        let (always, eligible, bumped) = split_clone_ids(vt, top_let_vars, syntactic, &marks.always, &marks.tco_owned);
        ClassSets { always, eligible, bumped }
    }
}

struct BodyScope {
    always: HashSet<VarId>,
    eligible: HashSet<VarId>,
    bumped: HashSet<VarId>,
    remaining: HashMap<VarId, u32>,
}

impl BodyScope {
    fn narrow(mentioned: &HashMap<VarId, u32>, always: &HashSet<VarId>, eligible: &HashSet<VarId>, bumped: &HashSet<VarId>, total: &HashMap<VarId, u32>) -> BodyScope {
        let mut scope = BodyScope { always: HashSet::new(), eligible: HashSet::new(), bumped: HashSet::new(), remaining: HashMap::new() };
        for &id in mentioned.keys() {
            if always.contains(&id) {
                scope.always.insert(id);
                if bumped.contains(&id) {
                    scope.bumped.insert(id);
                }
            }
            if eligible.contains(&id) {
                scope.eligible.insert(id);
                scope.remaining.insert(id, total.get(&id).copied().unwrap_or(0));
            }
        }
        scope
    }
}

fn rewrite_bodies(functions: &mut [IrFunction], top_lets: &mut [IrTopLet], syntactic: &SyntacticCounts, sets: &ClassSets, marks: &CloneMarks, loops: &mut LoopMarks) {
    for (func, mentioned) in functions.iter_mut().zip(&syntactic.fn_bodies) {
        let owned = func.params.iter().filter(|p| p.borrow == ParamBorrow::Own).map(|p| p.var).collect();
        let body = Body { mentioned, always: &sets.always, eligible: &sets.eligible, bumped: &sets.bumped, total: &syntactic.total, marks };
        func.body = rewrite_body(std::mem::take(&mut func.body), &body, owned, loops);
    }
    for (tl, mentioned) in top_lets.iter_mut().zip(&syntactic.top_let_bodies) {
        let body = Body { mentioned, always: &sets.always, eligible: &sets.eligible, bumped: &sets.bumped, total: &syntactic.total, marks };
        tl.value = rewrite_body(std::mem::take(&mut tl.value), &body, HashSet::new(), loops);
    }
}

struct Body<'a> {
    mentioned: &'a HashMap<VarId, u32>,
    always: &'a HashSet<VarId>,
    eligible: &'a HashSet<VarId>,
    bumped: &'a HashSet<VarId>,
    total: &'a HashMap<VarId, u32>,
    marks: &'a CloneMarks,
}

fn rewrite_body(expr: IrExpr, body: &Body, mut owned: HashSet<VarId>, loops: &mut LoopMarks) -> IrExpr {
    owned.extend(almide_ir::free_vars::bound_vars(&expr));
    owned.retain(|v| !body.marks.tco_owned.contains(v) && !body.marks.ref_lets.contains(v));
    let mut scope = BodyScope::narrow(body.mentioned, body.always, body.eligible, body.bumped, body.total);
    let memo = BranchCounts::compute(&expr, &scope.eligible);
    let no_fresh: HashSet<VarId> = HashSet::new();
    let no_captured: HashSet<VarId> = HashSet::new();
    insert_clones_live(expr, &mut CloneCtx {
        ref_lets: &body.marks.ref_lets,
        bumped: &scope.bumped,
        always: &scope.always,
        eligible: &scope.eligible,
        remaining: &mut scope.remaining,
        in_loop: false,
        memo: &memo,
        fresh: &no_fresh,
        owned: &owned,
        loops,
        captured: &no_captured,
    })
}

fn count_syntactic(expr: &IrExpr) -> HashMap<VarId, u32> {
    UseSites::of_expr(expr, Site::Result, &ExplicitBorrows).counts()
}

pub(crate) struct BranchCounts {
    map: HashMap<*const IrExpr, Rc<HashMap<VarId, u32>>>,
}

impl BranchCounts {
    fn compute(body: &IrExpr, tracked: &HashSet<VarId>) -> BranchCounts {
        let mut pc = BranchPrecounter { tracked, memo: HashMap::new(), acc: HashMap::new() };
        pc.visit_expr(body);
        BranchCounts { map: pc.memo }
    }

    fn branch(&self, node: &IrExpr) -> Rc<HashMap<VarId, u32>> {
        if let Some(c) = self.map.get(&std::ptr::from_ref(node)) {
            return Rc::clone(c);
        }
        Rc::new(count_syntactic(node))
    }

    fn arm(&self, arm: &IrMatchArm) -> Rc<HashMap<VarId, u32>> {
        if let Some(c) = self.map.get(&std::ptr::from_ref(&arm.body)) {
            return Rc::clone(c);
        }
        let mut c = count_syntactic(&arm.body);
        if let Some(g) = &arm.guard {
            for (id, n) in count_syntactic(g) {
                *c.entry(id).or_insert(0) += n;
            }
        }
        Rc::new(c)
    }
}

struct BranchPrecounter<'a> {
    tracked: &'a HashSet<VarId>,
    memo: HashMap<*const IrExpr, Rc<HashMap<VarId, u32>>>,
    acc: HashMap<VarId, u32>,
}

impl BranchPrecounter<'_> {
    fn bump(&mut self, id: VarId) {
        if self.tracked.contains(&id) {
            *self.acc.entry(id).or_insert(0) += 1;
        }
    }

    fn count_branch(&mut self, key: *const IrExpr, count: impl FnOnce(&mut Self)) {
        let outer = std::mem::take(&mut self.acc);
        count(self);
        let counts = std::mem::replace(&mut self.acc, outer);
        for (id, n) in &counts {
            *self.acc.entry(*id).or_insert(0) += n;
        }
        self.memo.insert(key, Rc::new(counts));
    }
}

impl IrVisitor for BranchPrecounter<'_> {
    fn visit_expr(&mut self, expr: &IrExpr) {
        match &expr.kind {
            IrExprKind::Var { id } => self.bump(*id),
            IrExprKind::If { cond, then, else_ } => {
                self.visit_expr(cond);
                self.count_branch(std::ptr::from_ref(&**then), |s| s.visit_expr(then));
                self.count_branch(std::ptr::from_ref(&**else_), |s| s.visit_expr(else_));
                return;
            }
            IrExprKind::Match { subject, arms } => {
                self.visit_expr(subject);
                for arm in arms {
                    self.visit_pattern(&arm.pattern);
                    self.count_branch(std::ptr::from_ref(&arm.body), |s| {
                        if let Some(g) = &arm.guard {
                            s.visit_expr(g);
                        }
                        s.visit_expr(&arm.body);
                    });
                }
                return;
            }
            _ => walk_expr(self, expr),
        }
    }

    fn visit_stmt(&mut self, stmt: &IrStmt) {
        match &stmt.kind {
            IrStmtKind::IndexAssign { target, .. }
            | IrStmtKind::MapInsert { target, .. }
            | IrStmtKind::FieldAssign { target, .. } => self.bump(*target),
            _ => {}
        }
        walk_stmt(self, stmt);
    }
}

pub(super) fn needs_clone(ty: &Ty) -> bool {
    !almide_ir::top_let_storage::clone_free(ty)
}

fn split_clone_ids(
    vt: &VarTable,
    top_let_vars: &HashSet<VarId>,
    syntactic: &HashMap<VarId, u32>,
    always_clone_marks: &HashSet<VarId>,
    tco_owned_params: &HashSet<VarId>,
) -> (HashSet<VarId>, HashSet<VarId>, HashSet<VarId>) {
    let mut always = HashSet::new();
    let mut eligible = HashSet::new();
    let mut bumped = HashSet::new();

    for i in 0..vt.len() {
        let id = VarId(i as u32);
        let info = vt.get(id);
        if !needs_clone(&info.ty) { continue; }
        if tco_owned_params.contains(&id) { continue; }

        let _name = almide_base::intern::resolve(info.name);
        if top_let_vars.contains(&id) || matches!(&info.ty, Ty::Fn { .. } | Ty::TypeVar(_))
            || always_clone_marks.contains(&id)
            || info.module_origin.is_some()
        {
            always.insert(id);
        } else {
            let syn = syntactic.get(&id).copied().unwrap_or(0);
            if syn > 1 {
                eligible.insert(id);
            } else if info.use_count > 1 {
                always.insert(id);
                bumped.insert(id);
            }
        }
    }
    (always, eligible, bumped)
}

pub(crate) struct CloneCtx<'a> {
    pub(crate) owned: &'a HashSet<VarId>,
    pub(crate) always: &'a HashSet<VarId>,
    pub(crate) eligible: &'a HashSet<VarId>,
    pub(crate) remaining: &'a mut HashMap<VarId, u32>,
    pub(crate) in_loop: bool,
    pub(crate) memo: &'a BranchCounts,
    pub(crate) fresh: &'a HashSet<VarId>,
    pub(crate) captured: &'a HashSet<VarId>,
    pub(crate) loops: &'a mut LoopMarks,
    pub(crate) ref_lets: &'a HashSet<VarId>,
    pub(crate) bumped: &'a HashSet<VarId>,
}

fn make_clone(id: VarId, ty: Ty, span: Option<Span>) -> IrExpr {
    IrExpr {
        kind: IrExprKind::Clone {
            expr: Box::new(IrExpr { kind: IrExprKind::Var { id }, ty: ty.clone(), span, def_id: None }),
        },
        ty, span, def_id: None,
    }
}

fn insert_clones_var(id: VarId, ty: Ty, span: Option<Span>, ctx: &mut CloneCtx) -> IrExpr {
    if ctx.ref_lets.contains(&id) {
        if let Some(r) = ctx.remaining.get_mut(&id) {
            *r = r.saturating_sub(1);
        }
        return IrExpr { kind: IrExprKind::Var { id }, ty, span, def_id: None };
    }
    if ctx.always.contains(&id) {
        if let Some(r) = ctx.remaining.get_mut(&id) {
            *r = r.saturating_sub(1);
        }
        return make_clone(id, ty, span);
    }
    if ctx.eligible.contains(&id) {
        if let Some(r) = ctx.remaining.get_mut(&id) {
            *r = r.saturating_sub(1);
            if *r == 0 && (!ctx.in_loop || ctx.fresh.contains(&id)) {
                return IrExpr { kind: IrExprKind::Var { id }, ty, span, def_id: None };
            }
        }
        return make_clone(id, ty, span);
    }
    if ctx.captured.contains(&id) && needs_clone(&ty) {
        return make_clone(id, ty, span);
    }
    IrExpr { kind: IrExprKind::Var { id }, ty, span, def_id: None }
}

fn deduct_sibling_uses(remaining: &mut HashMap<VarId, u32>, sibling: &HashMap<VarId, u32>) {
    for (id, n) in sibling {
        if let Some(r) = remaining.get_mut(id) {
            *r = r.saturating_sub(*n);
        }
    }
}

fn insert_clones_if(cond: Box<IrExpr>, then: Box<IrExpr>, else_: Box<IrExpr>, ctx: &mut CloneCtx) -> IrExprKind {
    let then_counts = ctx.memo.branch(&then);
    let else_counts = ctx.memo.branch(&else_);
    let new_cond = insert_clones_live(*cond, ctx);
    let saved = ctx.remaining.clone();
    deduct_sibling_uses(ctx.remaining, &else_counts);
    let new_then = insert_clones_live(*then, ctx);
    let then_remaining = std::mem::replace(ctx.remaining, saved);
    deduct_sibling_uses(ctx.remaining, &then_counts);
    let new_else = insert_clones_live(*else_, ctx);
    for &id in ctx.eligible.iter() {
        let t = then_remaining.get(&id).copied().unwrap_or(0);
        let e = ctx.remaining.get(&id).copied().unwrap_or(0);
        ctx.remaining.insert(id, t.min(e));
    }
    IrExprKind::If {
        cond: Box::new(new_cond),
        then: Box::new(new_then),
        else_: Box::new(new_else),
    }
}

fn insert_clones_match(subject: IrExpr, arms: Vec<IrMatchArm>, ctx: &mut CloneCtx) -> IrExprKind {
    let owned_final = super::pass_clone_projection::root(&subject).is_some_and(|id|
        ctx.owned.contains(&id) && !ctx.always.contains(&id) && (!ctx.in_loop || ctx.fresh.contains(&id))
            && ctx.remaining.get(&id).copied().unwrap_or(1) <= 1);
    let borrowed = if owned_final { None } else {
        super::pass_clone_projection::match_binders(&subject, &arms)
    };
    let subject = if borrowed.is_some() { super::pass_clone_projection::borrowed_subject(subject) } else { subject };
    let subject = if crate::pass_match_subject::matches_through_str_view(&subject.ty, &arms)
        && super::pass_clone_compare::stable(&subject)
        && !matches!(subject.kind, IrExprKind::LitStr { .. })
    {
        let (ty, span) = (subject.ty.clone(), subject.span);
        IrExpr { kind: IrExprKind::Borrow { expr: Box::new(subject), as_str: true, mutable: false }, ty, span, def_id: None }
    } else {
        subject
    };
    let new_subject = insert_clones_live(subject, ctx);
    let arm_counts: Vec<Rc<HashMap<VarId, u32>>> =
        arms.iter().map(|arm| ctx.memo.arm(arm)).collect();
    let mut total_counts: HashMap<VarId, u32> = HashMap::new();
    for c in &arm_counts {
        for (id, n) in c.iter() {
            *total_counts.entry(*id).or_insert(0) += n;
        }
    }
    let saved = ctx.remaining.clone();
    let mut min_remaining = HashMap::new();
    let mut new_arms = Vec::with_capacity(arms.len());

    for (i, arm) in arms.into_iter().enumerate() {
        *ctx.remaining = saved.clone();
        for (id, total) in &total_counts {
            let own = arm_counts[i].get(id).copied().unwrap_or(0);
            if let Some(r) = ctx.remaining.get_mut(id) {
                *r = r.saturating_sub(total - own);
            }
        }
        let owned: HashSet<_> = ctx.owned.iter().copied()
            .filter(|v| !borrowed.as_ref().is_some_and(|vars| vars.contains(v))).collect();
        let mut arm_ctx = CloneCtx { ref_lets: ctx.ref_lets, bumped: ctx.bumped, owned: &owned, always: ctx.always, eligible: ctx.eligible,
            remaining: ctx.remaining, in_loop: ctx.in_loop, memo: ctx.memo, fresh: ctx.fresh, loops: ctx.loops, captured: ctx.captured };
        let new_guard = arm.guard.map(|g| {
            let captured: HashSet<VarId> = almide_ir::free_vars::free_vars(&g, &HashSet::new()).into_iter().collect();
            let mut owned_in_guard = almide_ir::free_vars::bound_vars(&g);
            owned_in_guard.retain(|v| !arm_ctx.ref_lets.contains(v));
            let no_fresh: HashSet<VarId> = HashSet::new();
            let mut guard_ctx = CloneCtx { ref_lets: arm_ctx.ref_lets, bumped: arm_ctx.bumped, owned: &owned_in_guard, always: arm_ctx.always, eligible: arm_ctx.eligible,
                remaining: arm_ctx.remaining, in_loop: true, memo: arm_ctx.memo, fresh: &no_fresh, loops: arm_ctx.loops, captured: &captured };
            insert_clones_live(g, &mut guard_ctx)
        });
        let new_body = insert_clones_live(arm.body, &mut arm_ctx);
        new_arms.push(IrMatchArm { pattern: arm.pattern, guard: new_guard, body: new_body });

        if i == 0 {
            min_remaining = ctx.remaining.clone();
        } else {
            for &id in ctx.eligible.iter() {
                let cur = ctx.remaining.get(&id).copied().unwrap_or(0);
                let prev = min_remaining.get(&id).copied().unwrap_or(0);
                min_remaining.insert(id, cur.min(prev));
            }
        }
    }
    *ctx.remaining = min_remaining;
    IrExprKind::Match { subject: Box::new(new_subject), arms: new_arms }
}

pub(crate) fn insert_clones_live(mut expr: IrExpr, ctx: &mut CloneCtx) -> IrExpr {
    if super::pass_clone_compare::rewrite(&mut expr, ctx) { return expr; }
    let ty = expr.ty.clone();
    let span = expr.span;

    let kind = match expr.kind {
        IrExprKind::Var { id } => return insert_clones_var(id, ty, span, ctx),

        IrExprKind::Block { stmts, expr } => IrExprKind::Block {
            stmts: insert_clone_stmts_live(stmts, ctx),
            expr: expr.map(|e| Box::new(insert_clones_live(*e, ctx))),
        },

        IrExprKind::If { cond, then, else_ } => insert_clones_if(cond, then, else_, ctx),
        IrExprKind::Match { subject, arms } => insert_clones_match(*subject, arms, ctx),
        IrExprKind::ForIn { var, var_tuple, iterable, body } => insert_clones_for_in(var, var_tuple, *iterable, body, ctx),
        IrExprKind::While { cond, body } => insert_clones_while(*cond, body, ctx),

        IrExprKind::Call { target, args, type_args } => insert_clones_call(target, args, type_args, ctx),
        IrExprKind::RuntimeCall { symbol, args } => {
            let args = insert_clones_runtime_call(symbol, args, ctx);
            IrExprKind::RuntimeCall { symbol, args }
        }

        IrExprKind::StringInterp { parts } => super::pass_clone_interp::insert_clones_string_interp(parts, ctx),
        IrExprKind::IndexAccess { object, index } => return insert_clones_index_access(*object, *index, ty, span, ctx),
        IrExprKind::MapAccess { object, key } => return insert_clones_map_access(*object, *key, ty, span, ctx),

        IrExprKind::Member { object, field } => return insert_clones_member(*object, field, ty, span, ctx),
        IrExprKind::Record { name, fields } => IrExprKind::Record {
            name, fields: super::pass_clone_record_fields::rewrite(fields, ctx),
        },
        IrExprKind::SpreadRecord { base, fields } => super::pass_clone_record_fields::rewrite_spread(*base, fields, ctx),
        IrExprKind::Clone { expr } => {
            let mut inner = insert_clones_live(*expr, ctx);
            if let IrExprKind::Clone { expr: unwrapped } = inner.kind {
                inner = *unwrapped;
            }
            IrExprKind::Clone { expr: Box::new(inner) }
        },
        IrExprKind::Borrow { expr, as_str, mutable } => {
            let mut inner = insert_clones_live(*expr, ctx);
            if let IrExprKind::Clone { expr: unwrapped } = inner.kind {
                inner = *unwrapped;
            }
            if !mutable
                && let IrExprKind::Deref { expr: d } = &mut inner.kind
                && matches!(d.kind, IrExprKind::Clone { .. })
            {
                let IrExprKind::Clone { expr: unwrapped } = std::mem::replace(&mut d.kind, IrExprKind::Unit) else { unreachable!() };
                **d = *unwrapped;
            }
            IrExprKind::Borrow { expr: Box::new(inner), as_str, mutable }
        },
        IrExprKind::Lambda { params, body, lambda_id } => {
            let param_ids: Vec<VarId> = params.iter().map(|(v, _)| *v).collect();
            let fresh = super::pass_clone_loops::lambda_fresh_vars(&param_ids, &body);
            let param_set: HashSet<VarId> = param_ids.iter().copied().collect();
            let captured: HashSet<VarId> = almide_ir::free_vars::free_vars(&body, &param_set).into_iter().collect();
            let e = IrExpr { kind: IrExprKind::Lambda { params, body, lambda_id }, ty: ty.clone(), span, def_id: None };
            let mut owned = almide_ir::free_vars::bound_vars(&e);
            owned.retain(|v| !ctx.ref_lets.contains(v));
            let mut lam_ctx = CloneCtx { ref_lets: ctx.ref_lets, bumped: ctx.bumped, always: ctx.always, eligible: ctx.eligible, remaining: ctx.remaining, in_loop: true, memo: ctx.memo, fresh: &fresh, owned: &owned, loops: ctx.loops, captured: &captured };
            return e.map_children(&mut |child| insert_clones_live(child, &mut lam_ctx));
        }
        IrExprKind::IterChain { source, consume, steps, collector } => {
            let chain = IrExpr { kind: IrExprKind::IterChain { source, consume, steps, collector }, ty: ty.clone(), span, def_id: None };
            return calls::insert_clones_iter_chain(chain, ctx);
        }
        other => {
            let e = IrExpr { kind: other, ty: ty.clone(), span, def_id: None };
            return e.map_children(&mut |child| insert_clones_live(child, ctx));
        }
    };

    IrExpr { kind, ty, span, def_id: None }
}

include!("pass_clone_stmts.rs");
