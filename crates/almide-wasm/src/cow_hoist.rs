//! #2150: the copy-on-write JUDGE an element store runs (`xs[i] = v` →
//! `call $cow(xs)`) is idempotent while nothing can share the list, so a
//! loop that only reads and writes a list's ELEMENTS runs it once per loop
//! entry instead of once per store.
//!
//! The judge returns its argument when the block is uniquely held (or not
//! heap-counted), and otherwise copies it, releases one source reference and
//! returns the fresh, uniquely-held copy. Either way the list is uniquely
//! held afterwards, and the ONLY way to make it shared again is to hand its
//! handle to something: a `Var` read of the list as a value (a bind, an
//! argument, a return, a capture), a rebinding, an explicit `RcInc`, or a
//! peephole list statement that takes the handle. An element READ (`xs[j]`)
//! or an element STORE does neither. So when the scan below proves that,
//! inside the loop (condition + body), the list is reached ONLY as the object
//! of `xs[j]` and the target of `xs[i] = v`, the first store's judge result
//! holds for every later store of that loop entry.
//!
//! The emitted shape is a per-loop-entry flag: cleared before the loop, and
//! each store runs `if !flag { xs = cow(xs); flag = 1 }` — a register test in
//! place of a call, a global compare and a load of the reference count.
//! fft's butterfly loop stores four times per iteration; per-store judging
//! was the bulk of its wasm/native gap (4.5x on the butterfly phase alone).
//!
//! The flag is not hoisted to an unconditional judge before the loop: a loop
//! that never stores would then copy a shared list it never writes, which is
//! an allocation the program did not have (the alloc ledgers may only go
//! down).
//!
//! THE PRE-JUDGE (#2980). The flag still leaves the judge's CALL inside the
//! loop body, cold but present: Cranelift has to keep every value live across
//! a call site that clobbers the caller-saved registers, and fft's butterfly
//! paid 2.4x for four never-taken `if !flag { call }` arms (measured by
//! deleting them from the emitted module: 60 -> 25 ms, native 20). So a
//! counting `for` loop whose body CERTAINLY stores into the list on its first
//! iteration — the store is a top-level statement and nothing before it (or
//! in it) can leave the body: no break / continue / `!` / guard / tail call —
//! judges once in the loop's PREHEADER, guarded by "the range is non-empty",
//! and its stores emit no judge at all. That moves the one judge the first
//! store would have run to just before the iteration it runs in: the same
//! copy, or none, on every run that does not abort, so the alloc ledgers do
//! not move. Reads before that first store see the same contents either way.
//!
//! THE `while` PRE-JUDGE (#3345). A `while` loop has no range to test, so
//! its preheader guard is the loop CONDITION itself, evaluated once more —
//! allowed only for an INERT condition ([`inert_cond`]): scalar variables,
//! literals, non-trapping scalar arithmetic and comparisons. Such a
//! condition has no effect, cannot trap, allocates nothing, charges no meter
//! and reads only scalar locals, so the extra evaluation is unobservable and
//! returns exactly what the loop's first check returns (nothing runs between
//! them but the judge, which touches only the list). The unrolled fast lane
//! (unroll.rs) enters its body only under `i < LIT-(K-1)`, which implies the
//! condition, so it too runs after the judge. fannkuchredux's flip loop
//! (`while lo < hi { let t = perm[lo]; perm[lo] = perm[hi]; perm[hi] = t; … }`)
//! kept a cold judge call in its hottest loop without this.
//!
//! BYTE BUFFERS (#3345 on `Bytes`). The same argument holds for a `Bytes`
//! local, whose in-place scalar stores are `b[i] = v` and the typed writers
//! (`bytes.__set_*(b, pos, x)`, what `bytes.put_*` is once its checked
//! wrapper is inlined: `if room then bytes.__set_*(b, ..) else
//! out_of_range(.., b, ..)`). None of them changes which block `b` names
//! once it is uniquely held, so the flag and the pre-judge apply as they do
//! to a list. The byte scan ([`byte_only_writes`]) differs from the list
//! scan in what it lets a loop do with the buffer besides storing:
//!
//! - `bytes.len(b)`, the room test and the scalar position reads take the
//!   buffer by borrow and answer a scalar (`bytes_rw::is_scalar_buffer_read`),
//!   so they share nothing;
//! - a call control does not come back from (`panic`, `process.exit`, a fn
//!   whose every path ends in one — diverge.rs) may be handed the buffer: no
//!   store runs after it. Its operands must be inert (variables, literals,
//!   scalar arithmetic), so nothing stores between the buffer's read and the
//!   call either. This is the checked writer's out-of-range arm.
//!
//! - the WINDOW stores (a fn declared `@writes_within` its receiver: a copy
//!   into it, a copy inside it, a fill; `bytes_rw::is_window_store`) write the
//!   block their receiver holds once the judge made it unique, exactly as a
//!   scalar store does, and a buffer a fn is declared to `@reads_only` (a
//!   window copy's source) is only borrowed (`bytes_rw::borrows_buffer`). A
//!   decoder's loop is these two and nothing else.
//!
//! Lists keep their own scan, unchanged, so no list loop's bytes move.
//!
//! THE FRAME PRE-JUDGE (#5013). A fn that writes a `mut` parameter in a
//! straight line — a header's three fields and a window copy, say — judged
//! it at every one of those stores, on every call. The loop argument holds
//! for the whole frame: when the body reaches the parameter ONLY through its
//! in-place stores, the borrowing reads and the reads its value leaves the
//! frame through ([`exit_reads`]: the result leaves and the `guard` exits,
//! after which no store of this frame runs), the first store's judge result
//! holds until the frame ends. And when the body's own statement list
//! certainly stores before anything can leave it ([`first_iteration_stores`]
//! over the body), that one judge runs at the frame's ENTRY and no store
//! emits one — the same copy, or none, on every run that does not abort. It
//! applies only where it removes a judge: two store sites or more.
//!
//! WHAT THE SCAN REFUSES, conservatively: every candidate when the loop holds
//! a lambda, a closure, a fan, an iterator chain or an inline-Rust node (each
//! can reach variables by id rather than through a `Var` read); a candidate
//! the loop binds, assigns, RC-adjusts, or hands to a map/field/peephole
//! statement; a list read through a cell or held in a global (the emitter
//! side, below).

use std::collections::{BTreeMap, BTreeSet, HashSet};

use almide_ir::visit::{walk_expr, walk_pattern, walk_stmt, IrVisitor};
use almide_ir::{CallTarget, IrExpr, IrExprKind, IrPattern, IrStmt, IrStmtKind, VarId};

// #3345's other loop-body companions (file budget of lib.rs): repeated
// bounds checks dropped, and the per-loop payload pointer.
#[path = "bounds_facts.rs"]
mod bounds_facts;
#[path = "payload_ptr.rs"]
pub(crate) mod payload_ptr;

/// At most this many flags per loop, and only while the i32 hold pool keeps
/// this much headroom for the body — a flag must never be what pushes a body
/// into the `hold-depth-i32` wall.
const MAX_FLAGS_PER_LOOP: usize = 2;
const HOLD_HEADROOM: u32 = crate::emitter::HOLD_I32_POOL / 2;

/// Does control come back from a call to this target? (`false` = it does.)
pub(crate) type NeverReturns<'a> = &'a dyn Fn(&CallTarget) -> bool;

#[derive(Default)]
struct Scan<'a> {
    /// Targets of `v[i] = …` — the candidates.
    written: BTreeSet<VarId>,
    /// How many store sites each candidate has.
    sites: BTreeMap<VarId, usize>,
    /// `Var` reads (by address) that are not escapes: the frame scan's exit
    /// reads ([`exit_reads`]). Empty for a loop.
    exits: HashSet<usize>,
    /// Vars the loop reaches as a value, rebinds, or RC-adjusts.
    escaped: BTreeSet<VarId>,
    /// A node that can reach a variable without a `Var` read.
    opaque: bool,
    /// The byte scan (module header): `Some` also reads the typed in-place
    /// stores as stores and lets the borrowing reads and a never-returning
    /// call go by. `None` is the list scan, as it always was.
    bytes: Option<NeverReturns<'a>>,
}

impl Scan<'_> {
    fn escape(&mut self, v: VarId) {
        self.escaped.insert(v);
    }

    fn store(&mut self, v: VarId) {
        self.written.insert(v);
        *self.sites.entry(v).or_default() += 1;
    }

    /// The byte scan's own reading of a call; `true` = handled, do not walk.
    fn byte_call(&mut self, target: &CallTarget, args: &[IrExpr]) -> bool {
        let Some(never_returns) = self.bytes else { return false };
        if let (CallTarget::Module { module, func, .. }, Some(IrExprKind::Var { id })) =
            (target, args.first().map(|a| &a.kind))
        {
            let (m, f) = (module.as_str(), func.as_str());
            let store = crate::bytes_rw::is_scalar_buffer_store(m, f) || crate::bytes_rw::is_window_store(m, f);
            if store || crate::bytes_rw::borrows_buffer(m, f, 0) {
                if store {
                    self.store(*id);
                }
                for (k, a) in args.iter().enumerate().skip(1) {
                    // A buffer the op only borrows (a window copy's source)
                    // is read, not shared.
                    let lent = matches!(a.kind, IrExprKind::Var { .. }) && crate::bytes_rw::borrows_buffer(m, f, k);
                    if !lent {
                        self.visit_expr(a);
                    }
                }
                return true;
            }
        }
        never_returns(target) && args.iter().all(inert_operand)
    }
}

/// An operand that runs nothing: a variable, a literal, or inert scalar
/// arithmetic ([`inert_cond`]).
fn inert_operand(e: &IrExpr) -> bool {
    matches!(e.kind, IrExprKind::Var { .. } | IrExprKind::LitStr { .. }) || inert_cond(e)
}

pub(crate) fn is_opaque(kind: &IrExprKind) -> bool {
    matches!(
        kind,
        IrExprKind::Lambda { .. }
            | IrExprKind::ClosureCreate { .. }
            | IrExprKind::EnvLoad { .. }
            | IrExprKind::IterChain { .. }
            | IrExprKind::InlineRust { .. }
            | IrExprKind::RenderedCall { .. }
            | IrExprKind::Fan { .. }
    )
}

impl IrVisitor for Scan<'_> {
    fn visit_expr(&mut self, expr: &IrExpr) {
        if let IrExprKind::Call { target, args, .. } = &expr.kind
            && self.byte_call(target, args)
        {
            return;
        }
        match &expr.kind {
            // An element read shares nothing: walk the index only.
            IrExprKind::IndexAccess { object, index } if matches!(object.kind, IrExprKind::Var { .. }) => {
                self.visit_expr(index);
                return;
            }
            IrExprKind::Var { id } if !self.exits.contains(&(std::ptr::from_ref(expr) as usize)) => self.escape(*id),
            k if is_opaque(k) => self.opaque = true,
            _ => {}
        }
        walk_expr(self, expr);
    }

    fn visit_stmt(&mut self, stmt: &IrStmt) {
        match &stmt.kind {
            IrStmtKind::IndexAssign { target, index, value } => {
                self.store(*target);
                self.visit_expr(index);
                self.visit_expr(value);
                return;
            }
            IrStmtKind::Bind { var, .. }
            | IrStmtKind::Assign { var, .. }
            | IrStmtKind::RcInc { var }
            | IrStmtKind::RcDec { var } => self.escape(*var),
            IrStmtKind::MapInsert { target, .. }
            | IrStmtKind::FieldAssign { target, .. }
            | IrStmtKind::ListSwap { target, .. }
            | IrStmtKind::ListReverse { target, .. }
            | IrStmtKind::ListRotateLeft { target, .. } => self.escape(*target),
            IrStmtKind::ListCopySlice { dst, src, .. } => {
                self.escape(*dst);
                self.escape(*src);
            }
            _ => {}
        }
        walk_stmt(self, stmt);
    }

    fn visit_pattern(&mut self, pat: &IrPattern) {
        if let IrPattern::Bind { var, .. } | IrPattern::As { var, .. } = pat {
            self.escape(*var);
        }
        walk_pattern(self, pat);
    }
}

/// A node that can leave the loop body before the statements after it run
/// (an abort ends the run, so it is not one: no later state is observable).
#[derive(Default)]
struct Exits(bool);

impl IrVisitor for Exits {
    fn visit_expr(&mut self, expr: &IrExpr) {
        if matches!(
            expr.kind,
            IrExprKind::Break
                | IrExprKind::Continue
                | IrExprKind::Try { .. }
                | IrExprKind::Unwrap { .. }
                | IrExprKind::TailCall { .. }
                // #3463: a fan block's err returns from a non-main frame.
                | IrExprKind::Fan { .. }
        ) {
            self.0 = true;
            return;
        }
        walk_expr(self, expr);
    }

    fn visit_stmt(&mut self, stmt: &IrStmt) {
        if matches!(stmt.kind, IrStmtKind::Guard { .. }) {
            self.0 = true;
            return;
        }
        walk_stmt(self, stmt);
    }
}

/// The lists every iteration of this body stores into before anything can
/// leave it: top-level `v[i] = x` statements up to the first statement that
/// might exit (that statement's own store is not certain, so it stops the
/// scan before counting). VarId order, for deterministic bytes.
pub(crate) fn first_iteration_stores(body: &[IrStmt], never_returns: NeverReturns<'_>) -> Vec<VarId> {
    let mut out = BTreeSet::new();
    for st in body {
        let mut exits = Exits::default();
        exits.visit_stmt(st);
        if exits.0 {
            break;
        }
        match &st.kind {
            IrStmtKind::IndexAssign { target, .. } => {
                out.insert(*target);
            }
            IrStmtKind::Expr { expr } => out.extend(certain_byte_store(expr, never_returns)),
            _ => {}
        }
    }
    out.into_iter().collect()
}

/// The byte buffer this statement certainly stores into, on every run that
/// goes on: a typed in-place store or a window store on a bare variable (its
/// judge runs before its own room test, so it always runs), or the checked writer's `if room
/// then <that store> else <a call control does not come back from>` — under
/// the argument binds the inliner may put in front of it.
fn certain_byte_store(e: &IrExpr, never_returns: NeverReturns<'_>) -> Option<VarId> {
    match &e.kind {
        IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. }
            if crate::bytes_rw::is_scalar_buffer_store(module.as_str(), func.as_str())
                || crate::bytes_rw::is_window_store(module.as_str(), func.as_str()) =>
        {
            match args.first().map(|a| &a.kind) {
                Some(IrExprKind::Var { id }) => Some(*id),
                _ => None,
            }
        }
        IrExprKind::If { then, else_, .. } => {
            let stored = certain_byte_store(then, never_returns)?;
            matches!(&else_.kind, IrExprKind::Call { target, .. } if never_returns(target)).then_some(stored)
        }
        IrExprKind::Block { stmts, expr: Some(tail) }
            if stmts.iter().all(|s| matches!(s.kind, IrStmtKind::Bind { .. })) =>
        {
            certain_byte_store(tail, never_returns)
        }
        IrExprKind::Block { stmts, expr } if expr.as_ref().is_none_or(|t| matches!(t.kind, IrExprKind::Unit)) => {
            let (last, binds) = stmts.split_last()?;
            let IrStmtKind::Expr { expr: store } = &last.kind else { return None };
            binds
                .iter()
                .all(|s| matches!(s.kind, IrStmtKind::Bind { .. }))
                .then(|| certain_byte_store(store, never_returns))
                .flatten()
        }
        _ => None,
    }
}

/// A loop condition the `while` pre-judge may evaluate one extra time: no
/// effect, no trap, no allocation, no call — scalar `Var`s and literals
/// under wrapping `+ - *` and comparisons (`and`/`or` short-circuit into
/// control flow, `/` and `%` can trap: both refused).
pub(crate) fn inert_cond(e: &IrExpr) -> bool {
    use almide_ir::BinOp as B;
    let scalar = matches!(e.ty, almide_types::types::Ty::Int | almide_types::types::Ty::Float | almide_types::types::Ty::Bool);
    scalar
        && match &e.kind {
            IrExprKind::Var { .. } | IrExprKind::LitInt { .. } | IrExprKind::LitFloat { .. } | IrExprKind::LitBool { .. } => true,
            IrExprKind::UnOp { operand, .. } => inert_cond(operand),
            IrExprKind::BinOp { op, left, right } => {
                matches!(
                    op,
                    B::AddInt | B::SubInt | B::MulInt | B::AddFloat | B::SubFloat | B::MulFloat
                        | B::Eq | B::Neq | B::Lt | B::Gt | B::Lte | B::Gte
                ) && inert_cond(left)
                    && inert_cond(right)
            }
            _ => false,
        }
}

/// The lists a loop (its condition and body) stores into and otherwise
/// reaches only through element reads, in VarId order (deterministic bytes).
pub(crate) fn element_only_writes(cond: Option<&IrExpr>, body: &[IrStmt]) -> Vec<VarId> {
    let mut scan = Scan::default();
    if let Some(c) = cond {
        scan.visit_expr(c);
    }
    for st in body {
        scan.visit_stmt(st);
    }
    if scan.opaque {
        return Vec::new();
    }
    scan.written.difference(&scan.escaped).copied().collect()
}

/// The byte buffers a loop (its condition and body) stores into in place and
/// otherwise only borrows (module header), in VarId order.
pub(crate) fn byte_only_writes(
    cond: Option<&IrExpr>,
    body: &[IrStmt],
    never_returns: NeverReturns<'_>,
) -> Vec<VarId> {
    let mut scan = Scan { bytes: Some(never_returns), ..Scan::default() };
    if let Some(c) = cond {
        scan.visit_expr(c);
    }
    for st in body {
        scan.visit_stmt(st);
    }
    if scan.opaque {
        return Vec::new();
    }
    scan.written.difference(&scan.escaped).copied().collect()
}

pub(crate) fn exit_leaves(e: &IrExpr, out: &mut HashSet<usize>) {
    match &e.kind {
        IrExprKind::Var { .. } => {
            out.insert(std::ptr::from_ref(e) as usize);
        }
        IrExprKind::Block { expr: Some(t), .. } => exit_leaves(t, out),
        IrExprKind::If { then, else_, .. } => {
            exit_leaves(then, out);
            exit_leaves(else_, out);
        }
        IrExprKind::Match { arms, .. } => arms.iter().for_each(|a| exit_leaves(&a.body, out)),
        // A half is an exit only when nothing is evaluated after it: in
        // `(p, { p[0] = 1; 2 })` the store runs with `p` already shared.
        IrExprKind::Tuple { elements } => {
            elements.iter().rev().take_while(|x| matches!(x.kind, IrExprKind::Var { .. })).for_each(|x| exit_leaves(x, out));
        }
        _ => {}
    }
}

/// The reads a frame's value leaves through: a variable at a result leaf of
/// the body (its tail, the arms of a tail `if` / `match`, the trailing
/// variable halves of a tail tuple) or of a `guard`'s exit value. The frame ends with that read, so no
/// store of this frame runs after it. A lambda's guards are the lambda's.
fn exit_reads(body: &IrExpr) -> HashSet<usize> {
    use exit_leaves as leaf;
    struct Guards(HashSet<usize>);
    impl IrVisitor for Guards {
        fn visit_expr(&mut self, e: &IrExpr) {
            if !matches!(e.kind, IrExprKind::Lambda { .. }) {
                walk_expr(self, e);
            }
        }
        fn visit_stmt(&mut self, s: &IrStmt) {
            if let IrStmtKind::Guard { else_, .. } = &s.kind {
                leaf(else_, &mut self.0);
            }
            walk_stmt(self, s);
        }
    }
    let mut guards = Guards(HashSet::new());
    leaf(body, &mut guards.0);
    guards.visit_expr(body);
    guards.0
}

/// [`first_iteration_stores`] for a FRAME. The move-mode forms hold the
/// fn's own statements in a value block (`{ let r = { … }; (r, p) }`,
/// `{ { … }; p }`), whose statements run in order as part of the statement
/// that holds them, so the walk goes through such a block and then through
/// its value. `false`: something before the end may leave the frame, and the
/// stores collected so far are the certain ones.
fn frame_certain_stores(stmts: &[IrStmt], never_returns: NeverReturns<'_>, out: &mut BTreeSet<VarId>) -> bool {
    for st in stmts {
        let held = match &st.kind {
            IrStmtKind::Bind { value, .. } => Some(value),
            IrStmtKind::Expr { expr } => Some(expr),
            _ => None,
        };
        if let Some(IrExpr { kind: IrExprKind::Block { stmts: inner, expr: value }, .. }) = held {
            if !frame_certain_stores(inner, never_returns, out) {
                return false;
            }
            if let Some(v) = value {
                let mut exits = Exits::default();
                exits.visit_expr(v);
                if exits.0 {
                    return false;
                }
                out.extend(certain_byte_store(v, never_returns));
            }
            continue;
        }
        let mut exits = Exits::default();
        exits.visit_stmt(st);
        if exits.0 {
            return false;
        }
        match &st.kind {
            IrStmtKind::IndexAssign { target, .. } => {
                out.insert(*target);
            }
            IrStmtKind::Expr { expr } => out.extend(certain_byte_store(expr, never_returns)),
            _ => {}
        }
    }
    true
}

/// The buffers a whole frame stores into in place at two sites or more and
/// otherwise only borrows or hands back (module header, the frame
/// pre-judge), in VarId order. One scan for lists and byte buffers: the byte
/// scan's extra allowances are byte ops, which no list reaches.
pub(crate) fn frame_only_writes(body: &IrExpr, never_returns: NeverReturns<'_>) -> Vec<VarId> {
    let mut scan = Scan { bytes: Some(never_returns), exits: exit_reads(body), ..Scan::default() };
    scan.visit_expr(body);
    if scan.opaque {
        return Vec::new();
    }
    scan.sites.iter().filter(|&(v, n)| *n >= 2 && !scan.escaped.contains(v)).map(|(v, _)| *v).collect()
}

struct Reaching<'a, 'b> {
    em: &'a crate::emitter::Emitter<'b>,
    key: crate::GVar,
    hit: bool,
}

impl IrVisitor for Reaching<'_, '_> {
    fn visit_expr(&mut self, expr: &IrExpr) {
        match &expr.kind {
            IrExprKind::Call { target, .. } | IrExprKind::TailCall { target, .. } => self.hit |= self.em.call_reaches(target, self.key),
            IrExprKind::FnRef { .. } => self.hit = true,
            _ => {}
        }
        walk_expr(self, expr);
    }
}

impl crate::emitter::Emitter<'_> {
    /// The frame pre-judge (module header, #5013): judge each `mut` param
    /// the body certainly stores into, and reaches no other way, once at
    /// entry — and mark it so its stores skip the judge for the whole frame.
    pub(crate) fn prejudge_frame_stores(&mut self, body: &IrExpr) {
        let IrExprKind::Block { stmts, .. } = &body.kind else { return };
        let mut certain = BTreeSet::new();
        frame_certain_stores(stmts, &|t| self.never_returns(t), &mut certain);
        let only = frame_only_writes(body, &|t| self.never_returns(t));
        if self.callers_unshare_mut_params() {
            certain.extend(only.iter().copied());
        }
        for v in certain {
            let Some(&(idx, ty)) = self.locals.get(&v) else { continue };
            let buffer = matches!(ty, crate::SliceTy::List(_)) || ty == crate::bytes::BYTES;
            if buffer && only.contains(&v) && self.rc_frame_params.contains(&idx) && !self.cells.contains(&v) {
                self.emit_prejudge_cow(v);
                self.cow_prejudged.insert(v);
            }
        }
    }

    fn callers_unshare_mut_params(&self) -> bool {
        let Some(own) = self.self_index else { return false };
        self.table.infos.iter().find(|i| i.wasm_index == own).is_some_and(|i| i.param_mut.contains(&true) && i.param_mut == i.param_mut_decl)
    }

    /// Clear one judged-flag per element-only list of this loop, before the
    /// loop. Returns the vars it added, for `drop_cow_flags`.
    pub(crate) fn hoist_cow_flags(
        &mut self,
        cond: Option<&IrExpr>,
        body: &[IrStmt],
    ) -> Result<Vec<VarId>, crate::EmitError> {
        let mut added = Vec::new();
        // Lists first, by their own scan, so a list loop's flags are the
        // ones it always had; byte buffers take what room is left.
        let lists = element_only_writes(cond, body);
        let bytes = byte_only_writes(cond, body, &|t| self.never_returns(t));
        for (v, is_bytes) in lists.into_iter().map(|v| (v, false)).chain(bytes.into_iter().map(|v| (v, true))) {
            if added.len() >= MAX_FLAGS_PER_LOOP || self.hold_i32_depth >= HOLD_HEADROOM {
                break;
            }
            if self.cow_flags.contains_key(&v) || self.cells.contains(&v) {
                continue; // an enclosing loop's flag already covers it / a cell
            }
            if self.rc_frame_params.contains(&self.locals.get(&v).map_or(u32::MAX, |l| l.0)) && self.cow_prejudged.contains(&v) {
                continue; // the frame's entry judged it (the frame pre-judge)
            }
            let admitted = match self.locals.get(&v) {
                Some(&(_, crate::SliceTy::List(_))) => !is_bytes,
                Some(&(_, ty)) => is_bytes && ty == crate::bytes::BYTES,
                None => false, // a global
            };
            if !admitted {
                continue;
            }
            let flag = self.hold_i32()?;
            self.f.instructions().i32_const(0).local_set(flag);
            self.cow_flags.insert(v, flag);
            added.push(v);
        }
        Ok(added)
    }

    /// Control does not come back from a call to `t`: the builtin aborts, or
    /// a program fn whose every path ends in one (diverge.rs) — except a
    /// callee answering a Result block, which comes back with an err a `!`
    /// inside it propagated (`witness_diverged` draws the same line).
    pub(crate) fn never_returns(&self, t: &CallTarget) -> bool {
        if crate::emitter::diverge::is_diverging_call(t) {
            return true;
        }
        let callee = match t {
            CallTarget::Named { name } => self.resolve_named_fn(name.as_str()),
            CallTarget::Module { module, func, .. } => self.table.by_name.get(&format!("{module}.{func}")).copied(),
            _ => None,
        };
        callee.is_some_and(|j| {
            let info = &self.table.infos[j];
            info.diverges && !matches!(info.ret, Some(crate::SliceTy::Result(..)))
        })
    }

    /// Is a judge of local `v` hoisted out of the store being emitted — by a
    /// flag of an enclosing loop, or by that loop's pre-judge?
    pub(crate) fn cow_hoisted(&self, v: VarId) -> bool {
        self.cow_prejudged.contains(&v) || self.cow_flags.contains_key(&v)
    }

    /// The pre-judge (module header, #2980; `while`, #3345): judge each list
    /// its body certainly stores into on the first iteration once, before
    /// the loop, when `emit_runs` (which pushes an i32: the loop runs at
    /// least once) holds — and mark it so the loop's stores skip the judge.
    /// An enclosing loop's flag is honoured and set, so that loop's other
    /// stores stay consistent. Returns the vars it marked, for
    /// `drop_prejudged`.
    pub(crate) fn prejudge_first_stores(
        &mut self,
        cond: Option<&IrExpr>,
        body: &[IrStmt],
        emit_runs: &dyn Fn(&mut Self) -> Result<(), crate::EmitError>,
    ) -> Result<Vec<VarId>, crate::EmitError> {
        let certain = first_iteration_stores(body, &|t| self.never_returns(t));
        if certain.is_empty() {
            return Ok(Vec::new());
        }
        let only = element_only_writes(cond, body);
        let only_bytes = byte_only_writes(cond, body, &|t| self.never_returns(t));
        let cands: Vec<VarId> = certain
            .into_iter()
            .filter(|v| {
                !self.cow_prejudged.contains(v)
                    && !self.cells.contains(v)
                    && match self.locals.get(v) {
                        Some(&(_, crate::SliceTy::List(_))) => only.contains(v),
                        Some(&(_, ty)) => ty == crate::bytes::BYTES && only_bytes.contains(v),
                        None => false,
                    }
            })
            .collect();
        if cands.is_empty() {
            return Ok(cands);
        }
        emit_runs(self)?;
        self.f.instructions().if_(wasm_encoder::BlockType::Empty);
        for v in &cands {
            self.emit_prejudge_cow(*v);
        }
        self.f.instructions().end();
        self.cow_prejudged.extend(cands.iter().copied());
        Ok(cands)
    }

    pub(crate) fn judged_run(&self, prev: &IrStmt, cur: &IrStmt) -> Option<VarId> {
        let IrStmtKind::Expr { expr } = &cur.kind else { return None };
        self.judged_after(Some(prev), expr)
    }

    pub(crate) fn judged_after(&self, prev: Option<&IrStmt>, cur: &IrExpr) -> Option<VarId> {
        let IrStmtKind::Expr { expr: before } = &prev?.kind else { return None };
        let g = self.run_store(cur)?;
        (self.run_store(before) == Some(g)).then_some(g)
    }

    fn run_store(&self, expr: &IrExpr) -> Option<VarId> {
        let never = |t: &CallTarget| self.never_returns(t);
        let g = certain_byte_store(expr, &never)?;
        if !matches!(self.mut_var(&g), Some((_, ty, true)) if ty == crate::bytes::BYTES) {
            return None;
        }
        let mut scan = Scan { bytes: Some(&never), ..Scan::default() };
        scan.visit_expr(expr);
        let mut calls = Reaching { em: self, key: (self.var_space, g), hit: false };
        calls.visit_expr(expr);
        (!scan.opaque && !scan.escaped.contains(&g) && !calls.hit).then_some(g)
    }

    fn call_reaches(&self, target: &CallTarget, key: crate::GVar) -> bool {
        let callee = match target {
            CallTarget::Named { name } => self.resolve_named_fn(name.as_str()),
            CallTarget::Module { module, func, .. } => self.table.by_name.get(&format!("{module}.{func}")).copied(),
            CallTarget::Method { .. } | CallTarget::Computed { .. } => return true,
        };
        callee.is_some_and(|j| !matches!(self.work.global_reach.borrow().get(j), Some(Some(set)) if !set.contains(&key)))
    }

    pub(crate) fn emit_read_judged_global(&mut self, id: VarId, idx: u32) {
        self.f.instructions().global_get(idx);
        if let Some(holder) = self.witness_holder(id, true) {
            self.witness_judged_earlier(holder);
        }
        self.witness_mut_rebind(id, true);
    }

    /// Unmark one loop's pre-judged lists.
    pub(crate) fn drop_prejudged(&mut self, added: Vec<VarId>) {
        for v in added {
            self.cow_prejudged.remove(&v);
        }
    }

    /// Release one loop's flags, innermost hold first.
    pub(crate) fn drop_cow_flags(&mut self, added: Vec<VarId>) {
        for v in added.into_iter().rev() {
            self.cow_flags.remove(&v);
            self.release_i32();
        }
    }

    /// The judged-flag of `v`, when an enclosing loop hoisted one.
    pub(crate) fn cow_flag_of(&self, v: VarId) -> Option<u32> {
        self.cow_flags.get(&v).copied()
    }
}
