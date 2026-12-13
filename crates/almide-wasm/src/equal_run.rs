use almide_base::intern::sym;
use almide_ir::visit::{walk_expr, IrVisitor};
use almide_ir::visit_mut::{walk_expr_mut, IrMutVisitor};
use almide_ir::{BinOp, CallTarget, IrExpr, IrExprKind, IrProgram, IrStmt, IrStmtKind, Mutability, VarId, VarTable};
use almide_types::types::Ty;
use wasm_encoder::{BlockType, ValType};

use crate::bytes::{byte_k, BYTES};
use crate::emitter::Emitter;
use crate::*;

pub(crate) const BYTES_SAME8: &str = "same8#";

pub(crate) const STEP: i64 = 8;

pub(crate) fn lends(module: &str, func: &str, k: usize) -> bool {
    module == "bytes" && func == BYTES_SAME8 && matches!(k, 0 | 2)
}

fn is_var(e: &IrExpr, v: VarId) -> bool {
    matches!(e.kind, IrExprKind::Var { id } if id == v)
}

fn fixed(e: &IrExpr, m: VarId) -> bool {
    match &e.kind {
        IrExprKind::Var { id } => *id != m && e.ty == Ty::Int,
        IrExprKind::LitInt { .. } => true,
        IrExprKind::BinOp { op: BinOp::AddInt | BinOp::SubInt, left, right } => fixed(left, m) && fixed(right, m),
        _ => false,
    }
}

fn counts(e: &IrExpr, m: VarId) -> bool {
    match &e.kind {
        IrExprKind::Var { id } => *id == m,
        IrExprKind::BinOp { op: BinOp::AddInt, left, right } => {
            (counts(left, m) && fixed(right, m)) || (fixed(left, m) && counts(right, m))
        }
        IrExprKind::BinOp { op: BinOp::SubInt, left, right } => counts(left, m) && fixed(right, m),
        _ => false,
    }
}

enum Conjunct<'a> {
    Limit { strict: bool, left: &'a IrExpr, right: &'a IrExpr },
    Fixed(&'a IrExpr),
}

fn conjunct(e: &IrExpr, m: VarId) -> Option<Conjunct<'_>> {
    let IrExprKind::BinOp { op, left, right } = &e.kind else { return None };
    let compares = matches!(op, BinOp::Lt | BinOp::Lte | BinOp::Gt | BinOp::Gte | BinOp::Eq | BinOp::Neq);
    if compares && fixed(left, m) && fixed(right, m) {
        return Some(Conjunct::Fixed(e));
    }
    match op {
        BinOp::Lt | BinOp::Lte if counts(left, m) && fixed(right, m) => Some(Conjunct::Limit { strict: *op == BinOp::Lt, left, right }),
        BinOp::Gt | BinOp::Gte if fixed(left, m) && counts(right, m) => {
            Some(Conjunct::Limit { strict: *op == BinOp::Gt, left: right, right: left })
        }
        _ => None,
    }
}

pub(crate) fn flatten<'a>(e: &'a IrExpr, out: &mut Vec<&'a IrExpr>) {
    match &e.kind {
        IrExprKind::BinOp { op: BinOp::And, left, right } => {
            flatten(left, out);
            flatten(right, out);
        }
        _ => out.push(e),
    }
}

struct Run<'a> {
    counter: VarId,
    before: Vec<Conjunct<'a>>,
    sides: [(&'a IrExpr, &'a IrExpr); 2],
}

fn byte_at(e: &IrExpr, m: VarId) -> Option<(&IrExpr, &IrExpr)> {
    let IrExprKind::IndexAccess { object, index } = &e.kind else { return None };
    let buffer = matches!(object.kind, IrExprKind::Var { .. }) && object.ty == Ty::Bytes;
    (buffer && counts(index, m)).then_some((&**object, &**index))
}

fn run_of<'a>(cond: &'a IrExpr, body: &[IrStmt]) -> Option<Run<'a>> {
    let [IrStmt { kind: IrStmtKind::Assign { var, value }, .. }] = body else { return None };
    let m = *var;
    let IrExprKind::BinOp { op: BinOp::AddInt, left, right } = &value.kind else { return None };
    if value.ty != Ty::Int || !is_var(left, m) || !matches!(right.kind, IrExprKind::LitInt { value: 1 }) {
        return None;
    }
    let mut parts = Vec::new();
    flatten(cond, &mut parts);
    let (last, rest) = parts.split_last()?;
    let last: &IrExpr = last;
    let IrExprKind::BinOp { op: BinOp::Eq, left, right } = &last.kind else { return None };
    let sides = [byte_at(left, m)?, byte_at(right, m)?];
    let before = rest.iter().copied().map(|c| conjunct(c, m)).collect::<Option<Vec<_>>>()?;
    let folds = before.iter().all(|c| match c {
        Conjunct::Limit { right, .. } => !matches!(right.kind, IrExprKind::LitInt { value } if value.checked_sub(STEP - 1).is_none()),
        Conjunct::Fixed(_) => true,
    });
    folds.then_some(Run { counter: m, before, sides })
}

fn int(kind: IrExprKind, like: &IrExpr) -> IrExpr {
    IrExpr { kind, ty: Ty::Int, span: like.span, def_id: None }
}

fn bin(op: BinOp, ty: Ty, left: IrExpr, right: IrExpr) -> IrExpr {
    let span = left.span;
    IrExpr { kind: IrExprKind::BinOp { op, left: Box::new(left), right: Box::new(right) }, ty, span, def_id: None }
}

fn limit_for_a_step(strict: bool, left: &IrExpr, right: &IrExpr) -> IrExpr {
    let op = if strict { BinOp::Lt } else { BinOp::Lte };
    if let IrExprKind::LitInt { value } = right.kind {
        let bound = int(IrExprKind::LitInt { value: value - (STEP - 1) }, right);
        return bin(op, Ty::Bool, left.clone(), bound);
    }
    let back = || bin(BinOp::SubInt, Ty::Int, right.clone(), int(IrExprKind::LitInt { value: STEP - 1 }, right));
    let holds = bin(op, Ty::Bool, left.clone(), back());
    bin(BinOp::And, Ty::Bool, holds, bin(BinOp::Lt, Ty::Bool, back(), right.clone()))
}

fn prefix(run: &Run<'_>, at: &IrExpr, vars: &mut VarTable) -> [IrStmt; 3] {
    let s = vars.alloc_fresh("__run", Ty::Int, Mutability::Var, at.span);
    let read = |v: VarId| int(IrExprKind::Var { id: v }, at);
    let lit = |value: i64| int(IrExprKind::LitInt { value }, at);
    let mut cond = bin(BinOp::Eq, Ty::Bool, read(s), lit(STEP));
    for c in &run.before {
        let next = match c {
            Conjunct::Limit { strict, left, right } => limit_for_a_step(*strict, left, right),
            Conjunct::Fixed(e) => (*e).clone(),
        };
        cond = bin(BinOp::And, Ty::Bool, cond, next);
    }
    let [(a, i), (b, j)] = run.sides;
    let same = int(
        IrExprKind::Call {
            target: CallTarget::Module { module: sym("bytes"), func: sym(BYTES_SAME8), def_id: None },
            args: vec![a.clone(), i.clone(), b.clone(), j.clone()],
            type_args: Vec::new(),
        },
        at,
    );
    let stmt = |kind: IrStmtKind| IrStmt { kind, span: at.span };
    let m = run.counter;
    let body = vec![
        stmt(IrStmtKind::Assign { var: s, value: same }),
        stmt(IrStmtKind::Assign { var: m, value: bin(BinOp::AddInt, Ty::Int, read(m), lit(STEP)) }),
    ];
    let walk = IrExpr { kind: IrExprKind::While { cond: Box::new(cond), body }, ty: at.ty.clone(), span: at.span, def_id: None };
    let settled = bin(BinOp::SubInt, Ty::Int, bin(BinOp::AddInt, Ty::Int, read(m), read(s)), lit(STEP));
    [
        stmt(IrStmtKind::Bind { var: s, mutability: Mutability::Var, ty: Ty::Int, value: lit(STEP) }),
        stmt(IrStmtKind::Expr { expr: walk }),
        stmt(IrStmtKind::Assign { var: m, value: settled }),
    ]
}

struct Find(bool);

impl IrVisitor for Find {
    fn visit_expr(&mut self, e: &IrExpr) {
        if let IrExprKind::While { cond, body } = &e.kind {
            self.0 |= run_of(cond, body).is_some();
        }
        if !self.0 {
            walk_expr(self, e);
        }
    }
}

struct Rewrite<'a> {
    vars: &'a mut VarTable,
}

impl IrMutVisitor for Rewrite<'_> {
    fn visit_expr_mut(&mut self, e: &mut IrExpr) {
        walk_expr_mut(self, e);
        let IrExprKind::While { cond, body } = &e.kind else { return };
        let Some(run) = run_of(cond, body) else { return };
        let stmts = prefix(&run, e, self.vars).to_vec();
        let (ty, span) = (e.ty.clone(), e.span);
        let the_loop = std::mem::take(e);
        *e = IrExpr { kind: IrExprKind::Block { stmts, expr: Some(Box::new(the_loop)) }, ty, span, def_id: None };
    }
}

pub(crate) fn prefix_equal_runs(ir: &IrProgram) -> Option<IrProgram> {
    let mut find = Find(false);
    for f in ir.functions.iter().chain(ir.modules.iter().flat_map(|m| m.functions.iter())) {
        find.visit_expr(&f.body);
    }
    if !find.0 {
        return None;
    }
    let mut out = ir.clone();
    for f in &mut out.functions {
        Rewrite { vars: &mut out.var_table }.visit_expr_mut(&mut f.body);
    }
    for m in &mut out.modules {
        for f in &mut m.functions {
            Rewrite { vars: &mut m.var_table }.visit_expr_mut(&mut f.body);
        }
    }
    Some(out)
}

impl Emitter<'_> {
    pub(crate) fn lower_bytes_same8(&mut self, a: &IrExpr, i: &IrExpr, b: &IrExpr, j: &IrExpr) -> ArmResult {
        let mut held = [0u32; 4];
        for (k, (arg, bytes)) in [(a, true), (i, false), (b, true), (j, false)].into_iter().enumerate() {
            self.lower_arg(arg, Some(if bytes { BYTES } else { INT }), ArgMode::Borrow)?;
            held[k] = if bytes { self.hold_i32()? } else { self.hold_i64()? };
            self.f.instructions().local_set(held[k]);
        }
        let [ah, ih, bh, jh] = held;
        self.room_in_loop(a, ah, ih, STEP as u8);
        self.f.instructions().if_(BlockType::Result(ValType::I64));
        self.room_in_loop(b, bh, jh, STEP as u8);
        let mut ins = self.f.instructions();
        ins.if_(BlockType::Result(ValType::I64));
        ins.local_get(ah).local_get(ih).i32_wrap_i64().i32_add().i64_load(byte_k(0));
        ins.local_get(bh).local_get(jh).i32_wrap_i64().i32_add().i64_load(byte_k(0));
        ins.i64_xor().local_tee(ih).i64_eqz().if_(BlockType::Result(ValType::I64));
        ins.i64_const(STEP);
        ins.else_().local_get(ih).i64_ctz().i64_const(3).i64_shr_u().end();
        ins.else_().i64_const(0).end();
        ins.else_().i64_const(0).end();
        let _ = ins;
        self.release_i64();
        self.release_i32();
        self.release_i64();
        self.release_i32();
        Ok(Some(Lowered::scalar(INT)))
    }
}
