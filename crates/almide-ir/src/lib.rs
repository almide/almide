/// Typed IR data types.
///
/// Owns:     IR node definitions, use-count computation
/// Does NOT: construction (lower.rs), consumption (codegen)
///
/// Design goals:
/// - Every node carries full `Ty` (no runtime type queries during codegen)
/// - VarId for all variables (eliminates shadowing bugs)
/// - Type-dispatched operators (emitters never re-derive arithmetic variant)
/// - Pipes, UFCS, string interpolation desugared once
/// - Patterns compiled with VarId bindings
/// - Call targets resolved (module calls, constructors, free functions)

use std::collections::HashSet;
use serde::{Serialize, Deserialize};
pub use almide_base::Span;
use almide_base::intern::Sym;
use almide_lang::types::Ty;

mod unknown;
mod fold;
mod use_count;
mod verify;
pub mod visit;
pub mod visit_mut;
pub mod free_vars;
pub mod result;
pub mod substitute;
pub mod effect;
pub mod native_review;
pub mod host_reach;
pub mod annotations;
pub mod mut_param;
pub mod param_rebind;
pub mod effect_abi;
mod mut_param_err_carry;
mod mut_param_option_bang;
mod mut_param_place;
mod mut_param_tail_value;
mod mut_param_unpropagated;
pub mod exit_code;
pub mod entry_split;
pub mod addr_hold;
pub mod diverge;
pub mod exit_anf;
pub mod fusion;
pub mod speculation;
pub mod mut_args;
pub mod call_writes;
pub mod top_let_storage;
pub mod accum_tre;
pub mod self_inline;
pub mod self_peel;
pub mod record_shape;
pub mod mono_name;
pub mod runtime_use;
pub mod meter_plan;
pub mod declared_repr;

mod wasm_repr;

pub use unknown::*;
pub use fold::*;
pub use use_count::*;
pub use result::is_ir_result_expr;
pub use verify::{verify_program, IrVerifyError};
pub use wasm_repr::wasm_types_compatible;
pub use visit::{IrVisitor, walk_expr, walk_stmt, walk_pattern};
pub use visit_mut::{IrMutVisitor, walk_expr_mut, walk_stmt_mut, walk_pattern_mut};
pub use substitute::{substitute_var_in_expr, substitute_var_in_stmt};
pub use mono_name::{mono_instance_name, mono_instance_base, mono_base_or_self};

// ── Identifiers ─────────────────────────────────────────────────

/// Unique variable identifier. Eliminates shadowing ambiguity.
/// `Ord` so VarId sets can be `BTreeSet` for deterministic iteration
/// (e.g. `CodegenAnnotations::needs_cow`, read by the host-deterministic WASM emitter).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct VarId(pub u32);

/// Unique definition identifier. Identifies every named definition
/// (function, type, top-level let, module) across all packages.
/// Assigned during name resolution, propagated through IR to codegen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DefId(pub u32);

/// What kind of definition a DefId refers to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DefKind {
    Function,
    Type,
    TopLet,
    Module,
}

/// Metadata for a definition, keyed by DefId.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DefInfo {
    /// Package name (e.g., "snaidhm")
    pub package: Sym,
    /// Full module path (e.g., "snaidhm.web.gpu")
    pub module: Sym,
    /// Local name (e.g., "STORAGE")
    pub name: Sym,
    /// Definition kind
    pub kind: DefKind,
    /// Type of the definition (for top-level lets and functions)
    pub ty: Ty,
}

/// Table mapping DefId → DefInfo. Single source of truth for all definitions.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DefTable {
    pub entries: Vec<DefInfo>,
}

impl DefTable {
    pub fn new() -> Self { DefTable { entries: Vec::new() } }

    pub fn alloc(&mut self, package: Sym, module: Sym, name: Sym, kind: DefKind, ty: Ty) -> DefId {
        let id = DefId(self.entries.len() as u32);
        self.entries.push(DefInfo { package, module, name, kind, ty });
        id
    }

    pub fn get(&self, id: DefId) -> &DefInfo { &self.entries[id.0 as usize] }

    pub fn len(&self) -> usize { self.entries.len() }

    pub fn is_empty(&self) -> bool { self.entries.is_empty() }
}

// ── Operators (type-dispatched) ─────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BinOp {
    AddInt, AddFloat,
    SubInt, SubFloat,
    MulInt, MulFloat,
    DivInt, DivFloat,
    ModInt, ModFloat,
    PowInt, PowFloat,
    MulMatrix, AddMatrix, SubMatrix, ScaleMatrix,
    ConcatStr, ConcatList,
    Eq, Neq,
    Lt, Gt, Lte, Gte,
    And, Or,
}

impl BinOp {
    /// The result type of this operator, when it can be determined from the
    /// operator alone. Returns `None` for `ConcatList` (result type = operand type,
    /// which must be resolved from context).
    pub fn result_ty(&self) -> Option<Ty> {
        match self {
            BinOp::AddInt | BinOp::SubInt | BinOp::MulInt | BinOp::DivInt
            | BinOp::ModInt | BinOp::PowInt => Some(Ty::Int),
            BinOp::AddFloat | BinOp::SubFloat | BinOp::MulFloat | BinOp::DivFloat
            | BinOp::ModFloat | BinOp::PowFloat => Some(Ty::Float),
            BinOp::MulMatrix | BinOp::AddMatrix | BinOp::SubMatrix | BinOp::ScaleMatrix => Some(Ty::Matrix),
            BinOp::ConcatStr => Some(Ty::String),
            BinOp::ConcatList => None,
            BinOp::Eq | BinOp::Neq | BinOp::Lt | BinOp::Gt | BinOp::Lte | BinOp::Gte
            | BinOp::And | BinOp::Or => Some(Ty::Bool),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UnOp {
    NegInt, NegFloat, Not,
}

// ── Variable metadata ───────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mutability { Let, Var }

/// How a boxed closure VALUE is wrapped on the Rust target (`RcWrap.wrap`).
///
/// `Rc` is the uniform `Rc<dyn Fn>` repr used everywhere a closure is stored or
/// passed — single-threaded, cheap clone. `BoxSendSync` exists only for `fan.*`
/// thread-run thunks (`fan.race`/`any`/`settle`): distinct CAPTURING closures
/// cannot share one `Vec<impl Fn>` (E0308), so each is boxed to a trait object.
/// `Box<dyn Fn + Send + Sync>` itself implements `Fn + Send + Sync`, so it slots
/// into the runtime's existing `Vec<impl Fn() -> _ + Send + Sync>` thunk
/// parameter with NO signature change. (`fan.map` keeps `Rc`: it runs
/// sequentially over an `Rc<dyn Fn>`, which also accepts a closure VALUE that a
/// `Send + Sync` box could not — an `Rc` is neither.) `Box` is the plain
/// `Box<dyn Fn>` for a thunk list the runtime runs on the calling thread
/// (`fan.any`): the thunks unify without being `Send + Sync`, so one that
/// captures a closure value or a `Bytes` still compiles (#3459).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum FnBox {
    #[default]
    Rc,
    BoxSendSync,
    Box,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VarInfo {
    pub name: Sym,
    pub ty: Ty,
    pub mutability: Mutability,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub span: Option<Span>,
    /// Number of times this variable is referenced in the IR.
    /// Computed as a post-pass after lowering.
    #[serde(default)]
    pub use_count: u32,
    /// Module this var originates from (for emit-time prefixing).
    /// None = root program. Some("mc_bot_v0") = dependency module.
    /// The IR name stays clean; the walker adds the prefix at render time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub module_origin: Option<String>,
    /// A compiler temp, not a source binder (#3333). The Rust walker spells
    /// it in the reserved `__almide_` space, which no user name reaches, so a
    /// user binding can never share its Rust identifier. Only
    /// [`VarTable::alloc_source`] and [`VarTable::alloc_like`] clear it.
    #[serde(default, skip_serializing_if = "is_false")]
    pub synthetic: bool,
}

fn is_false(b: &bool) -> bool { !*b }

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct VarTable {
    pub entries: Vec<VarInfo>,
}

impl VarTable {
    pub fn new() -> Self { VarTable { entries: Vec::new() } }

    pub fn alloc(&mut self, name: Sym, ty: Ty, mutability: Mutability, span: Option<Span>) -> VarId {
        debug_assert!(self.entries.len() < u32::MAX as usize, "too many variables");
        let id = VarId(self.entries.len() as u32);
        self.entries.push(VarInfo { name, ty, mutability, span, use_count: 0, module_origin: None, synthetic: true });
        id
    }

    /// Allocate a binder the SOURCE names (a `let`, param, pattern, top-let):
    /// rendered under its own spelling. Every other allocation is a temp.
    pub fn alloc_source(&mut self, name: Sym, ty: Ty, mutability: Mutability, span: Option<Span>) -> VarId {
        let id = self.alloc(name, ty, mutability, span);
        self.entries[id.0 as usize].synthetic = false;
        id
    }

    /// A fresh var standing for `of` (a specialization, rebind or outlined
    /// param): same name, span and source/temp kind, new type and mutability.
    pub fn alloc_like(&mut self, of: VarId, ty: Ty, mutability: Mutability) -> VarId {
        let VarInfo { name, span, synthetic, .. } = self.get(of).clone();
        let id = self.alloc(name, ty, mutability, span);
        self.entries[id.0 as usize].synthetic = synthetic;
        id
    }

    /// Allocate a compiler-synthesized temp whose rendered name is unique:
    /// `{prefix}_{id}`. The Rust walker renders a var by its NAME, so two
    /// synthesized temps that share a fixed name (`__hoist`) shadow each other
    /// when both are bound in one block and read after the second binding —
    /// every read then sees the last one (#3049). A pass that can bind the
    /// same temp kind twice in one scope allocates through this, never
    /// through [`VarTable::alloc`] with a fixed string.
    pub fn alloc_fresh(&mut self, prefix: &str, ty: Ty, mutability: Mutability, span: Option<Span>) -> VarId {
        let name = almide_base::intern::sym(&format!("{prefix}_{}", self.entries.len()));
        self.alloc(name, ty, mutability, span)
    }

    pub fn get(&self, id: VarId) -> &VarInfo { &self.entries[id.0 as usize] }

    pub fn len(&self) -> usize { self.entries.len() }

    /// Increment the use count for a variable. Out-of-range ids (the
    /// error-recovery `VarId(0)` on a table that allocated nothing) are
    /// counted nowhere rather than panicking — by then a diagnostic has
    /// already failed the check, and use counts only feed optimization.
    pub fn increment_use(&mut self, id: VarId) {
        debug_assert!((id.0 as usize) < self.entries.len(), "increment_use: VarId {} out of range (len {})", id.0, self.entries.len());
        if let Some(e) = self.entries.get_mut(id.0 as usize) { e.use_count += 1; }
    }

    /// Get the use count for a variable.
    pub fn use_count(&self, id: VarId) -> u32 {
        self.entries[id.0 as usize].use_count
    }
}

// ── String interpolation ────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum IrStringPart {
    Lit { value: String },
    Expr { expr: IrExpr },
}

// ── Patterns (for match arms) ───────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum IrPattern {
    Wildcard,
    Bind { var: VarId, ty: Ty },
    Literal { expr: IrExpr },
    Constructor { name: String, args: Vec<IrPattern> },
    RecordPattern { name: String, fields: Vec<IrFieldPattern>, rest: bool },
    Tuple { elements: Vec<IrPattern> },
    Some { inner: Box<IrPattern> },
    None,
    Ok { inner: Box<IrPattern> },
    Err { inner: Box<IrPattern> },
    /// As-pattern (#1461): binds the WHOLE value at this position while
    /// the inner pattern destructures/tests the same value.
    As { var: VarId, ty: Ty, inner: Box<IrPattern> },
    /// `rest` (#1461 list-rest): Some = the pattern matches any list of
    /// length >= elements.len(); the tail past the prefix binds through
    /// the boxed sub-pattern (`Bind` for `[a, ..t]` — its ty is the
    /// SUBJECT's list type — `Wildcard` for `[a, ..]`). None = the
    /// exact-length form. A full IrPattern so every visitor, remap and
    /// bind collector recurses without a special case.
    List { elements: Vec<IrPattern>, rest: Option<Box<IrPattern>> },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IrFieldPattern {
    pub name: String,
    pub pattern: Option<IrPattern>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IrMatchArm {
    pub pattern: IrPattern,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub guard: Option<IrExpr>,
    pub body: IrExpr,
}

// ── Call targets (resolved) ─────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CallTarget {
    /// Free function: `foo(x)`, `println(x)`, variant constructor `Some(x)`
    Named { name: Sym },
    /// Resolved module function: stdlib `string.trim(s)` or UFCS `s.trim()`
    Module { module: Sym, func: Sym, #[serde(default, skip_serializing_if = "Option::is_none")] def_id: Option<DefId> },
    /// Unresolved method call: `obj.method(args)` — emitter decides UFCS vs method
    Method { object: Box<IrExpr>, method: Sym },
    /// Computed callee: `(fn_expr)(args)`
    Computed { callee: Box<IrExpr> },
}

// ── Expressions ─────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IrExpr {
    #[serde(flatten)]
    pub kind: IrExprKind,
    pub ty: Ty,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub span: Option<Span>,
    /// Cross-package definition reference. When set, codegen uses this
    /// to directly look up the global/function instead of name-based fallback.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub def_id: Option<DefId>,
}

impl Default for IrExpr {
    fn default() -> Self {
        IrExpr {
            kind: IrExprKind::Unit,
            ty: Ty::Unit,
            span: None,
            def_id: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum IrExprKind {
    // ── Literals ──
    LitInt { value: i64 },
    LitFloat { value: f64 },
    LitStr { value: String },
    LitBool { value: bool },
    Unit,

    // ── Variables ──
    Var { id: VarId },
    /// Reference to a named function used as a value (e.g., `list.map(xs, double)`)
    FnRef { name: Sym },

    // ── Operators (type-dispatched) ──
    BinOp { op: BinOp, left: Box<IrExpr>, right: Box<IrExpr> },
    UnOp { op: UnOp, operand: Box<IrExpr> },

    // ── Control flow ──
    If { cond: Box<IrExpr>, then: Box<IrExpr>, else_: Box<IrExpr> },
    Match { subject: Box<IrExpr>, arms: Vec<IrMatchArm> },
    Block { stmts: Vec<IrStmt>, expr: Option<Box<IrExpr>> },
    Fan { exprs: Vec<IrExpr> },

    // ── Loops ──
    ForIn {
        var: VarId,
        var_tuple: Option<Vec<VarId>>,
        iterable: Box<IrExpr>,
        body: Vec<IrStmt>,
    },
    While { cond: Box<IrExpr>, body: Vec<IrStmt> },
    Break,
    Continue,

    // ── Calls (fully resolved) ──
    Call { target: CallTarget, args: Vec<IrExpr>, #[serde(default, skip_serializing_if = "Vec::is_empty")] type_args: Vec<Ty> },
    /// Tail call: same as Call but emits `return_call` in WASM.
    /// Inserted by TailCallMarkPass for calls in tail position.
    TailCall { target: CallTarget, args: Vec<IrExpr> },
    /// Fully resolved runtime-fn call. Emitted by `pass_intrinsic_lowering`
    /// from `@intrinsic(symbol)`-annotated stdlib fns. Downstream emit
    /// (Rust walker, WASM emitter) looks up `symbol` directly — borrow /
    /// clone decoration is derived from each arg's `IrExpr.ty`. See
    /// `docs/roadmap/active/dispatch-unification-plan.md` §Phase 1e-2.
    RuntimeCall { symbol: Sym, args: Vec<IrExpr> },

    // ── Collections ──
    List { elements: Vec<IrExpr> },
    MapLiteral { entries: Vec<(IrExpr, IrExpr)> },
    EmptyMap,
    Record { name: Option<Sym>, fields: Vec<(Sym, IrExpr)> },
    SpreadRecord { base: Box<IrExpr>, fields: Vec<(Sym, IrExpr)> },
    Tuple { elements: Vec<IrExpr> },
    Range { start: Box<IrExpr>, end: Box<IrExpr>, inclusive: bool },

    // ── Access ──
    Member { object: Box<IrExpr>, field: Sym },
    TupleIndex { object: Box<IrExpr>, index: usize },
    IndexAccess { object: Box<IrExpr>, index: Box<IrExpr> },
    /// Map key lookup: `map[key]` → returns Option<V>. Distinct from IndexAccess (list).
    MapAccess { object: Box<IrExpr>, key: Box<IrExpr> },

    // ── Functions ──
    Lambda { params: Vec<(VarId, Ty)>, body: Box<IrExpr>, lambda_id: Option<u32> },

    // ── Strings ──
    StringInterp { parts: Vec<IrStringPart> },

    // ── Result / Option ──
    ResultOk { expr: Box<IrExpr> },
    ResultErr { expr: Box<IrExpr> },
    OptionSome { expr: Box<IrExpr> },
    OptionNone,
    Try { expr: Box<IrExpr> },
    /// expr! — unwrap with error propagation (effect fn only)
    Unwrap { expr: Box<IrExpr> },
    /// expr ?? fallback — unwrap with default value
    UnwrapOr { expr: Box<IrExpr>, fallback: Box<IrExpr> },
    /// expr? — convert Result to Option (identity for Option)
    ToOption { expr: Box<IrExpr> },
    /// expr?.field — optional chaining
    OptionalChain { expr: Box<IrExpr>, field: Sym },

    // ── Codegen-specific (inserted by Nanopass passes) ──
    /// Explicit clone: `expr.clone()` (Rust)
    Clone { expr: Box<IrExpr> },
    /// Explicit deref: `*expr` (Box'd pattern bindings)
    Deref { expr: Box<IrExpr> },
    /// Explicit borrow: `&expr`, `&*expr`, or `&mut expr`
    Borrow { expr: Box<IrExpr>, as_str: bool, #[serde(default)] mutable: bool },
    /// Box wrapping: `Box::new(expr)`
    BoxNew { expr: Box<IrExpr> },
    /// Closure-value boxing in Rust. `wrap` selects the trait-object wrapper:
    /// `Rc<dyn Fn>` (uniform repr) or, for `fan.*` thread thunks,
    /// `Box<dyn Fn + Send + Sync>` (see [`FnBox`]).
    RcWrap { expr: Box<IrExpr>, cast_ty: Option<Box<almide_lang::types::Ty>>, #[serde(default)] wrap: FnBox },
    /// Macro invocation: `name!(args)` (Rust assert_eq!, println!, etc.)
    RustMacro { name: Sym, args: Vec<IrExpr> },
    /// ToVec: `(expr).to_vec()`
    ToVec { expr: Box<IrExpr> },

    /// Pre-rendered code string (produced by StdlibLoweringPass).
    /// Walker outputs this verbatim — no further processing.
    RenderedCall { code: String },

    /// Rust-target inline template dispatch, produced by
    /// `StdlibLoweringPass` when a call target's IrFunction carries
    /// an `@inline_rust("...")` attribute. The walker renders each
    /// `args` element to its Rust source form, substitutes `{name}`
    /// placeholders in `template` with the rendered string, and emits
    /// the result verbatim.
    ///
    /// Unlike `RenderedCall`, the args are NOT pre-rendered at pass
    /// time: they ride the IR through later passes (clone insertion,
    /// borrow insertion, ...) and get rendered at the final walker
    /// step.
    InlineRust {
        template: String,
        /// Pairs of `(param_name, arg_expr)`. The order matches the
        /// original call's positional argument order; `param_name` is
        /// used for placeholder substitution in `template`.
        args: Vec<(Sym, IrExpr)>,
    },

    // ── Closure Conversion (inserted by ClosureConversionPass, WASM target) ──
    /// Create a closure object: lifted function + captured environment.
    ClosureCreate {
        func_name: Sym,
        captures: Vec<(VarId, Ty)>,
    },
    /// Load a captured variable from the closure environment pointer (first param of lifted fn).
    EnvLoad {
        env_var: VarId,
        index: u32,
    },

    // ── Iterator chain (inserted by StreamFusionPass, Rust target) ──
    /// Replaces runtime function calls for list operations with Rust iterator chains.
    /// `source.into_iter().step1().step2()...collector()`
    IterChain {
        source: Box<IrExpr>,
        /// true = `into_iter()` (consumes the Vec), false = `iter().cloned()`
        /// (the source is a borrow; every step still sees an OWNED element,
        /// exactly like the `almide_rt_list_*` runtime twins that clone per
        /// element out of a `&[A]`).
        consume: bool,
        steps: Vec<IterStep>,
        collector: IterCollector,
    },

    // ── Misc ──
    Hole,
    Todo { message: String },
}

/// A single step in an iterator chain (map, filter, etc.)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum IterStep {
    Map { lambda: Box<IrExpr> },
    Filter { lambda: Box<IrExpr> },
    FlatMap { lambda: Box<IrExpr> },
    FilterMap { lambda: Box<IrExpr> },
    /// `.take(n as usize)` — `list.take` fused into a pure chain (a
    /// negative `n` wraps to a huge count and takes everything, the
    /// runtime twin's `n as usize` behaviour).
    Take { n: Box<IrExpr> },
    /// `.enumerate()` re-indexed to Almide's `Int` (#2098): `list.enumerate`
    /// as a chain SOURCE, so the pairs stream instead of materializing a
    /// `Vec<(i64, T)>` the next stage immediately walks. Carries nothing —
    /// the position comes from the iterator, not from the program.
    Enumerate,
}

impl IterStep {
    /// The step's callback, when it has one (`Take` carries a count, not a lambda).
    pub fn lambda(&self) -> Option<&IrExpr> {
        match self {
            IterStep::Map { lambda } | IterStep::Filter { lambda }
            | IterStep::FlatMap { lambda } | IterStep::FilterMap { lambda } => Some(lambda),
            IterStep::Take { .. } | IterStep::Enumerate => None,
        }
    }
}

/// The terminal operation of an iterator chain.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum IterCollector {
    /// `.collect::<Vec<_>>()` — materialize into Vec
    Collect,
    /// `.fold(init, |acc, x| body)`
    Fold { init: Box<IrExpr>, lambda: Box<IrExpr> },
    /// `.any(|x| body)` — returns bool
    Any { lambda: Box<IrExpr> },
    /// `.all(|x| body)` — returns bool
    All { lambda: Box<IrExpr> },
    /// `.find(|x| body)` — returns Option<T>
    Find { lambda: Box<IrExpr> },
    /// `.filter(|x| body).count() as i64`
    Count { lambda: Box<IrExpr> },
    /// `.position(|x| body).map(|i| i as i64)` — `list.find_index`, returns
    /// Option<Int>; short-circuits at the first hit (#3214).
    FindIndex { lambda: Box<IrExpr> },
    /// `.find_map(|x| body)` — `list.find_map`, returns the first `some` the
    /// body gives; the body is not called past the hit (#3214).
    FindMap { lambda: Box<IrExpr> },
    /// `list.sum` over the chain: `wrapping_add` fold for Int (C-056), `.sum()` for Float.
    Sum { float: bool },
    /// `list.len` over the chain: `.count() as i64`
    Len,
}

impl IterCollector {
    /// The collector's callback, when it has one.
    pub fn lambda(&self) -> Option<&IrExpr> {
        match self {
            IterCollector::Fold { lambda, .. } | IterCollector::Any { lambda }
            | IterCollector::All { lambda } | IterCollector::Find { lambda }
            | IterCollector::Count { lambda } | IterCollector::FindIndex { lambda }
            | IterCollector::FindMap { lambda } => Some(lambda),
            IterCollector::Collect | IterCollector::Sum { .. } | IterCollector::Len => None,
        }
    }
}

/// The lambdas a chain's SOURCE element reaches, as `(binder, lambda)` in
/// chain order: every step lambda up to and including the first one that
/// produces a new element (`Map` / `FlatMap` / `FilterMap` — a `Filter`
/// passes the element on, a `Take` never sees it), then the collector's
/// lambda when the element still reaches it (a fold's second param, the
/// predicate of `any` / `all` / `count` / `find_index`, the `find_map`
/// body). `None` when the element leaves the chain as a value (`Collect`, `Find`), is re-shaped before any lambda sees
/// it (`Enumerate`), or a callback is a stored closure value rather than a
/// lambda literal: the source must then hand its elements over owned.
///
/// This is the one place that says which binder IS the source element, read
/// by the ownership verdict (does the body consume it?), the clone pass
/// (can it be bound `&T`?) and the renderer (`.iter()` vs `.iter().cloned()`).
pub fn source_element_receivers<'a>(steps: &'a [IterStep], collector: &'a IterCollector) -> Option<Vec<(VarId, &'a IrExpr)>> {
    fn param(lambda: &IrExpr, index: usize) -> Option<VarId> {
        match &lambda.kind {
            IrExprKind::Lambda { params, .. } => params.get(index).map(|(v, _)| *v),
            _ => None,
        }
    }
    let mut out = Vec::new();
    for step in steps {
        match step {
            IterStep::Map { lambda } | IterStep::FlatMap { lambda } | IterStep::FilterMap { lambda } => {
                out.push((param(lambda, 0)?, &**lambda));
                return Some(out);
            }
            IterStep::Filter { lambda } => out.push((param(lambda, 0)?, &**lambda)),
            IterStep::Take { .. } => {}
            IterStep::Enumerate => return None,
        }
    }
    match collector {
        IterCollector::Fold { lambda, .. } => out.push((param(lambda, 1)?, &**lambda)),
        IterCollector::Any { lambda } | IterCollector::All { lambda } | IterCollector::Count { lambda }
        | IterCollector::FindIndex { lambda } | IterCollector::FindMap { lambda } => {
            out.push((param(lambda, 0)?, &**lambda))
        }
        IterCollector::Collect | IterCollector::Find { .. } => return None,
        IterCollector::Sum { .. } | IterCollector::Len => {}
    }
    Some(out)
}

// ── Structural recursion helpers ────────────────────────────────
//
// `map_children` applies `f` to every direct child `IrExpr`.
// All variants are listed explicitly (no wildcard) so that adding
// a new IrExprKind variant causes a compile error here — forcing
// the author to decide how its children should be traversed.

impl IrExpr {
    /// Apply `f` to every immediate child expression, returning a new `IrExpr`.
    /// Leaf nodes (literals, Var, Unit, …) are returned unchanged.
    pub fn map_children(self, f: &mut impl FnMut(IrExpr) -> IrExpr) -> IrExpr {
        let ty = self.ty;
        let span = self.span;
        let def_id = self.def_id;
        let kind = match self.kind {
            // ── Leaves (no child expressions) ──
            IrExprKind::LitInt { .. } | IrExprKind::LitFloat { .. }
            | IrExprKind::LitStr { .. } | IrExprKind::LitBool { .. }
            | IrExprKind::Unit | IrExprKind::Var { .. } | IrExprKind::FnRef { .. }
            | IrExprKind::Break | IrExprKind::Continue
            | IrExprKind::OptionNone | IrExprKind::EmptyMap
            | IrExprKind::RenderedCall { .. }
            | IrExprKind::ClosureCreate { .. } | IrExprKind::EnvLoad { .. }
            | IrExprKind::Hole | IrExprKind::Todo { .. } => self.kind,

            // ── Unary wrappers ──
            IrExprKind::UnOp { op, operand } => IrExprKind::UnOp { op, operand: Box::new(f(*operand)) },
            IrExprKind::Clone { expr } => IrExprKind::Clone { expr: Box::new(f(*expr)) },
            IrExprKind::Deref { expr } => IrExprKind::Deref { expr: Box::new(f(*expr)) },
            IrExprKind::Borrow { expr, as_str, mutable } => IrExprKind::Borrow { expr: Box::new(f(*expr)), as_str, mutable },
            IrExprKind::BoxNew { expr } => IrExprKind::BoxNew { expr: Box::new(f(*expr)) },
            IrExprKind::RcWrap { expr, cast_ty, wrap } => IrExprKind::RcWrap { expr: Box::new(f(*expr)), cast_ty, wrap },
            IrExprKind::ToVec { expr } => IrExprKind::ToVec { expr: Box::new(f(*expr)) },
            IrExprKind::Try { expr } => IrExprKind::Try { expr: Box::new(f(*expr)) },
            IrExprKind::Unwrap { expr } => IrExprKind::Unwrap { expr: Box::new(f(*expr)) },
            IrExprKind::OptionSome { expr } => IrExprKind::OptionSome { expr: Box::new(f(*expr)) },
            IrExprKind::ResultOk { expr } => IrExprKind::ResultOk { expr: Box::new(f(*expr)) },
            IrExprKind::ResultErr { expr } => IrExprKind::ResultErr { expr: Box::new(f(*expr)) },
            IrExprKind::ToOption { expr } => IrExprKind::ToOption { expr: Box::new(f(*expr)) },

            // ── Binary / access ──
            IrExprKind::BinOp { op, left, right } => IrExprKind::BinOp {
                op, left: Box::new(f(*left)), right: Box::new(f(*right)),
            },
            IrExprKind::UnwrapOr { expr, fallback } => IrExprKind::UnwrapOr {
                expr: Box::new(f(*expr)), fallback: Box::new(f(*fallback)),
            },
            IrExprKind::Member { object, field } => IrExprKind::Member { object: Box::new(f(*object)), field },
            IrExprKind::OptionalChain { expr, field } => IrExprKind::OptionalChain { expr: Box::new(f(*expr)), field },
            IrExprKind::TupleIndex { object, index } => IrExprKind::TupleIndex { object: Box::new(f(*object)), index },
            IrExprKind::IndexAccess { object, index } => IrExprKind::IndexAccess {
                object: Box::new(f(*object)), index: Box::new(f(*index)),
            },
            IrExprKind::MapAccess { object, key } => IrExprKind::MapAccess {
                object: Box::new(f(*object)), key: Box::new(f(*key)),
            },
            IrExprKind::Range { start, end, inclusive } => IrExprKind::Range {
                start: Box::new(f(*start)), end: Box::new(f(*end)), inclusive,
            },

            // ── Control flow ──
            IrExprKind::If { cond, then, else_ } => IrExprKind::If {
                cond: Box::new(f(*cond)), then: Box::new(f(*then)), else_: Box::new(f(*else_)),
            },
            IrExprKind::Match { subject, arms } => IrExprKind::Match {
                subject: Box::new(f(*subject)),
                arms: arms.into_iter().map(|arm| IrMatchArm {
                    pattern: arm.pattern,
                    guard: arm.guard.map(|g| f(g)),
                    body: f(arm.body),
                }).collect(),
            },
            IrExprKind::Block { stmts, expr } => IrExprKind::Block {
                stmts: stmts.into_iter().map(|s| s.map_exprs(f)).collect(),
                expr: expr.map(|e| Box::new(f(*e))),
            },

            // ── Loops ──
            IrExprKind::ForIn { var, var_tuple, iterable, body } => IrExprKind::ForIn {
                var, var_tuple,
                iterable: Box::new(f(*iterable)),
                body: body.into_iter().map(|s| s.map_exprs(f)).collect(),
            },
            IrExprKind::While { cond, body } => IrExprKind::While {
                cond: Box::new(f(*cond)),
                body: body.into_iter().map(|s| s.map_exprs(f)).collect(),
            },

            // ── Calls ──
            IrExprKind::Call { target, args, type_args } => {
                let args = args.into_iter().map(|a| f(a)).collect();
                let target = match target {
                    CallTarget::Method { object, method } => CallTarget::Method { object: Box::new(f(*object)), method },
                    CallTarget::Computed { callee } => CallTarget::Computed { callee: Box::new(f(*callee)) },
                    other => other,
                };
                IrExprKind::Call { target, args, type_args }
            }
            IrExprKind::RuntimeCall { symbol, args } => {
                let args = args.into_iter().map(|a| f(a)).collect();
                IrExprKind::RuntimeCall { symbol, args }
            }
            IrExprKind::TailCall { target, args } => {
                let args = args.into_iter().map(|a| f(a)).collect();
                let target = match target {
                    CallTarget::Method { object, method } => CallTarget::Method { object: Box::new(f(*object)), method },
                    CallTarget::Computed { callee } => CallTarget::Computed { callee: Box::new(f(*callee)) },
                    other => other,
                };
                IrExprKind::TailCall { target, args }
            }

            // ── Collections ──
            IrExprKind::List { elements } => IrExprKind::List {
                elements: elements.into_iter().map(|e| f(e)).collect(),
            },
            IrExprKind::Tuple { elements } => IrExprKind::Tuple {
                elements: elements.into_iter().map(|e| f(e)).collect(),
            },
            IrExprKind::Fan { exprs } => IrExprKind::Fan {
                exprs: exprs.into_iter().map(|e| f(e)).collect(),
            },
            IrExprKind::Record { name, fields } => IrExprKind::Record {
                name, fields: fields.into_iter().map(|(k, v)| (k, f(v))).collect(),
            },
            IrExprKind::SpreadRecord { base, fields } => IrExprKind::SpreadRecord {
                base: Box::new(f(*base)),
                fields: fields.into_iter().map(|(k, v)| (k, f(v))).collect(),
            },
            IrExprKind::MapLiteral { entries } => IrExprKind::MapLiteral {
                entries: entries.into_iter().map(|(k, v)| (f(k), f(v))).collect(),
            },

            // ── Functions ──
            IrExprKind::Lambda { params, body, lambda_id } => IrExprKind::Lambda {
                params, body: Box::new(f(*body)), lambda_id,
            },
            IrExprKind::RustMacro { name, args } => IrExprKind::RustMacro {
                name, args: args.into_iter().map(|a| f(a)).collect(),
            },
            IrExprKind::InlineRust { template, args } => IrExprKind::InlineRust {
                template, args: args.into_iter().map(|(n, a)| (n, f(a))).collect(),
            },

            // ── Strings ──
            IrExprKind::StringInterp { parts } => IrExprKind::StringInterp {
                parts: parts.into_iter().map(|p| match p {
                    IrStringPart::Expr { expr } => IrStringPart::Expr { expr: f(expr) },
                    other => other,
                }).collect(),
            },

            // ── Iterator chain ──
            IrExprKind::IterChain { source, consume, steps, collector } => IrExprKind::IterChain {
                source: Box::new(f(*source)),
                consume,
                steps: steps.into_iter().map(|s| s.map_exprs(f)).collect(),
                collector: collector.map_exprs(f),
            },
        };
        IrExpr { kind, ty, span, def_id }
    }
}

impl IrStmt {
    /// Apply `f` to every expression contained in this statement.
    pub fn map_exprs(self, f: &mut impl FnMut(IrExpr) -> IrExpr) -> IrStmt {
        let kind = match self.kind {
            IrStmtKind::Bind { var, mutability, ty, value } => IrStmtKind::Bind { var, mutability, ty, value: f(value) },
            IrStmtKind::BindDestructure { pattern, value } => IrStmtKind::BindDestructure { pattern, value: f(value) },
            IrStmtKind::Assign { var, value } => IrStmtKind::Assign { var, value: f(value) },
            IrStmtKind::IndexAssign { target, index, value } => IrStmtKind::IndexAssign { target, index: f(index), value: f(value) },
            IrStmtKind::MapInsert { target, key, value } => IrStmtKind::MapInsert { target, key: f(key), value: f(value) },
            IrStmtKind::FieldAssign { target, field, value } => IrStmtKind::FieldAssign { target, field, value: f(value) },
            IrStmtKind::Guard { cond, else_ } => IrStmtKind::Guard { cond: f(cond), else_: f(else_) },
            IrStmtKind::Expr { expr } => IrStmtKind::Expr { expr: f(expr) },
            IrStmtKind::Comment { .. } => self.kind,
            IrStmtKind::RcInc { .. } => self.kind,
            IrStmtKind::RcDec { .. } => self.kind,
            IrStmtKind::ListSwap { target, a, b } => IrStmtKind::ListSwap { target, a: f(a), b: f(b) },
            IrStmtKind::ListReverse { target, end } => IrStmtKind::ListReverse { target, end: f(end) },
            IrStmtKind::ListRotateLeft { target, end } => IrStmtKind::ListRotateLeft { target, end: f(end) },
            IrStmtKind::ListCopySlice { dst, src, len } => IrStmtKind::ListCopySlice { dst, src, len: f(len) },
        };
        IrStmt { kind, span: self.span }
    }
}

impl IterStep {
    pub fn map_exprs(self, f: &mut impl FnMut(IrExpr) -> IrExpr) -> IterStep {
        match self {
            IterStep::Map { lambda } => IterStep::Map { lambda: Box::new(f(*lambda)) },
            IterStep::Filter { lambda } => IterStep::Filter { lambda: Box::new(f(*lambda)) },
            IterStep::FlatMap { lambda } => IterStep::FlatMap { lambda: Box::new(f(*lambda)) },
            IterStep::FilterMap { lambda } => IterStep::FilterMap { lambda: Box::new(f(*lambda)) },
            IterStep::Take { n } => IterStep::Take { n: Box::new(f(*n)) },
            IterStep::Enumerate => IterStep::Enumerate,
        }
    }
}

impl IterCollector {
    pub fn map_exprs(self, f: &mut impl FnMut(IrExpr) -> IrExpr) -> IterCollector {
        match self {
            IterCollector::Collect => IterCollector::Collect,
            IterCollector::Fold { init, lambda } => IterCollector::Fold { init: Box::new(f(*init)), lambda: Box::new(f(*lambda)) },
            IterCollector::Any { lambda } => IterCollector::Any { lambda: Box::new(f(*lambda)) },
            IterCollector::All { lambda } => IterCollector::All { lambda: Box::new(f(*lambda)) },
            IterCollector::Find { lambda } => IterCollector::Find { lambda: Box::new(f(*lambda)) },
            IterCollector::FindIndex { lambda } => IterCollector::FindIndex { lambda: Box::new(f(*lambda)) },
            IterCollector::FindMap { lambda } => IterCollector::FindMap { lambda: Box::new(f(*lambda)) },
            IterCollector::Count { lambda } => IterCollector::Count { lambda: Box::new(f(*lambda)) },
            IterCollector::Sum { float } => IterCollector::Sum { float },
            IterCollector::Len => IterCollector::Len,
        }
    }
}

include!("node_meta.rs");
