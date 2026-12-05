//! #5021 — THE EQUAL-RUN PREFIX. A loop that walks two byte windows while
//! they agree,
//!
//! ```almide
//! while m < cap and ip + m < n and src[mref + m] == src[ip + m] { m = m + 1 }
//! ```
//!
//! compares one byte a step, and every step asks each limit and each
//! index's room again. This pass leaves the loop as it is and puts a prefix
//! in front of it that takes up to eight of its steps at once:
//!
//! ```almide
//! var s = 8
//! while s == 8 and <every limit holds for the next 8 steps> {
//!   s = bytes.same8#(src, mref + m, src, ip + m)   // 0..=8
//!   m = m + 8
//! }
//! m = m + s - 8
//! <the loop, unchanged>
//! ```
//!
//! `bytes.same8#(a, i, b, j)` ([`Emitter::lower_bytes_same8`]) answers how
//! many leading bytes of the 8-byte window at `i` of `a` and the one at `j`
//! of `b` agree, and 0 when either window is not wholly inside its buffer.
//! It never aborts.
//!
//! WHY THE PROGRAM DOES THE SAME. Take a state where the prefix's condition
//! holds and the op answers `s`. Every limit holds for the loop's next 8
//! steps (below), and when `s > 0` both windows are in room. So in each of
//! its next `s` steps the loop itself would find its limits true, both
//! indices in room and the two bytes equal, and add 1: `m + s` is where it
//! stands after them, and nothing else has changed, because the loop's body
//! is that one assignment and its condition writes and calls nothing. The
//! prefix adds 8 each time and goes on only while `s == 8`, so after it
//! `m + s - 8` is that place: `s` is 8 when the prefix never ran or stopped
//! at a limit (nothing to take back), and less when the last windows
//! differed or were out of room (the last 8 minus what did not agree). The
//! loop runs from there: it is the loop that finds the first difference,
//! leaves at a limit, or aborts at an index out of range, exactly as it did.
//!
//! The counter advances by a constant inside the prefix, never by `s`: a
//! step whose address waits for the previous step's compare runs one window
//! at a time (measured on a compressor whose runs average 85 bytes: +10 %
//! advancing by `s`, +70 % this way).
//!
//! A LIMIT `L < R` (or `<=`), `L` the counter plus things the loop does not
//! change, holds for 8 steps when `L < R - 7 and R - 7 < R`. The second
//! conjunct says `R - 7` did not wrap, so `L + j <= R - 1` for every `j` in
//! 0..8, and no step of `L` wraps either. A literal `R` folds.
//!
//! WHAT IS ADMITTED, and nothing else: the body is exactly `m = m + 1` on an
//! `Int` variable; the condition is an `and` chain whose last conjunct is
//! `a[i] == b[j]` on two `Bytes` variables, `i` and `j` the counter plus
//! scalar arithmetic the loop does not change (`+` / `-` of `Int` variables
//! and literals); every other conjunct is such a limit with the counter on
//! one side, or a comparison that reads no counter. Nothing in the condition
//! calls anything.

use almide_base::intern::sym;
use almide_ir::visit::{walk_expr, IrVisitor};
use almide_ir::visit_mut::{walk_expr_mut, IrMutVisitor};
use almide_ir::{BinOp, CallTarget, IrExpr, IrExprKind, IrProgram, IrStmt, IrStmtKind, Mutability, VarId, VarTable};
use almide_types::types::Ty;
use wasm_encoder::{BlockType, ValType};

use crate::bytes::{byte_k, BYTES};
use crate::emitter::Emitter;
use crate::*;

/// `bytes.same8#(a, i, b, j)`: the count of leading bytes on which two
/// 8-byte windows agree, an Int in 0..=8; 0 when either is out of room.
pub(crate) const BYTES_SAME8: &str = "same8#";

/// The steps the prefix takes at once: the width of the op's windows.
const STEP: i64 = 8;

/// Where a word's one set bit lies, as the three bits of its byte's index:
/// in bytes 4..8, in bytes 2, 3, 6, 7, in the odd bytes.
const LOWEST_BIT_IN: [u64; 3] = [0xFFFF_FFFF_0000_0000, 0xFFFF_0000_FFFF_0000, 0xFF00_FF00_FF00_FF00];

/// Argument `k` of the op is a buffer it only reads: it takes no credit of
/// it and keeps nothing (`bytes_rw::borrows_buffer`).
pub(crate) fn lends(module: &str, func: &str, k: usize) -> bool {
    module == "bytes" && func == BYTES_SAME8 && matches!(k, 0 | 2)
}

fn is_var(e: &IrExpr, v: VarId) -> bool {
    matches!(e.kind, IrExprKind::Var { id } if id == v)
}

/// Scalar arithmetic the loop does not change: `Int` variables other than
/// the counter, `Int` literals, and `+` / `-` of them.
fn fixed(e: &IrExpr, m: VarId) -> bool {
    match &e.kind {
        IrExprKind::Var { id } => *id != m && e.ty == Ty::Int,
        IrExprKind::LitInt { .. } => true,
        IrExprKind::BinOp { op: BinOp::AddInt | BinOp::SubInt, left, right } => fixed(left, m) && fixed(right, m),
        _ => false,
    }
}

/// The counter plus fixed arithmetic: a step of the loop adds exactly 1 to
/// it (in the wrapping arithmetic every `Int` has).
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

/// One conjunct of the condition before the byte compare.
enum Conjunct<'a> {
    /// `left < right` (`strict`) or `left <= right`: the counting side, the
    /// fixed side.
    Limit { strict: bool, left: &'a IrExpr, right: &'a IrExpr },
    /// A comparison that reads no counter: it holds at every step or none.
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
        // `R > L` is `L < R`.
        BinOp::Gt | BinOp::Gte if fixed(left, m) && counts(right, m) => {
            Some(Conjunct::Limit { strict: *op == BinOp::Gt, left: right, right: left })
        }
        _ => None,
    }
}

fn flatten<'a>(e: &'a IrExpr, out: &mut Vec<&'a IrExpr>) {
    match &e.kind {
        IrExprKind::BinOp { op: BinOp::And, left, right } => {
            flatten(left, out);
            flatten(right, out);
        }
        _ => out.push(e),
    }
}

/// The loop read as an equal run: its counter, the conjuncts before the
/// compare, and the compare's two `(buffer, index)` reads.
struct Run<'a> {
    counter: VarId,
    before: Vec<Conjunct<'a>>,
    sides: [(&'a IrExpr, &'a IrExpr); 2],
}

/// `a[i]`, `a` a `Bytes` variable and `i` counting.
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
    // A literal bound must leave room to fold `R - 7`.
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

/// `left < right` holding for the next [`STEP`] steps of the counter.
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

/// The prefix's three statements for the loop `run` describes.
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

/// Put the prefix in front of every equal-run loop of the entry program.
/// `None` when there is none, so the common program is not cloned.
pub(crate) fn prefix_equal_runs(ir: &IrProgram) -> Option<IrProgram> {
    let mut find = Find(false);
    for f in &ir.functions {
        find.visit_expr(&f.body);
    }
    if !find.0 {
        return None;
    }
    let mut out = ir.clone();
    for f in &mut out.functions {
        Rewrite { vars: &mut out.var_table }.visit_expr_mut(&mut f.body);
    }
    Some(out)
}

impl Emitter<'_> {
    /// `bytes.same8#(a, i, b, j)`: both windows' room tests (the one every
    /// read and set asks, `bytes_room`), then the two 8-byte words' first
    /// differing byte: 8 when `x = wa ^ wb` is zero, and otherwise the byte
    /// the lowest set bit of `x` lies in (little-endian, so the lowest byte
    /// is the first). Out of room answers 0. `a` and `b` are read by borrow.
    ///
    /// That byte is read off `x & -x`, the lowest set bit alone, by three
    /// masks: it lies in the upper half of the word (4), in the upper half
    /// of its half (2), in the upper byte of its pair (1). A count of
    /// trailing zeros would say the same in one instruction, and the
    /// emitter's instruction set has none: it is closed, and the VM that
    /// runs a shipped artifact holds it to exactly that set (almide-wasm-vm,
    /// REQ-VM-2). The masks cost about four cycles once per run.
    pub(crate) fn lower_bytes_same8(&mut self, a: &IrExpr, i: &IrExpr, b: &IrExpr, j: &IrExpr) -> ArmResult {
        let mut held = [0u32; 4];
        for (k, (arg, bytes)) in [(a, true), (i, false), (b, true), (j, false)].into_iter().enumerate() {
            self.lower_arg(arg, Some(if bytes { BYTES } else { INT }), ArgMode::Borrow)?;
            held[k] = if bytes { self.hold_i32()? } else { self.hold_i64()? };
            self.f.instructions().local_set(held[k]);
        }
        let [ah, ih, bh, jh] = held;
        self.bytes_room(ah, ih, STEP as u8);
        self.f.instructions().if_(BlockType::Result(ValType::I64));
        self.bytes_room(bh, jh, STEP as u8);
        let mut ins = self.f.instructions();
        ins.if_(BlockType::Result(ValType::I64));
        ins.local_get(ah).local_get(ih).i32_wrap_i64().i32_add().i64_load(byte_k(0));
        ins.local_get(bh).local_get(jh).i32_wrap_i64().i32_add().i64_load(byte_k(0));
        // `i`'s hold is free once the address is pushed: it takes `x`, then `x & -x`.
        ins.i64_xor().local_tee(ih).i64_eqz().if_(BlockType::Result(ValType::I64));
        ins.i64_const(STEP);
        ins.else_();
        ins.local_get(ih).i64_const(0).local_get(ih).i64_sub().i64_and().local_set(ih);
        for (bit, mask) in LOWEST_BIT_IN.iter().enumerate() {
            ins.local_get(ih).i64_const(*mask as i64).i64_and().i64_const(0).i64_ne().i64_extend_i32_u();
            match bit {
                0 => ins.i64_const(2).i64_shl(),
                1 => ins.i64_const(1).i64_shl().i64_add(),
                _ => ins.i64_add(),
            };
        }
        ins.end();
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
