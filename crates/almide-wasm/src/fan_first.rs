use crate::fan_known::Known;
use crate::fan_requests::{at, is_module_call, list, module_call, owned_param};
use crate::fan_steps::{stepped_fn, Builder, Key, Over};
use almide_base::intern::{sym, Sym};
use almide_ir::runtime_use::{is_race_arm, race_prim};
use almide_ir::substitute::substitute_var_in_expr;
use almide_ir::visit::{walk_expr, IrVisitor};
use almide_ir::{BinOp, CallTarget, IrExpr, IrExprKind, IrFunction, IrMatchArm, IrPattern, IrStmt, IrStmtKind, Mutability, VarId, VarTable};
use almide_types::types::Ty;
use std::collections::BTreeSet;

type Each = (IrExpr, (VarId, Ty), Vec<IrStmt>);

struct Arms {
    bodies: Vec<IrExpr>,
    each: Option<Each>,
    replaced: Vec<Sym>,
}

fn prim(step: &str, args: Vec<IrExpr>) -> IrExpr {
    at(IrExprKind::RuntimeCall { symbol: sym(&race_prim(step)), args }, Ty::Int, None)
}

fn int(value: i64) -> IrExpr {
    at(IrExprKind::LitInt { value }, Ty::Int, None)
}

fn let_(var: VarId, value: IrExpr) -> IrStmt {
    IrStmt { kind: IrStmtKind::Bind { var, mutability: Mutability::Let, ty: value.ty.clone(), value }, span: None }
}

fn block(stmts: Vec<IrStmt>, end: IrExpr) -> IrExpr {
    let ty = end.ty.clone();
    at(IrExprKind::Block { stmts, expr: Some(Box::new(end)) }, ty, None)
}

fn when(left: IrExpr, op: BinOp, right: i64, then: IrExpr, else_: IrExpr) -> IrExpr {
    let ty = then.ty.clone();
    let cond = at(IrExprKind::BinOp { op, left: Box::new(left), right: Box::new(int(right)) }, Ty::Bool, None);
    at(IrExprKind::If { cond: Box::new(cond), then: Box::new(then), else_: Box::new(else_) }, ty, None)
}

fn is_prim(e: &IrExpr, step: &str) -> bool {
    matches!(&e.kind, IrExprKind::RuntimeCall { symbol, .. } if symbol.as_str() == race_prim(step))
}

fn called<'a>(functions: &'a [IrFunction], call: &'a IrExpr) -> Option<(&'a IrFunction, &'a [IrExpr])> {
    let IrExprKind::Call { target: CallTarget::Named { name }, args, .. } = &call.kind else { return None };
    functions.iter().find(|f| f.name == *name).map(|f| (f, args.as_slice()))
}

fn with_args(f: &IrFunction, args: &[IrExpr], body: &IrExpr) -> IrExpr {
    f.params.iter().zip(args).fold(body.clone(), |body, (p, arg)| substitute_var_in_expr(&body, p.var, arg))
}

fn region_call(body: &IrExpr) -> Option<IrExpr> {
    struct Find(Option<IrExpr>);
    impl IrVisitor for Find {
        fn visit_expr(&mut self, e: &IrExpr) {
            if matches!(&e.kind, IrExprKind::Call { target: CallTarget::Named { name }, .. } if almide_ir::runtime_use::is_metered_region(name.as_str())) {
                self.0 = Some(e.clone());
            }
            walk_expr(self, e);
        }
    }
    let mut find = Find(None);
    find.visit_expr(body);
    find.0
}

fn arm_body(functions: &[IrFunction], call: &IrExpr, result: &Ty, replaced: &mut Vec<Sym>) -> Option<IrExpr> {
    let (arm, args) = called(functions, call).filter(|_| is_race_arm(call))?;
    let entered = region_call(&arm.body)?;
    let entered = with_args(arm, args, &entered);
    let (region, args) = called(functions, &entered)?;
    let IrExprKind::Block { stmts, .. } = &region.body.kind else { return None };
    let [IrStmt { kind: IrStmtKind::Bind { value: enter, .. }, .. }, IrStmt { kind: IrStmtKind::Bind { value, .. }, .. }, _] = stmts.as_slice() else { return None };
    if !is_prim(enter, "enter") {
        return None;
    }
    let body = with_args(region, args, value);
    replaced.extend([region.name, arm.name]);
    Some(if body.ty.is_result() { body } else { at(IrExprKind::ResultOk { expr: Box::new(body) }, result.clone(), None) })
}

fn arms_of(functions: &[IrFunction], all: &IrExpr, result: &Ty) -> Option<Arms> {
    let mut replaced = Vec::new();
    if let IrExprKind::Fan { exprs } = &all.kind {
        let [IrExpr { kind: IrExprKind::Tuple { elements }, .. }] = exprs.as_slice() else { return None };
        let bodies = elements.iter().map(|call| arm_body(functions, call, result, &mut replaced)).collect::<Option<Vec<_>>>()?;
        return Some(Arms { bodies, each: None, replaced });
    }
    let IrExprKind::UnwrapOr { expr: mapped, .. } = &all.kind else { return None };
    let IrExprKind::Call { args, .. } = &mapped.kind else { return None };
    let [xs, IrExpr { kind: IrExprKind::Lambda { params, body, .. }, .. }] = args.as_slice() else { return None };
    let (true, [param], IrExprKind::Block { stmts, expr: Some(end) }) = (is_module_call(mapped, "fan", "map"), params.as_slice(), &body.kind) else { return None };
    let IrExprKind::ResultOk { expr: call } = &end.kind else { return None };
    let body = arm_body(functions, call, result, &mut replaced)?;
    Some(Arms { bodies: vec![body], each: Some((xs.clone(), param.clone(), stmts.clone())), replaced })
}

struct Whole<'a> {
    race: (VarId, IrStmt),
    all: &'a IrExpr,
    lost: IrExpr,
}

fn whole(f: &IrFunction) -> Option<Whole<'_>> {
    let IrExprKind::Block { stmts, expr: Some(picked) } = &f.body.kind else { return None };
    let [opened, IrStmt { kind: IrStmtKind::Bind { value: all, .. }, .. }, _] = stmts.as_slice() else { return None };
    let IrStmtKind::Bind { var, value, .. } = &opened.kind else { return None };
    if !is_prim(value, "open") {
        return None;
    }
    let mut lost = &**picked;
    loop {
        lost = match &lost.kind {
            IrExprKind::If { else_, .. } => else_,
            IrExprKind::UnwrapOr { fallback, .. } => fallback,
            _ => break,
        };
    }
    Some(Whole { race: (*var, opened.clone()), all, lost: lost.clone() })
}

pub(crate) fn overlap(module: Option<Sym>, functions: &mut Vec<IrFunction>, vars: &mut VarTable, known: &Known, wanted: &mut BTreeSet<(Key, Over)>) {
    let mut gone = BTreeSet::new();
    let mut regions = Vec::new();
    for k in 0..functions.len() {
        let Some((body, region, replaced)) = overlapped(module, k, functions, vars, known, wanted) else { continue };
        functions[k].body = body;
        gone.extend(replaced);
        regions.push(region);
    }
    functions.retain(|f| !gone.contains(&f.name));
    functions.append(&mut regions);
}

fn overlapped(module: Option<Sym>, k: usize, functions: &[IrFunction], vars: &mut VarTable, known: &Known, wanted: &mut BTreeSet<(Key, Over)>) -> Option<(IrExpr, IrFunction, Vec<Sym>)> {
    let f = &functions[k];
    let Whole { race, all, lost } = whole(f)?;
    let result = f.ret_ty.clone();
    let arms = arms_of(functions, all, &result)?;
    let bodies: Vec<&IrExpr> = arms.bodies.iter().collect();
    let over = known.waits_over(module, &bodies)?;
    if !bodies.iter().all(|b| known.mentions_wait(module, b) || known.ends(module, b)) {
        return None;
    }
    let mut asked = BTreeSet::new();
    let mut b = Builder::over(module, vars, known, &mut asked, over, result.clone());
    let stepped: Vec<IrExpr> = arms.bodies.iter().map(|body| b.stepped(body.clone(), &result)).collect();
    let step_ty = b.step_ty();
    if !waits_only_in_steps(module, vars, known, &stepped, &mut asked) {
        return None;
    }
    let steps = match arms.each {
        None => at(IrExprKind::List { elements: stepped }, list(step_ty), None),
        Some((xs, param, stmts)) => {
            let step = block(stmts, stepped.into_iter().next()?);
            module_call("list", "map", vec![xs, lambda(vec![param], step)], list(step_ty), None)
        }
    };
    wanted.extend(asked);
    let mut region = functions.iter().find(|f| arms.replaced.first() == Some(&f.name))?.clone();
    let won = list(Ty::Tuple(vec![Ty::Int, result.clone()].into()));
    let first = first_of(vars, steps, over, &won);
    let call = in_a_region(vars, &mut region, race.0, first);
    Some((taken(vars, race, call, lost, &result), region, arms.replaced))
}

fn waits_only_in_steps(module: Option<Sym>, vars: &mut VarTable, known: &Known, steps: &[IrExpr], asked: &mut BTreeSet<(Key, Over)>) -> bool {
    if steps.iter().any(|s| known.blocks(module, s)) {
        return false;
    }
    let mut seen = BTreeSet::new();
    while let Some(want) = asked.iter().find(|w| !seen.contains(*w)).copied() {
        seen.insert(want);
        let (key, over) = want;
        let Some(f) = known.bodies.get(&key) else { return false };
        if known.blocks(key.0, &stepped_fn(key.0, f.clone(), over, vars, known, asked).body) {
            return false;
        }
    }
    true
}

fn lambda(params: Vec<(VarId, Ty)>, body: IrExpr) -> IrExpr {
    let ty = Ty::Fn { params: params.iter().map(|(_, t)| t.clone()).collect(), ret: Box::new(body.ty.clone()), is_effect: false };
    at(IrExprKind::Lambda { params, body: Box::new(body), lambda_id: None }, ty, None)
}

fn first_of(vars: &mut VarTable, steps: IrExpr, over: Over, won: &Ty) -> IrExpr {
    let arm = vars.alloc(sym("__first_turn"), Ty::Int, Mutability::Let, None);
    let turn = lambda(vec![(arm, Ty::Int)], prim("turn", vec![at(IrExprKind::Var { id: arm }, Ty::Int, None)]));
    let run = module_call(over.module(), "__steps_first", vec![steps, turn], Ty::result(won.clone(), Ty::String), None);
    let none = at(IrExprKind::List { elements: Vec::new() }, won.clone(), None);
    at(IrExprKind::UnwrapOr { expr: Box::new(run), fallback: Box::new(none) }, won.clone(), None)
}

fn in_a_region(vars: &mut VarTable, region: &mut IrFunction, race: VarId, body: IrExpr) -> IrExpr {
    let ty = body.ty.clone();
    let mut body = body;
    let mut params = vec![vars.alloc(sym("__b_budget"), Ty::Int, Mutability::Let, None)];
    let mut args = vec![at(IrExprKind::Var { id: race }, Ty::Int, None)];
    for free in almide_ir::free_vars::free_vars(&body, &Default::default()) {
        let free_ty = vars.get(free).ty.clone();
        let param = vars.alloc_like(free, free_ty.clone(), Mutability::Let);
        body = substitute_var_in_expr(&body, free, &at(IrExprKind::Var { id: param }, free_ty.clone(), None));
        params.push(param);
        args.push(at(IrExprKind::Var { id: free }, free_ty, None));
    }
    let mut bound = |name: &str, value: IrExpr| {
        let var = vars.alloc(sym(name), value.ty.clone(), Mutability::Let, None);
        (at(IrExprKind::Var { id: var }, value.ty.clone(), None), let_(var, value))
    };
    let (saved, entered) = bound("__b_saved", prim("enter", vec![at(IrExprKind::Var { id: params[0] }, Ty::Int, None)]));
    let (kept, ran) = bound("__b_val", body);
    let (_, left) = bound("__b_exit", prim("exit", vec![saved]));
    region.params = params.iter().map(|p| owned_param(*p, vars.get(*p).name.as_str(), vars.get(*p).ty.clone())).collect();
    region.ret_ty = ty.clone();
    region.body = block(vec![entered, ran, left], kept);
    let target = CallTarget::Named { name: region.name };
    at(IrExprKind::Call { target, args, type_args: Vec::new() }, ty, None)
}

fn taken(vars: &mut VarTable, (race, opened): (VarId, IrStmt), call: IrExpr, lost: IrExpr, result: &Ty) -> IrExpr {
    let mut bound = |name: &str, value: IrExpr| {
        let var = vars.alloc(sym(name), value.ty.clone(), Mutability::Let, None);
        (at(IrExprKind::Var { id: var }, value.ty.clone(), None), let_(var, value))
    };
    let race = at(IrExprKind::Var { id: race }, Ty::Int, None);
    let (got, got_st) = bound("__first_got", call);
    let (cut, cut_st) = bound("__first_cut", at(IrExprKind::RuntimeCall { symbol: sym("almide_rt_prim_timeout_hit"), args: Vec::new() }, Ty::Int, None));
    let pair = Ty::Tuple(vec![Ty::Int, result.clone()].into());
    let (at_var, value) = (vars.alloc(sym("__first_at"), Ty::Int, Mutability::Let, None), vars.alloc(sym("__first_value"), result.clone(), Mutability::Let, None));
    let first = |got: &IrExpr, at_: IrPattern, value: IrPattern, some: IrExpr, none: IrExpr| {
        let ty = some.ty.clone();
        let subject = module_call("list", "get", vec![got.clone(), int(0)], Ty::option(pair.clone()), None);
        let arms = vec![
            IrMatchArm { pattern: IrPattern::Some { inner: Box::new(IrPattern::Tuple { elements: vec![at_, value] }) }, guard: None, body: some },
            IrMatchArm { pattern: IrPattern::None, guard: None, body: none },
        ];
        at(IrExprKind::Match { subject: Box::new(subject), arms }, ty, None)
    };
    let claim = |arm: IrExpr, ok: i64| prim("claim", vec![race.clone(), arm, int(ok)]);
    let var = |id, ty: &Ty| at(IrExprKind::Var { id }, ty.clone(), None);
    let claimed = first(&got, IrPattern::Bind { var: at_var, ty: Ty::Int }, IrPattern::Wildcard, claim(var(at_var, &Ty::Int), 1), claim(int(0), 0));
    let ran = when(cut, BinOp::Eq, 1, int(0), claimed);
    let mut bound = |name: &str, value: IrExpr| {
        let var = vars.alloc(sym(name), value.ty.clone(), Mutability::Let, None);
        (at(IrExprKind::Var { id: var }, value.ty.clone(), None), let_(var, value))
    };
    let (won, won_st) = bound("__first_won", ran);
    let (_, close_st) = bound("__first_who", prim("close", vec![race.clone()]));
    let picked = first(&got, IrPattern::Wildcard, IrPattern::Bind { var: value, ty: result.clone() }, var(value, result), lost.clone());
    let end = when(won, BinOp::Eq, 1, picked, lost);
    block(vec![opened, got_st, cut_st, won_st, close_st], end)
}
