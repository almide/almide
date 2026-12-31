use crate::visit::{walk_expr, IrVisitor};
use crate::{CallTarget, IrExpr, IrExprKind, IrFunction, IrProgram, IrTopLet};
use almide_lang::types::Ty;

/// The prefixes of the deterministic-meter prims `fan.bounded` / `fan.race`
/// / `fan.timeout` lower to (`almide_rt_prim_budget_enter`, …). They have a
/// definition only on the metered legs (the wasm emitter, the v1 native
/// render, the interpreter); the v0 native codegen has none.
pub const METERED_PRIM_PREFIXES: &[&str] = &["almide_rt_prim_budget_", "almide_rt_prim_timeout_", RACE_PRIM_PREFIX];

const RACE_PRIM_PREFIX: &str = "almide_rt_prim_race_";

/// Does any fn or top-level let of `program` (its modules included) contain a
/// `RuntimeCall` whose symbol satisfies `pred`?
pub fn calls_runtime_symbol(program: &IrProgram, pred: impl Fn(&str) -> bool) -> bool {
    struct Finder<F> {
        pred: F,
        found: bool,
    }
    impl<F: Fn(&str) -> bool> IrVisitor for Finder<F> {
        fn visit_expr(&mut self, expr: &IrExpr) {
            if self.found {
                return;
            }
            if let IrExprKind::RuntimeCall { symbol, .. } = &expr.kind {
                if (self.pred)(symbol.as_str()) {
                    self.found = true;
                    return;
                }
            }
            walk_expr(self, expr);
        }
    }
    fn bodies<'a>(fns: &'a [IrFunction], lets: &'a [IrTopLet]) -> impl Iterator<Item = &'a IrExpr> {
        fns.iter().map(|f| &f.body).chain(lets.iter().map(|t| &t.value))
    }
    let mut f = Finder { pred, found: false };
    let all = bodies(&program.functions, &program.top_lets)
        .chain(program.modules.iter().flat_map(|m| bodies(&m.functions, &m.top_lets)));
    for body in all {
        f.visit_expr(body);
        if f.found {
            break;
        }
    }
    f.found
}

/// Does `program` call a deterministic-meter prim ([`METERED_PRIM_PREFIXES`])?
pub fn uses_metered_prims(program: &IrProgram) -> bool {
    calls_runtime_symbol(program, |s| METERED_PRIM_PREFIXES.iter().any(|p| s.starts_with(p)))
}

/// The name prefix of an outlined metered region (`fan.bounded` / `fan.race`
/// / `fan.timeout`): the frontend synthesizes `__almd_bounded_N` per region,
/// the metered-clone pass roots its call graph there, and the standard native
/// codegen hands each one to the v1-rendered region module (#3669).
pub const METERED_REGION_PREFIX: &str = "__almd_bounded_";

/// Is `name` an outlined metered region fn ([`METERED_REGION_PREFIX`])? A
/// region of an imported module is spelled `almide_rt_<module>_<region>` once
/// the module is flattened into the program.
pub fn is_metered_region(name: &str) -> bool {
    name.starts_with(METERED_REGION_PREFIX)
        || name.strip_prefix("almide_rt_").is_some_and(|n| {
            n.split_once(METERED_REGION_PREFIX).is_some_and(|(module, ordinal)| {
                module.ends_with('_') && !ordinal.is_empty() && ordinal.bytes().all(|b| b.is_ascii_digit())
            })
        })
}

/// The name prefix of a region's body that can fail: its own `!` ends the
/// region, so the body answers a `Result` from a fn of its own. Calling it is
/// not a hop of the program's, and charges nothing.
pub const REGION_BODY_PREFIX: &str = "__almd_body";

/// The name prefix of one arm of `fan.min` over a duration, outlined.
pub const RACE_ARM_PREFIX: &str = "__almd_race";

/// The prim `step` of `fan.min` over a duration: `open` starts the shared
/// deadline, `go` asks whether an arm may start, `enter` and `exit` bracket its
/// region, `claim` ends it and `close` answers the winner's index.
pub fn race_prim(step: &str) -> String {
    format!("{RACE_PRIM_PREFIX}{step}")
}

/// Is `e` a call to an arm of `fan.min` over a duration? Such arms overlap
/// whatever they do: time decides the winner, so no order is the program's.
pub fn is_race_arm(e: &IrExpr) -> bool {
    matches!(&e.kind, IrExprKind::Call { target: CallTarget::Named { name }, .. } if is_race_arm_name(name.as_str()))
}

fn is_race_arm_name(name: &str) -> bool {
    let own = name.strip_prefix("almide_rt_").and_then(|n| n.find(RACE_ARM_PREFIX).map(|at| &n[at..])).unwrap_or(name);
    own.strip_prefix(RACE_ARM_PREFIX).and_then(|n| n.strip_prefix('_')).is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()))
}

/// Does `program` hold a region with a compute budget, which each thread would
/// count for itself? A deadline is one instant, the same on every thread.
pub fn budgets_compute(program: &IrProgram) -> bool {
    calls_runtime_symbol(program, |s| s.starts_with("almide_rt_prim_budget_"))
}

/// Does `program` hold a `fan.min` over a duration?
pub fn uses_a_race(program: &IrProgram) -> bool {
    calls_runtime_symbol(program, |s| s.starts_with(RACE_PRIM_PREFIX))
}

/// Does the runtime call `symbol` set a deadline on the clock?
pub fn sets_a_deadline(symbol: &str) -> bool {
    symbol == "almide_rt_prim_timeout_enter" || symbol == race_prim("enter")
}

/// Does calling `module.func` reach outside the program, so a passed deadline
/// of `fan.timeout` keeps it from starting? A sleep checks for itself, and what
/// a program prints is not held back.
pub fn starts_within_a_deadline(module: &str, func: &str) -> bool {
    const OUTSIDE: &[&str] = &["fs", "http", "io", "kv", "net", "process", "unix"];
    const PRINTS: &[&str] = &["print", "eprint", "stdin", "stdout", "stderr"];
    OUTSIDE.contains(&module)
        && !(module == "io" && PRINTS.contains(&func))
        && !crate::effect::stdlib_call_effect(module, func).is_empty()
}

/// Can `module.func`, which [`starts_within_a_deadline`], wait for something
/// other than this machine's files, so the deadline has to end the wait itself?
pub fn waits_on_the_outside(module: &str, func: &str) -> bool {
    starts_within_a_deadline(module, func) && !matches!(module, "fs" | "kv")
}

/// The name prefix of a heap-valued `if` the optimizer moved into its own fn:
/// its operands arrive as arguments, evaluated on either branch.
pub const LIFTED_BRANCH_PREFIX: &str = "__almd_lift_";

/// Is `name` a lifted branch ([`LIFTED_BRANCH_PREFIX`])?
pub fn is_lifted_branch(name: &str) -> bool {
    name.starts_with(LIFTED_BRANCH_PREFIX)
}

/// How a value of one type crosses the boundary between the standard native
/// codegen and a v1-rendered metered region (#3669), or `None` when the two
/// renderers disagree on its representation (a record is a struct on one
/// side and a slot block on the other) and the region cannot be handed over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MeteredBoundary {
    /// Same Rust type on both sides (`i64`, `f64`).
    Same,
    /// `bool` on the standard side, `i64` on the v1 side.
    Bool,
    /// `String` on the standard side, `&str` / `String` on the v1 side.
    Str,
    /// `Vec<i64>` on the standard side, `&[i64]` / `Vec<i64>` on the v1 side.
    IntList,
    /// `Result<i64, String>` on both sides (a return only).
    IntResult,
}

/// The [`MeteredBoundary`] of `ty`. The one definition both sides read: the
/// v1 region render refuses a region whose signature has a `None` here, and
/// the standard codegen hands over exactly the regions it accepts.
pub fn metered_boundary(ty: &Ty) -> Option<MeteredBoundary> {
    use almide_lang::types::constructor::TypeConstructorId as C;
    match ty {
        Ty::Int => Some(MeteredBoundary::Same),
        Ty::Bool => Some(MeteredBoundary::Bool),
        Ty::String => Some(MeteredBoundary::Str),
        Ty::Applied(C::List, a) if matches!(a.as_slice(), [Ty::Int]) => Some(MeteredBoundary::IntList),
        Ty::Applied(C::Result, a) if matches!(a.as_slice(), [Ty::Int, Ty::String]) => Some(MeteredBoundary::IntResult),
        _ => None,
    }
}

/// Can the region `f` be handed to the v1 render: every param crosses as a
/// value, and the return crosses too ([`MeteredBoundary::IntResult`] is a
/// return-only shape).
pub fn metered_region_crosses(f: &IrFunction) -> bool {
    let param_ok = |t: &Ty| matches!(metered_boundary(t), Some(b) if b != MeteredBoundary::IntResult);
    f.params.iter().all(|p| param_ok(&p.ty)) && metered_boundary(&f.ret_ty).is_some()
}

/// The module of the standard native codegen's output that holds the
/// v1-rendered metered regions; each region fn delegates into it (#3669).
pub const METERED_SPLICE_MODULE: &str = "__almd_metered";
