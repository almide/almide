//! Small scalar-fn inlining on the structural leg (#2980): a call to a small
//! function whose params, result and every intermediate value are scalars is
//! replaced by its body — a block that binds the arguments, then the callee's
//! own `let`s and tail, all under fresh VarIds of the caller's space.
//!
//! Why here and not only in `almide_mir::lower::inline_small_scalar_fns`: that
//! pass reduces a callee to ONE expression by substituting its `let`s away,
//! and admits only main-program callees. Both limits leave the hot stdlib
//! kernels as calls — the self-hosted trig kernels (`__k_sin`, `__k_cos`, the
//! reduction's medium path) bind a value and read it five times, which
//! substitution would duplicate past its node cap — and a call is what the
//! wasm leg pays for them: wasmtime inlines nothing unless `-C inlining` is
//! set, and a cold call site in a hot body also costs registers across it.
//! Binding instead of substituting keeps each value computed once.
//!
//! WHAT IS ADMITTED (conservative; a decline keeps the call):
//!   - the callee is a function of the SAME var space as the caller (the main
//!     program, or one module), reached by a `Named` call whose name no entry
//!     function also spells. An intra-module call resolves to the module's
//!     own fn first (`Emitter::resolve_named_fn`), so admitting it would be
//!     sound; declining it is the conservative side, and callees are keyed per
//!     space, so a call never inlines another space's same-spelled fn
//!     (#3831);
//!   - not effect, not a test, no generics, not `main`, not recursive into
//!     itself, arity matches; neither side is a `scoped` fn or an outlined
//!     `scoped { … }` block (#1997: the region window around a call there is
//!     an obligation, and inlining would take the call away);
//!   - params and result are Int / Float / Bool or a fixed-width integer
//!     (Int8 .. UInt64, an i64 slot like Int), and the body is built only
//!     from literals, variables, unary/binary operators, `if`, blocks of
//!     immutable scalar `let`s, and calls (a `Named` call of the same space,
//!     or a scalar `prim.*` op) whose arguments and result are scalars —
//!     nothing that can leave the body early (`!`, `guard`, `break`), no loop,
//!     no heap value, so there is no ownership event to move;
//!   - the body is tiny (the node cap below, a trapping operator weighing
//!     what its guard costs): the module must not grow for it.
//!   - ONE heap shape is admitted besides scalars (#4550): a read-only
//!     `Bytes` param (not `mut`) whose argument at the site is a bare
//!     variable, and which the body only hands, as a bare variable, to a
//!     module call (`bytes.len(b)`). The variable is substituted, never
//!     bound, so the inlined body reads the caller's own block: no `let`
//!     of a heap value, no RC event, nothing that outlives the call. This is
//!     what a bounds predicate over a byte buffer is (`bytes.fits`, which
//!     every typed `get_*` / `put_*` of the byte IO matrix calls), so the
//!     matrix's wrappers stop paying a call and an RC inc/dec around it
//!     per access — decided from each declaration's own body and the node
//!     cap, not from a list of names.
//!   - a MODULE call with scalar arguments and a scalar result is admitted
//!     when it IS the body — a forwarder, whose copy is a call for a call, so
//!     the module does not grow — and a callee whose body names nothing of
//!     its own var space — no `Named`
//!     call, no `let`, no variable but its params — inlines ACROSS spaces at a `module.fn(..)` site
//!     (#4550): such a body means the same in every space. This is what a
//!     generic conversion's specialization is (`float.from[S: Numeric]` is
//!     `x.__to_float()`, which mono makes `int.__to_float(x)` for an Int),
//!     so the wrapper stops costing a call at every conversion site.
//!     A body that is calls and nothing else — module calls nested over
//!     params and literals, `int.__to_uint8(int.band(a, b))` — is admitted
//!     the same way: its copy makes the same calls the callee makes. A
//!     self-hosted body also inlines at the surface it implements
//!     (`int.__from_uint64(x)` for `int_from_uint64`), the self-host
//!     registry's row read as the emitter reads it. The fixed-width
//!     integers' bit, shift and wrapping functions reach the loop that calls
//!     them as `int.*` operations this way.
//!
//! A scalar-returning body with a List param that forwards EVERY argument
//! once, in order, to one module call admits a List-producing call argument.
//! No parameter is bound or copied: the callee sees the original expressions
//! in the same order. Bare List variables keep their ordinary call and RC
//! witness; there is no producer chain to expose at such a site.
//!
//! ARGUMENTS keep call semantics: each is evaluated once, in order, into a
//! fresh `let` — except where the shared speculation rule
//! ([`almide_ir::speculation::is_speculation_safe`], #2958) says moving it is
//! unobservable: a speculation-safe argument whose param is read at most once
//! (or that is a bare variable or literal) is substituted instead of bound,
//! and so is an argument whose param the body reads once, first, before it
//! does anything else, when every later argument is trivial. A substituted
//! argument is read as its param's type, and the inlined value keeps the
//! call's type.
//! A `tail` call inside the callee becomes a plain call: it is no longer the
//! frame's last act (the emitter still returns through a call in the
//! caller's own tail position).
//!
//! Two byte-IO shapes are admitted at their own sites, decided from each
//! declaration's body: a checked in-place WRITER at its write-back site
//! (inline_calls/writers.rs, #4550) and a checked READER where its Option is
//! taken apart on the spot, `?? d` or a `match` (inline_calls/readers.rs,
//! #4944, run by `inline_checked_readers` before arg_temps names the Option).

use std::collections::{HashMap, HashSet};

use almide_ir::{CallTarget, IrExpr, IrExprKind, IrFunction, IrProgram, IrStmt, IrStmtKind, Mutability, VarId, VarTable};
use almide_ir::visit_mut::IrMutVisitor as _;
use almide_types::types::Ty;

mod readers;
mod writers;
pub use readers::reader_sites;
pub use writers::writer_sites;
use readers::reader_body;
use writers::writer_body;

/// Inline a callee this small (in weighted body nodes) at every site: its
/// body costs about what the call and its argument shuffling do, so the
/// module does not grow for it (the size ledgers are an axis too, #2980).
/// Measured before settling here: letting ~80-node callees inline at up to
/// a few sites won 7% on a trig-bound loop but grew the corpus 3.1% (+20%
/// on programs linking trig); a single-site tier for them still grew the
/// size ladder's wordfreq rung (the arguments' own locals), for <4%.
const MAX_SIZE: usize = 12;
/// The node weight of an operator that can trap (`/` `%` `**` by a
/// non-literal): its inline guard and abort frame are that much code.
const TRAP_WEIGHT: usize = 16;
/// Rounds: the second inlines what the first exposed, still under the cap.
const ROUNDS: usize = 2;

/// The pure scalar `prim.*` ops an inlined body may call (the Float/bit
/// floor the self-hosted math is written in). Anything touching memory,
/// allocation or the host is outside.
const PURE_PRIMS: &[&str] = &[
    "ffrombits", "fbits", "band", "bor", "bxor", "bshl", "bshr", "bshr_u", "f2i", "i2f", "feq", "fne",
    "flt", "fle", "fgt", "fge", "fadd", "fsub", "fmul", "fdiv", "fabs", "fneg", "fsqrt", "ffloor", "fceil",
    "fcopysign", "fnearest", "fmin", "fmax",
];

/// A value that rides one wasm scalar slot. The fixed-width integers are
/// i64 slots like Int: every operator node keeps its own type through the
/// copy, so a signed/unsigned distinction a body relies on moves with it.
fn is_scalar(ty: &Ty) -> bool {
    matches!(
        ty,
        Ty::Int
            | Ty::Float
            | Ty::Bool
            | Ty::Int8
            | Ty::Int16
            | Ty::Int32
            | Ty::Int64
            | Ty::UInt8
            | Ty::UInt16
            | Ty::UInt32
            | Ty::UInt64
    )
}

/// The one heap shape a candidate may take as a param (#4550): a byte buffer
/// it only reads, passed through as a bare variable.
fn is_byte_view(ty: &Ty) -> bool {
    matches!(ty, Ty::Bytes)
}

/// A bare variable naming a byte buffer: the only heap expression an
/// admitted body (or an admitted site's argument) may hold.
fn is_byte_view_var(e: &IrExpr) -> bool {
    matches!(e.kind, IrExprKind::Var { .. }) && is_byte_view(&e.ty)
}

/// The body-node count of an admissible body, or None when the body leaves
/// the admitted subset. `same_space` names the calls that stay calls.
fn admissible_size(e: &IrExpr, fns: &HashSet<String>) -> Option<usize> {
    let sub = |x: &IrExpr| admissible_size(x, fns);
    let n = match &e.kind {
        IrExprKind::LitInt { .. } | IrExprKind::LitFloat { .. } | IrExprKind::LitBool { .. } | IrExprKind::Var { .. } => {
            if !is_scalar(&e.ty) {
                return None;
            }
            1
        }
        // A trapping operator (the shared rule, #2958) emits its guard and
        // abort frame at every copy: weigh it like the code it becomes.
        IrExprKind::BinOp { op, left, right } => {
            let w = if almide_ir::speculation::binop_may_trap(*op, right) { TRAP_WEIGHT } else { 1 };
            w + sub(left)? + sub(right)?
        }
        IrExprKind::UnOp { operand, .. } => 1 + sub(operand)?,
        IrExprKind::If { cond, then, else_ } => 1 + sub(cond)? + sub(then)? + sub(else_)?,
        IrExprKind::Block { stmts, expr: Some(tail) } => {
            let mut n = 1 + sub(tail)?;
            for s in stmts {
                let IrStmtKind::Bind { mutability: Mutability::Let, ty, value, .. } = &s.kind else {
                    return None;
                };
                if !is_scalar(ty) {
                    return None;
                }
                n += 1 + sub(value)?;
            }
            n
        }
        IrExprKind::Call { target, args, .. } | IrExprKind::TailCall { target, args } => call_size(e, target, args, fns)?,
        _ => return None,
    };
    if !is_scalar(&e.ty) {
        return None;
    }
    Some(n)
}

/// A call's admissible size: a `Named` call of the same space or a pure
/// scalar prim, scalar arguments and result (split from `admissible_size`).
fn call_size(e: &IrExpr, target: &CallTarget, args: &[IrExpr], fns: &HashSet<String>) -> Option<usize> {
    let reads_a_view = args.iter().any(is_byte_view_var);
    let ok = match target {
        CallTarget::Named { name } => fns.contains(name.as_str()),
        CallTarget::Module { module, func, .. } if module.as_str() == "prim" => PURE_PRIMS.contains(&func.as_str()),
        // A module call that reads a byte-buffer param (`bytes.len(b)`): the
        // call itself stays as it is, only its place moves into the caller.
        CallTarget::Module { .. } => reads_a_view || args.iter().all(|a| is_scalar(&a.ty)),
        _ => false,
    };
    if !ok || !is_scalar(&e.ty) {
        return None;
    }
    let mut n = 1;
    for a in args {
        if is_byte_view_var(a) {
            n += 1;
            continue;
        }
        if !is_scalar(&a.ty) {
            return None;
        }
        n += admissible_size(a, fns)?;
    }
    Some(n)
}

fn calls_itself(e: &IrExpr, name: &str) -> bool {
    let mut found = false;
    visit(e, &mut |x| {
        if let IrExprKind::Call { target: CallTarget::Named { name: n }, .. }
        | IrExprKind::TailCall { target: CallTarget::Named { name: n }, .. } = &x.kind
            && n.as_str() == name
        {
            found = true;
        }
    });
    found
}

/// Pre-order walk over the admitted subset (the only shapes a candidate holds).
fn visit(e: &IrExpr, f: &mut dyn FnMut(&IrExpr)) {
    f(e);
    match &e.kind {
        IrExprKind::BinOp { left, right, .. } => {
            visit(left, f);
            visit(right, f);
        }
        IrExprKind::UnOp { operand, .. } => visit(operand, f),
        IrExprKind::If { cond, then, else_ } => {
            visit(cond, f);
            visit(then, f);
            visit(else_, f);
        }
        IrExprKind::Block { stmts, expr } => {
            for s in stmts {
                if let IrStmtKind::Bind { value, .. } = &s.kind {
                    visit(value, f);
                }
            }
            if let Some(t) = expr {
                visit(t, f);
            }
        }
        IrExprKind::Call { args, .. } | IrExprKind::TailCall { args, .. } => {
            for a in args {
                visit(a, f);
            }
        }
        _ => {}
    }
}

fn reads_of(body: &IrExpr, v: VarId) -> usize {
    let mut n = 0;
    visit(body, &mut |x| {
        if matches!(x.kind, IrExprKind::Var { id } if id == v) {
            n += 1;
        }
    });
    n
}

/// The variable a body reads before it does anything else: the leftmost
/// operand of its outermost calls and operators, when that is a variable.
fn first_read(body: &IrExpr) -> Option<VarId> {
    match &body.kind {
        IrExprKind::Var { id } => Some(*id),
        IrExprKind::Call { args, .. } | IrExprKind::TailCall { args, .. } => first_read(args.first()?),
        IrExprKind::BinOp { left, .. } => first_read(left),
        IrExprKind::UnOp { operand, .. } => first_read(operand),
        IrExprKind::If { cond, .. } => first_read(cond),
        _ => None,
    }
}

/// A body built only of calls over its params and literals
/// (`int.__to_uint8(int.band(a, b))` once the conversions are inlined):
/// its copy makes exactly the calls the callee would make, with no
/// operator, branch or `let` of its own.
fn is_call_tree(body: &IrExpr) -> bool {
    match &body.kind {
        IrExprKind::Call { target: CallTarget::Module { .. }, args, .. }
        | IrExprKind::TailCall { target: CallTarget::Module { .. }, args } => args.iter().all(|a| {
            matches!(
                a.kind,
                IrExprKind::Var { .. } | IrExprKind::LitInt { .. } | IrExprKind::LitFloat { .. } | IrExprKind::LitBool { .. }
            ) || is_call_tree(a)
        }),
        _ => false,
    }
}

#[derive(Clone)]
struct Callee {
    params: Vec<(VarId, Ty)>,
    /// The params' var infos from the callee's own table (a cross-space
    /// site binds a fresh var of the caller's table from them).
    infos: Vec<almide_ir::VarInfo>,
    body: IrExpr,
    /// The body names nothing of its own var space (no `Named` call, no
    /// `let`): it may inline at a `module.fn(..)` site of any space.
    portable: bool,
    /// One module call passing every param once, in declaration order.
    /// Argument expressions can be substituted without moving any work.
    ordered_forwarder: bool,
    /// A checked in-place writer (see `writer_body`), by its buffer param's
    /// index: admitted only at a write-back site of `module.fn(..)`
    /// (`Rewriter::splice_writers`), its own module's calls respelled.
    writer: Option<usize>,
    /// A checked reader (see `reader_body`): admitted only where its Option
    /// is taken apart on the spot (`Rewriter::reader_site`).
    reader: bool,
}

/// A module call with scalar arguments that reads no byte view: admitted only
/// in a FORWARDER (see `is_forwarder`).
fn has_scalar_module_call(body: &IrExpr) -> bool {
    let mut found = false;
    visit(body, &mut |x| {
        if let IrExprKind::Call { target: CallTarget::Module { module, .. }, args, .. }
        | IrExprKind::TailCall { target: CallTarget::Module { module, .. }, args } = &x.kind
            && module.as_str() != "prim"
            && !args.iter().any(is_byte_view_var)
        {
            found = true;
        }
    });
    found
}

/// A body that is ONE module call whose arguments are the params or literals
/// (`float.from[S]`'s specialization is `int.__to_float(x)`): inlining it
/// trades a call for a call, so the module never grows for it, and the call
/// it forwards to may be an inline arm.
fn is_forwarder(body: &IrExpr, params: &[VarId]) -> bool {
    let (IrExprKind::Call { target: CallTarget::Module { .. }, args, .. }
    | IrExprKind::TailCall { target: CallTarget::Module { .. }, args }) = &body.kind
    else {
        return false;
    };
    args.iter().all(|a| match &a.kind {
        IrExprKind::Var { id } => params.contains(id),
        IrExprKind::LitInt { .. } | IrExprKind::LitFloat { .. } | IrExprKind::LitBool { .. } => true,
        _ => false,
    })
}

/// A transparent forwarding body: f(a, b) = module.g(a, b), with no
/// omitted, duplicated or reordered parameter and no other computation.
/// Unlike general inlining this admits collection arguments: evaluating
/// g's arguments still evaluates exactly the original argument expressions,
/// once and in order. Exposing the original collection expression lets its
/// consumer fuse a chain (e.g. Numeric's sum wrappers), without a name list.
fn is_ordered_forwarder(body: &IrExpr, params: impl ExactSizeIterator<Item = VarId>) -> bool {
    let (IrExprKind::Call { target: CallTarget::Module { .. }, args, .. }
    | IrExprKind::TailCall { target: CallTarget::Module { .. }, args }) = &body.kind else {
        return false;
    };
    args.len() == params.len() && args.iter().zip(params).all(|(a, p)| {
        matches!(&a.kind, IrExprKind::Var { id } if *id == p)
    })
}

/// Whether a body names nothing of its own space — every variable is one of
/// its `params` (a module's top-level `let` is a var of that space too) — and
/// does not call `key` (its own `module.fn` spelling) again.
fn is_portable(body: &IrExpr, key: &str, params: &[VarId]) -> bool {
    let mut ok = true;
    visit(body, &mut |x| match &x.kind {
        IrExprKind::Var { id } if !params.contains(id) => ok = false,
        IrExprKind::Call { target: CallTarget::Named { .. }, .. }
        | IrExprKind::TailCall { target: CallTarget::Named { .. }, .. } => ok = false,
        IrExprKind::Call { target: CallTarget::Module { module, func, .. }, .. }
        | IrExprKind::TailCall { target: CallTarget::Module { module, func, .. }, .. }
            if format!("{}.{}", module.as_str(), func.as_str()) == key =>
        {
            ok = false
        }
        IrExprKind::Block { stmts, .. } if !stmts.is_empty() => ok = false,
        _ => {}
    });
    ok
}

/// Copy `e` with every bound var renamed to a fresh one of `vt` (`env` maps
/// the callee's vars to their replacement expressions); tail calls become
/// plain calls.
fn instantiate(e: &IrExpr, env: &mut HashMap<VarId, IrExpr>, vt: &mut VarTable) -> IrExpr {
    let kind = match &e.kind {
        // The replacement is read as this node's type: an earlier inlining
        // may have retyped the read (a `UInt64` param read as `Int`).
        IrExprKind::Var { id } => {
            return env.get(id).map(|r| IrExpr { ty: e.ty.clone(), ..r.clone() }).unwrap_or_else(|| e.clone());
        }
        IrExprKind::BinOp { op, left, right } => IrExprKind::BinOp {
            op: *op,
            left: Box::new(instantiate(left, env, vt)),
            right: Box::new(instantiate(right, env, vt)),
        },
        IrExprKind::UnOp { op, operand } => IrExprKind::UnOp { op: *op, operand: Box::new(instantiate(operand, env, vt)) },
        IrExprKind::If { cond, then, else_ } => IrExprKind::If {
            cond: Box::new(instantiate(cond, env, vt)),
            then: Box::new(instantiate(then, env, vt)),
            else_: Box::new(instantiate(else_, env, vt)),
        },
        IrExprKind::Block { stmts, expr } => {
            let mut out = Vec::with_capacity(stmts.len());
            for s in stmts {
                if let IrStmtKind::Bind { var, mutability, ty, value } = &s.kind {
                    let value = instantiate(value, env, vt);
                    let info = vt.get(*var).clone();
                    let fresh = vt.alloc(info.name, ty.clone(), *mutability, info.span);
                    env.insert(*var, IrExpr { kind: IrExprKind::Var { id: fresh }, ty: ty.clone(), span: None, def_id: None });
                    out.push(IrStmt { kind: IrStmtKind::Bind { var: fresh, mutability: *mutability, ty: ty.clone(), value }, span: s.span });
                }
            }
            IrExprKind::Block { stmts: out, expr: expr.as_ref().map(|t| Box::new(instantiate(t, env, vt))) }
        }
        IrExprKind::Call { target, args, type_args } => IrExprKind::Call {
            target: target.clone(),
            args: args.iter().map(|a| instantiate(a, env, vt)).collect(),
            type_args: type_args.clone(),
        },
        IrExprKind::TailCall { target, args } => IrExprKind::Call {
            target: target.clone(),
            args: args.iter().map(|a| instantiate(a, env, vt)).collect(),
            type_args: Vec::new(),
        },
        other => other.clone(),
    };
    IrExpr { kind, ..e.clone() }
}

/// The inlined form of one call as statements plus a tail: the argument
/// binds (or substitutions), the callee's own top-level `let`s renamed, then
/// its renamed tail.
fn inline_parts(c: &Callee, args: &[IrExpr], span: Option<almide_ir::Span>, vt: &mut VarTable) -> (Vec<IrStmt>, IrExpr) {
    let mut env = HashMap::new();
    let mut stmts = Vec::new();
    let trivial = |a: &IrExpr| {
        matches!(
            a.kind,
            IrExprKind::Var { .. } | IrExprKind::LitInt { .. } | IrExprKind::LitFloat { .. } | IrExprKind::LitBool { .. }
        )
    };
    // The body's first act is reading this param, once: the argument may
    // stand there instead of in a `let`, provided every later argument is
    // trivial, so nothing that ran before it in the call runs after it now.
    let leading = match first_read(&c.body) {
        Some(v) if reads_of(&c.body, v) == 1 => c.params.iter().position(|(pv, _)| *pv == v),
        _ => None,
    }
    .filter(|&k| args[k + 1..].iter().all(trivial));
    for (k, ((pv, pty), a)) in c.params.iter().zip(args).enumerate() {
        let once = reads_of(&c.body, *pv) <= 1;
        let sinks = c.writer.is_some() && once && crate::bytes_rw::is_total_read_expr(a);
        if c.ordered_forwarder
            || trivial(a)
            || sinks
            || leading == Some(k)
            || (almide_ir::speculation::is_speculation_safe(a) && once)
        {
            // Where the param stood, the argument is read as the param's
            // type: a self-hosted lane body takes `Int` where its surface
            // takes `UInt64`, and the operators reading it go by that type.
            env.insert(*pv, IrExpr { ty: pty.clone(), ..a.clone() });
        } else {
            let info = c.infos[k].clone();
            let fresh = vt.alloc(info.name, pty.clone(), Mutability::Let, info.span);
            env.insert(*pv, IrExpr { kind: IrExprKind::Var { id: fresh }, ty: pty.clone(), span: None, def_id: None });
            stmts.push(IrStmt {
                kind: IrStmtKind::Bind { var: fresh, mutability: Mutability::Let, ty: pty.clone(), value: a.clone() },
                span,
            });
        }
    }
    match instantiate(&c.body, &mut env, vt) {
        IrExpr { kind: IrExprKind::Block { stmts: inner, expr: Some(tail) }, .. } => {
            stmts.extend(inner);
            (stmts, *tail)
        }
        body => (stmts, body),
    }
}

/// The inlined form of one call in expression position: a block, or the bare
/// body when nothing needed binding. The value keeps the call's type (a lane
/// body's `Int` tail stands for the `UInt64` its surface returns).
fn inline_site(c: &Callee, args: &[IrExpr], site: &IrExpr, vt: &mut VarTable) -> IrExpr {
    let (stmts, tail) = inline_parts(c, args, site.span, vt);
    let tail = IrExpr { ty: site.ty.clone(), ..tail };
    if stmts.is_empty() {
        return IrExpr { span: site.span, ..tail };
    }
    IrExpr {
        kind: IrExprKind::Block { stmts, expr: Some(Box::new(tail)) },
        ty: site.ty.clone(),
        span: site.span,
        def_id: None,
    }
}

struct Rewriter<'a> {
    callees: &'a HashMap<String, Callee>,
    /// Portable callees of every module, keyed `module.fn` (cross-space sites).
    cross: &'a HashMap<String, Callee>,
    this: &'a str,
    vt: &'a mut VarTable,
    changed: bool,
    /// The checked-reader pass (`inline_checked_readers`): only reader
    /// sites are rewritten.
    readers_only: bool,
}

impl Rewriter<'_> {
    /// The callee a call inlines to here, when this site admits it.
    fn admit(&self, e: &IrExpr) -> Option<(Callee, Vec<IrExpr>)> {
        let (c, args) = match &e.kind {
            IrExprKind::Call { target: CallTarget::Named { name }, args, .. }
            | IrExprKind::TailCall { target: CallTarget::Named { name }, args } => {
                if name.as_str() == self.this {
                    return None;
                }
                let c = self.callees.get(name.as_str())?;
                if c.writer.is_some() || c.reader {
                    return None;
                }
                (c, args)
            }
            IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. }
            | IrExprKind::TailCall { target: CallTarget::Module { module, func, .. }, args } => {
                let c = self.cross.get(&format!("{}.{}", module.as_str(), func.as_str()))?;
                if c.writer.is_some() || c.reader {
                    return None;
                }
                // Another file's spans would name lines of that file in this
                // frame (a trap's location, the debug lines): the body takes
                // the site's span instead.
                let mut c = c.clone();
                Respan(e.span).visit_expr_mut(&mut c.body);
                return self.args_fit(&c, args).then(|| (c, args.clone()));
            }
            _ => return None,
        };
        if !self.args_fit(c, args) {
            return None;
        }
        Some((c.clone(), args.clone()))
    }

    /// The site's arguments match the callee's params (see `admit`).
    fn args_fit(&self, c: &Callee, args: &[IrExpr]) -> bool {
        if args.len() != c.params.len() {
            return false;
        }
        if c.ordered_forwarder {
            // Only expose a producer expression. A captured/bare list has
            // no chain to fuse; retaining its ordinary call also retains
            // the existing capture's RC events and certificate coverage.
            return args.iter().any(|a| {
                matches!(&a.ty, Ty::Applied(almide_types::types::constructor::TypeConstructorId::List, _))
                    && matches!(&a.kind, IrExprKind::Call { .. })
            }) && c.params.iter().zip(args).all(|((_, ty), a)| *ty == a.ty);
        }
        // A byte-buffer param takes a bare variable only: it is substituted,
        // so the inlined reads see the caller's block (inline_parts binds
        // nothing for a variable).
        c.params.iter().zip(args).all(|((_, pty), a)| {
            if is_byte_view(pty) { is_byte_view_var(a) } else { is_scalar(&a.ty) }
        })
    }

    /// A `let x = f(..)` statement inlines into the enclosing block's own
    /// statement list — `let`s, then `let x = tail` — instead of a block as
    /// the binding's value: the same order of evaluation, one frame shape
    /// the emitter (and its witness) already reads.
    fn splice_binds(&mut self, stmts: &mut Vec<IrStmt>) {
        let mut out = Vec::with_capacity(stmts.len());
        for st in std::mem::take(stmts) {
            if let IrStmtKind::Bind { var, mutability, ty, value } = &st.kind
                && let Some((c, args)) = self.admit(value)
            {
                let (pre, tail) = inline_parts(&c, &args, value.span, self.vt);
                out.extend(pre);
                out.push(IrStmt {
                    kind: IrStmtKind::Bind { var: *var, mutability: *mutability, ty: ty.clone(), value: IrExpr { span: value.span, ty: value.ty.clone(), ..tail } },
                    span: st.span,
                });
                self.changed = true;
                continue;
            }
            out.push(st);
        }
        *stmts = out;
    }

    fn expr(&mut self, e: &mut IrExpr) {
        if self.readers_only {
            almide_ir::visit_mut::walk_expr_mut(self, e);
            self.changed |= self.reader_site(e);
            return;
        }
        if let IrExprKind::Block { stmts, expr } = &mut e.kind {
            self.splice_writers(stmts, expr.as_deref());
            self.splice_binds(stmts);
        }
        almide_ir::visit_mut::walk_expr_mut(self, e);
        let Some((c, args)) = self.admit(e) else { return };
        *e = inline_site(&c, &args, e, self.vt);
        self.changed = true;
    }
}

/// Sets every node's span to one span (a cross-space body at its site).
struct Respan(Option<almide_ir::Span>);

impl almide_ir::visit_mut::IrMutVisitor for Respan {
    fn visit_expr_mut(&mut self, e: &mut IrExpr) {
        e.span = self.0;
        almide_ir::visit_mut::walk_expr_mut(self, e);
    }
}

impl almide_ir::visit_mut::IrMutVisitor for Rewriter<'_> {
    fn visit_expr_mut(&mut self, e: &mut IrExpr) {
        self.expr(e);
    }
}

/// The admitted callees of one var space.
/// A function no call is inlined into: an effect, test, generic, scoped or
/// entry function, a name declared more than once (`copies`), or one a local
/// shadows.
fn never_inlined(f: &IrFunction, copies: usize, shadowed: &HashSet<String>) -> bool {
    let name = f.name.as_str();
    f.is_effect
        || f.is_test
        || f.generics.as_ref().is_some_and(|g| !g.is_empty())
        || name == "main"
        || f.is_scoped_fn()
        || f.is_scoped_block_entry()
        || copies != 1
        || shadowed.contains(name)
}

fn callees_of(fns: &[IrFunction], shadowed: &HashSet<String>, vt: &VarTable, module: Option<&str>) -> HashMap<String, Callee> {
    let mut count: HashMap<&str, usize> = HashMap::new();
    for f in fns {
        *count.entry(f.name.as_str()).or_default() += 1;
    }
    let names: HashSet<String> =
        fns.iter().map(|f| f.name.as_str().to_string()).filter(|n| count[n.as_str()] == 1).collect();
    let mut out = HashMap::new();
    for f in fns {
        let name = f.name.as_str();
        if never_inlined(f, count[name], shadowed) {
            continue;
        }
        if let Some(m) = module
            && !calls_itself(&f.body, name)
            && let Some((k, body)) = writer_body(f, &names, m, fns)
        {
            let params = f.params.iter().map(|p| (p.var, p.ty.clone())).collect();
            let infos = f.params.iter().map(|p| vt.get(p.var).clone()).collect();
            out.insert(
                name.to_string(),
                Callee { params, infos, body, portable: true, ordered_forwarder: false, writer: Some(k), reader: false },
            );
            continue;
        }
        if let Some(m) = module
            && !calls_itself(&f.body, name)
            && let Some(body) = reader_body(f, &names, m, fns)
        {
            let params = f.params.iter().map(|p| (p.var, p.ty.clone())).collect();
            let infos = f.params.iter().map(|p| vt.get(p.var).clone()).collect();
            out.insert(name.to_string(), Callee { params, infos, body, portable: true, ordered_forwarder: false, writer: None, reader: true });
            continue;
        }
        if !is_scalar(&f.ret_ty) {
            continue;
        }
        // Only collection forwarding needs to expose an argument tree for
        // fusion. Keep scalar/byte-view inlining's existing substitution
        // policy, and avoid allocating a param-id vector for rejected fns.
        let ordered_forwarder = f.params.iter().any(|p| {
            matches!(&p.ty, Ty::Applied(almide_types::types::constructor::TypeConstructorId::List, _))
        }) && is_ordered_forwarder(&f.body, f.params.iter().map(|p| p.var));
        if !f.params.iter().all(|p| (ordered_forwarder || is_scalar(&p.ty) || is_byte_view(&p.ty)) && !p.is_mut)
            || calls_itself(&f.body, name)
        {
            continue;
        }
        let size = if ordered_forwarder {
            1 + f.params.len()
        } else {
            let Some(size) = admissible_size(&f.body, &names) else { continue };
            size
        };
        if size > MAX_SIZE {
            continue;
        }
        let pvars: Vec<VarId> = f.params.iter().map(|p| p.var).collect();
        // A scalar module call is admitted only in a body that is calls and
        // nothing else (a forwarder, or a tree of them): anywhere else its
        // copies would grow the module (measured: +0.9 KB on a 175 KB app
        // with every small body admitted).
        if has_scalar_module_call(&f.body) && !is_forwarder(&f.body, &pvars) && !is_call_tree(&f.body) {
            continue;
        }
        let params = f.params.iter().map(|p| (p.var, p.ty.clone())).collect();
        let infos = f.params.iter().map(|p| vt.get(p.var).clone()).collect();
        let portable = module.is_some_and(|m| is_portable(&f.body, &format!("{m}.{name}"), &pvars));
        out.insert(name.to_string(), Callee { params, infos, body: f.body.clone(), portable, ordered_forwarder, writer: None, reader: false });
    }
    out
}

/// The surfaces (`int.__to_uint64`) a self-hosted body implements, by the
/// body's own name (`int_to_uint64`): the self-host registry's rows, read
/// the way `Emitter::resolve_qualified` reads them, and only for an
/// implementation the emitter would call through its surface.
fn linked_surfaces(impl_fn: &str) -> Vec<&'static str> {
    if !crate::whitelist::registry_impl_admitted(impl_fn) {
        return Vec::new();
    }
    almide_types::self_host_registry::self_host_runtime()
        .iter()
        .flat_map(|(_, maps)| maps.iter())
        .filter(|(f, _)| *f == impl_fn)
        .map(|(_, surface)| *surface)
        .collect()
}

/// A call spelled by a self-hosted body's surface (`int.__from_uint64(x)`)
/// lowers to a call of that body, so a portable body inlines there as it
/// does at its own `module.fn` spelling. Declined (the call stays) where
/// the emitter would not pick that body: a function of the program spells
/// the surface itself, or more than one module defines the body's name.
fn add_linked_surfaces(cross: &mut HashMap<String, Callee>, linked: Vec<(&'static str, String, Callee)>, ir: &IrProgram) {
    for (surface, impl_fn, c) in linked {
        let Some((module, func)) = surface.split_once('.') else { continue };
        let spelled = ir
            .modules
            .iter()
            .any(|m| m.name.as_str() == module && m.functions.iter().any(|f| f.name.as_str() == func));
        let defs = ir.modules.iter().flat_map(|m| m.functions.iter()).filter(|f| f.name.as_str() == impl_fn).count();
        if spelled || defs != 1 || cross.contains_key(surface) {
            continue;
        }
        cross.insert(surface.to_string(), c);
    }
}

/// Inline every admitted call in every var space; None when nothing changed
/// (the common program is not cloned twice).
pub(crate) fn inline_small_scalar_calls(ir: &IrProgram) -> Option<IrProgram> {
    // A budget/timeout region meters calls deterministically (ALS-DT2):
    // removing one would move an observable charge, as for accum_tre.
    if crate::fuel::program_has_regions(ir) {
        return None;
    }
    // The A/B switch: the same program with every call kept.
    if almide_base::env::flag("ALMIDE_INLINE_OFF") {
        return None;
    }
    let entry_names: HashSet<String> = ir.functions.iter().map(|f| f.name.as_str().to_string()).collect();
    let mut out = ir.clone();
    let mut any = false;
    for _ in 0..ROUNDS {
        let mut changed = false;
        // Every module's portable callees, by the `module.fn` a site spells.
        let mut cross: HashMap<String, Callee> = HashMap::new();
        let mut linked: Vec<(&'static str, String, Callee)> = Vec::new();
        for m in &out.modules {
            let mname = m.name.as_str();
            for (name, c) in callees_of(&m.functions, &entry_names, &m.var_table, Some(mname)) {
                if c.portable {
                    for surface in linked_surfaces(&name) {
                        linked.push((surface, name.clone(), c.clone()));
                    }
                    cross.insert(format!("{mname}.{name}"), c);
                }
            }
        }
        add_linked_surfaces(&mut cross, linked, &out);
        let callees = callees_of(&out.functions, &HashSet::new(), &out.var_table, None);
        changed |= rewrite_space(&mut out.functions, &callees, &cross, &mut out.var_table, false);
        for m in out.modules.iter_mut() {
            let callees = callees_of(&m.functions, &entry_names, &m.var_table, Some(m.name.as_str()));
            changed |= rewrite_space(&mut m.functions, &callees, &cross, &mut m.var_table, false);
        }
        any |= changed;
        if !changed {
            break;
        }
    }
    any.then_some(out)
}

/// #4944: every checked-reader site — a reader's Option taken apart by `??`
/// or `match` on the spot (inline_calls/readers.rs) — read in place. Runs
/// BEFORE the argument-temporary binder (arg_temps.rs), which names such an
/// Option first and so hides the site; the guard's own calls inline later,
/// in `inline_small_scalar_calls`. None when nothing changed.
pub(crate) fn inline_checked_readers(ir: &IrProgram) -> Option<IrProgram> {
    if crate::fuel::program_has_regions(ir) || almide_base::env::flag("ALMIDE_INLINE_OFF") {
        return None;
    }
    let entry_names: HashSet<String> = ir.functions.iter().map(|f| f.name.as_str().to_string()).collect();
    let readers = |c: HashMap<String, Callee>| -> HashMap<String, Callee> { c.into_iter().filter(|(_, c)| c.reader).collect() };
    let mut cross: HashMap<String, Callee> = HashMap::new();
    for m in &ir.modules {
        let mname = m.name.as_str();
        for (name, c) in readers(callees_of(&m.functions, &entry_names, &m.var_table, Some(mname))) {
            cross.insert(format!("{mname}.{name}"), c);
        }
    }
    if cross.is_empty() {
        return None;
    }
    let mut out = ir.clone();
    let mut changed = rewrite_space(&mut out.functions, &HashMap::new(), &cross, &mut out.var_table, true);
    for m in out.modules.iter_mut() {
        let callees = readers(callees_of(&m.functions, &entry_names, &m.var_table, Some(m.name.as_str())));
        changed |= rewrite_space(&mut m.functions, &callees, &cross, &mut m.var_table, true);
    }
    changed.then_some(out)
}

fn rewrite_space(
    fns: &mut [IrFunction],
    callees: &HashMap<String, Callee>,
    cross: &HashMap<String, Callee>,
    vt: &mut VarTable,
    readers_only: bool,
) -> bool {
    if callees.is_empty() && cross.is_empty() {
        return false;
    }
    let mut changed = false;
    for f in fns.iter_mut() {
        // A region (#1997) is an obligation around the calls it holds: its
        // frames keep their calls.
        if f.is_scoped_fn() || f.is_scoped_block_entry() {
            continue;
        }
        let this = f.name.as_str().to_string();
        let mut r = Rewriter { callees, cross, this: &this, vt, changed: false, readers_only };
        let muts: Vec<VarId> = f.params.iter().filter(|p| p.is_mut).map(|p| p.var).collect();
        if !readers_only && !muts.is_empty() {
            r.splice_tail_writers(&mut f.body, &muts);
        }
        almide_ir::visit_mut::IrMutVisitor::visit_expr_mut(&mut r, &mut f.body);
        changed |= r.changed;
    }
    changed
}

