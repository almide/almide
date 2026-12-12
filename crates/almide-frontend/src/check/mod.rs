/// Almide type checker: AST → TypeMap (constraint-based type inference).
///
/// Input:    &mut Program (with canonicalized TypeEnv)
/// Output:   TypeMap (ExprId→Ty), diagnostics
/// Owns:     type inference (constraint collect → solve), exhaustiveness, type errors
/// Does NOT: auto-unwrap (codegen's job), code generation, optimization
///
/// Architecture:
///   Pass 1: Walk AST, assign fresh type variables to TypeMap, collect constraints (infer.rs)
///   Pass 2: Solve constraints via unification (solving.rs)
///   Pass 3: Resolve TypeVars in TypeMap values (mod.rs)
///
/// Split into:
///   mod.rs          — Checker struct, public API, declaration checking
///   types.rs        — TyVarId, Constraint, resolve_vars
///   infer.rs        — Expression/statement inference
///   calls.rs        — Function call resolution
///   registration.rs — Function/type/protocol declaration registration
///   solving.rs      — Constraint solving (unification)
///   diagnostics.rs  — Error hint helpers

mod types;
mod fallible_user_hof;
mod lent_region_escape;
mod toplet_order;
mod infer;
pub(crate) mod calls;
mod builtin_calls;
pub use builtin_calls::{is_output_abort_builtin, OUTPUT_ABORT_BUILTINS};
mod static_dispatch;
mod solving;
mod arm_blame;
mod diagnostics;
mod deprecation_warn;
mod exit_literal;
mod eq_operands;
mod mut_fn_value;
mod pure_attr;
mod bang_error_channel;
mod lambda_channel;
mod intrinsic_authority;
pub use intrinsic_authority::grant_stdlib_authority;
mod extern_abi_check;
mod prim_wrappers;
mod exhaustiveness;
mod call_defaults;
mod effect_isolation_cascade;
mod qq_effect_bang;
mod expect_effect;
mod regex_runtime;
/// E111: an inferred type over the `type_size` budget (ADR-0030, #4114).
mod type_budget;

use almide_lang::ast;
use almide_base::diagnostic::Diagnostic;
use crate::import_table::{ImportTable, build_import_table};
use almide_base::intern::{Sym, sym};
use crate::types::{Ty, TypeEnv};
use crate::canonicalize::resolve::TypeSpelling;
use types::{Constraint, FixHint, UnionFind, resolve_ty};

/// Print a compiler trace line when the named debug channel is switched on.
///
/// Cross-module top-let types are written in one pass and read in another, and
/// the failure mode (a `Ty::Unknown` reaching lowering, which then emits
/// `LazyLock<_>`) is invisible in the compiler's normal output — so the write
/// and the read each announce themselves under the channel's switch
/// (`ALMIDE_TOPLET_DEBUG`, registered in `almide_base::env`; the name is spelled
/// in full at the call site so the switch gate can see it — #2205).
///
/// Traces go to stderr because stdout is the compiler's data channel: `almide
/// compile --json` and `--target rust` write their real output there, and a
/// trace line mixed into it would corrupt a machine-read result.
pub(crate) fn debug_trace(switch: &str, line: impl FnOnce() -> String) {
    if almide_base::env::flag(switch) {
        let channel = switch.trim_start_matches("ALMIDE_").trim_end_matches("_DEBUG");
        eprintln!("[{}-debug] {}", channel.to_lowercase(), line());
    }
}

/// The mutable parts of a `fn` declaration that checking walks.
///
/// Checking mutates the AST in place (inference writes resolved types back onto
/// params, body and generics), so this is a `&mut` view rather than a copy.
/// Grouping them keeps `check_fn_decl`'s own name parameter — the only piece the
/// checker reads without walking — visible at the call site.
pub(crate) struct FnToCheck<'a> {
    pub params: &'a mut [ast::Param],
    pub return_type: &'a ast::TypeExpr,
    pub body: &'a mut ast::Expr,
    pub effect: &'a Option<bool>,
    pub generics: &'a mut Option<Vec<ast::GenericParam>>,
    /// The declaration's span: where the E029 search for an unknown
    /// parameter / return type starts (#2771).
    pub span: Option<ast::Span>,
}

pub(crate) fn err(msg: impl Into<String>, hint: impl Into<String>, ctx: impl Into<String>) -> Diagnostic {
    Diagnostic::error(msg, hint, ctx)
}

#[derive(Clone)]
pub struct Checker {
    pub env: TypeEnv,
    pub type_map: crate::types::TypeMap,
    /// #4878: the bare call callees (call position and pipe stage) of the
    /// program under check that the checker bound to a local VALUE — a
    /// parameter, a `let`, a lambda parameter — rather than to a top-level
    /// fn. Recorded by binding at the call, read by the bounded profile, so a
    /// parameter that shares a profile fn's spelling is an indirect callee.
    /// Per program: `infer_module` brackets it like `type_map`.
    pub value_callees: std::collections::HashSet<crate::ast::ExprId>,
    pub diagnostics: Vec<Diagnostic>,
    pub source_file: Option<String>,
    pub source_text: Option<String>,
    /// True while a BUNDLED stdlib module (compiled into the binary, no
    /// source path) is under `infer_module`. The module driver sets it; E085
    /// (`@intrinsic` outside the stdlib) reads it as the origin of a source
    /// that has no path to judge by.
    pub in_bundled_module: bool,
    /// #567 `--profile critical`: the bounded profile (ALS §B) applied to
    /// EVERY fn of the program under inference — no `@bounded` attribute
    /// needed — with capabilities starting deny-all. Set by the check CLI
    /// around the ENTRY program's inference only (imported modules,
    /// stdlib above all, are the trusted runtime below the profile).
    pub profile_critical: bool,
    /// #4589: the program is checked WITHOUT the modules it imports — their
    /// resolution failed (a package root not found from the working directory,
    /// a path dependency that does not load). A use of an import through such
    /// a module (`t.CODES` on `import self.table as t`) cannot be seen, so no
    /// import may be judged unused: E060's fix-it is a deletion, and applied
    /// here it strands every reference the check could not resolve.
    pub imports_unresolved: bool,
    /// The GRANTED module names under `--profile critical`, already
    /// expanded from capability names (`--allow Rand` → `random`) at the
    /// CLI boundary. Empty = deny-all.
    pub critical_allow: Vec<String>,
    /// #4008: the places in user code that leave the memory-safety guarantee
    /// — each `@extern` fn and the first raw pointer of each declaration —
    /// gathered over the entry program and every user module it imports, in
    /// any profile. `almide build` names them on its `Built` line, so a build
    /// that reaches FFI is told apart from one that does not.
    pub outside_guarantee: Vec<String>,
    pub(crate) current_span: Option<crate::ast::Span>,
    /// #2097: a postfix `!` / `?` node's span covers only the operator
    /// character, so the argument text under an E005 caret is `!`. This
    /// maps that span to the operand's span (the full call text), keyed by
    /// (line, col, end_col). Recorded where the postfix is inferred.
    pub(crate) postfix_inner_spans: std::collections::HashMap<(usize, usize, usize), crate::ast::Span>,
    /// Span of the current call's callee expression (the identifier
    /// / member reference). Set by `check_named_call_spanned` so E002
    /// can emit a `try_replace` range pointing exactly at the name
    /// token rather than the whole call. Cleared after each callee.
    pub(crate) callee_span_hint: Option<crate::ast::Span>,
    /// Span of the enclosing Call expression (covers callee + args +
    /// parentheses). Set by `infer_call` before descending into
    /// `check_call_with_type_args`, so diagnostics that need to
    /// rewrite the whole call (UFCS `x.to_uppercase()` →
    /// `string.to_upper(x)`) can target the full range.
    pub(crate) call_span_hint: Option<crate::ast::Span>,
    /// Explicit type args of a `module.fn[T](..)` call, handed from the
    /// Member callee arm to the static module resolution that names the fn
    /// (#3495). `None` outside that window.
    pub(crate) member_call_type_args: Option<Vec<Ty>>,
    /// `mut` parameter indices from the last resolved function signature.
    /// Set by `check_named_call_with_type_args`, consumed by callers
    /// that have access to argument expressions for mutability validation.
    pub(crate) last_mut_params: Vec<usize>,
    /// Argument spans for the current call. Set before `check_named_call_*`
    /// so E005 can point at the exact argument expression.
    pub(crate) arg_spans: Vec<Option<crate::ast::Span>>,
    /// #2349: the receiver identifier of the call being checked, when it is a
    /// LOCAL binding that shadows a module of the same name (#2345). The call
    /// then desugars through UFCS, so the receiver becomes an argument the
    /// author never wrote and every arity and method error is off by one
    /// against what they read. Set by `check_call_target_member`, cleared
    /// after that call's checking, and consumed by the diagnostics to say
    /// WHICH argument is not theirs — the fact is free here because the
    /// shadowing test had to be made anyway to route the call.
    pub(crate) shadowed_receiver: Option<almide_base::intern::Sym>,
    /// #558: named-arg reordering metadata for the current call —
    /// `(named_start, names)` where `named_start` is the index in the
    /// flattened positional args at which named args begin (their values were
    /// appended in SOURCE order), and `names` is the parallel param-name list.
    /// `check_named_call` uses this to validate each value against the param it
    /// NAMES (lowering binds by name), not the positional slot it landed in.
    pub(crate) named_arg_meta: Option<(usize, Vec<almide_base::intern::Sym>)>,
    /// Ids for expressions the checker writes into the tree itself (a
    /// cross-module call's filled defaults): from the top of the id space,
    /// which no parse reaches, so they never alias a parsed node's type.
    pub(crate) next_synth_expr_id: u32,
    /// Expected-type hint for the NEXT lambda argument's parameters (#653).
    /// Set by `check_call_with_type_args` immediately before inferring a lambda
    /// arg whose call-parameter slot is a `Fn`; consumed (taken) by the
    /// `ExprKind::Lambda` inference arm to type unannotated params from the
    /// expected element type instead of a fresh var. `None` everywhere else.
    /// Per-slot `None` = no usable expectation for that param (the substituted
    /// slot still carried the CALLEE's own unbound generic — pinning a literal
    /// sig generic like `A` would disconnect the lambda param from the
    /// union-find and it would silently default to Int later).
    pub(crate) lambda_arg_hint: Option<Vec<Option<crate::types::Ty>>>,
    /// #1055: the enclosing call slot for the lambda being inferred is an
    /// `effect (A) -> B` fn type — the body gets effect-fn ergonomics and the
    /// lambda types as the effect carrier `(A) -> Result[B, String]`.
    pub(crate) lambda_slot_effect: bool,
    /// The fn type each lambda inside data or a branch is expected to have,
    /// keyed by the lambda (`expect_effect.rs`, #3749).
    pub(crate) lambda_expect: std::collections::HashMap<crate::ast::ExprId, crate::types::Ty>,
    /// The expected result of each call an effect expectation reached, and
    /// the one armed for the call whose args are being inferred.
    pub(crate) call_expect: std::collections::HashMap<crate::ast::ExprId, crate::types::Ty>,
    /// The expected type of a `??` fallback, keyed by the fallback: applied
    /// once the `??` operand is inferred, unless that operand's payload holds
    /// pure closures (data decides, as for a call's args).
    pub(crate) qq_fallback_expect: std::collections::HashMap<crate::ast::ExprId, crate::types::Ty>,
    pub(crate) pending_call_ret: Option<crate::types::Ty>,
    /// #2588: the declared return type of the lambda being inferred, when its
    /// expected type is a `Fn` known from a declaration (a fn return type, a
    /// call slot). A lambda BODY that is itself a lambda inherits it, so
    /// `(next) => (req) => …` against `(Handler) -> Handler` checks the inner
    /// lambda as an effect body.
    pub(crate) lambda_ret_expect: Option<crate::types::Ty>,
    /// #2588: the declared ELEMENT type of the list literal being inferred,
    /// when it fills a `List[<fn type>]` call slot. Each lambda element is
    /// checked against it — `http.wrap(app, [(next) => (req) => …])` types
    /// every inline middleware as a `HttpMiddleware`.
    pub(crate) list_elem_expect: Option<crate::types::Ty>,
    /// #3469: the fn-typed call slot a bare fn reference is filling, so an
    /// E096 hint can suggest a lambda of the slot's arity.
    pub(crate) fn_value_slot: Option<crate::types::Ty>,
    pub(crate) constraints: Vec<Constraint>,
    /// A slot of an `ok(..)` / `err(..)` its argument leaves open — the ERR type
    /// of `ok(x)`, the OK type of `err(e)` — paired with the enclosing fn's
    /// declared Result argument for that slot. The slot is a FRESH var the
    /// program's own constraints decide; the declared type fills it only if
    /// nothing did (`solve_constraints`). Pinning it up front typed a non-tail
    /// `err("neg")` in a `-> String!` fn as `Result[String, String]`, so
    /// `let r: Result[Int, String] = if c then ok(c) else err("neg")` was E001
    /// (#2599).
    pub(crate) result_slot_defaults: Vec<(Ty, Ty)>,
    pub(crate) uf: UnionFind,
    /// Named-type pairs currently being unified structurally. Unifying two
    /// DIFFERENT-named nominal types expands both to their record forms and
    /// recurses into the fields; a RECURSIVE type (`El = { children: List[El] }`
    /// vs a module twin `lib.El`) re-reaches the same pair and would recurse
    /// forever (stack overflow — the svg cross-module render). Equi-recursive
    /// unification: a pair already in progress unifies coinductively (true).
    pub(crate) unify_named_in_progress: std::collections::HashSet<(almide_base::intern::Sym, almide_base::intern::Sym)>,
    /// Module-name prefix active during `infer_module`. `None` for the
    /// main program. Used by the `TopLet` inference branch to write
    /// back inferred types under the prefixed `env.top_lets` key
    /// (`util.ANON`) that `register_decls` seeded — otherwise module
    /// top_lets without explicit ascription regress to `Ty::Unknown`
    /// and codegen emits `LazyLock<_>`.
    pub(crate) current_module_prefix: Option<String>,
    /// Deferred resolution targets for expressions whose types depend on
    /// a yet-unbound TypeVar's structure (e.g. `p.1` on a fresh lambda
    /// param). Each entry is `(object_ty, index, result_var)`: once
    /// `object_ty` resolves to a `Tuple`, `result_var` is unified with
    /// `elems[index]`. Drained iteratively after `solve_constraints`
    /// to give the union-find a chance to propagate before resolution.
    pub(crate) deferred_tuple_indices: Vec<(Ty, usize, Ty)>,
    /// Deferred field accesses: `(object_ty, field_name, result_var)`.
    /// Registered when `obj.field` is inferred while `obj` is an unresolved
    /// inference var. After solving, `object_ty` should be concrete and the
    /// field type can be looked up and unified with `result_var`.
    pub(crate) deferred_field_accesses: Vec<(Ty, almide_base::intern::Sym, Ty, Option<crate::ast::Span>)>,
    /// Map literal key types to validate after constraint solving.
    /// Each entry: (key_type, span) — checked via `is_hash()` once types are resolved.
    pub(crate) deferred_map_key_checks: Vec<(Ty, Option<crate::ast::Span>)>,
    /// Every interpolation segment, awaiting the post-solve string-form
    /// checks (`interp_string_form.rs`): the E089 "no defined string form"
    /// rejection (Bytes, Unit, Matrix, a raw pointer, a function value or a
    /// value holding one), the requirement a generic fn's segment places on
    /// its callers (#2496), and the #1051 Result-debug-form warning for a
    /// segment the lowering will NOT auto-`?` — `${resp}` holding a Result
    /// prints `ok(…)`/`err(…)`, legal for debug output but a silent surprise
    /// when the writer meant the payload (the http.serve handler trap).
    pub(crate) deferred_result_interp_checks: Vec<InterpSite>,
    /// Calls to a GENERIC user fn, with the generic bindings the call
    /// pinned, awaiting the post-solve instantiation check (#2496): once the
    /// bindings resolve they are moved to `generic_calls` and judged against
    /// the callee's `interp_reqs`.
    pub(crate) deferred_generic_calls: Vec<DeferredGenericCall>,
    /// The fn whose body is being checked, as the key its callers resolve it
    /// under (`{module}.{name}` inside a module, bare in the entry), and its
    /// generic parameter names. `None` outside a fn body.
    pub(crate) current_fn: Option<(Sym, Vec<Sym>)>,
    /// #3250, checker-wide: the resolved call graph and extern set the
    /// `@pure` check (E092) closes over.
    pub(crate) purity: pure_attr::PurityFacts,
    /// #2496, checker-wide (survives the per-program union-find swap): for
    /// each generic fn, the segment types (in its rigid generics) its body
    /// interpolates — a requirement every instantiation must meet.
    pub(crate) interp_reqs: std::collections::HashMap<Sym, Vec<InterpReq>>,
    /// #2496, checker-wide: every call to a generic user fn with its
    /// RESOLVED bindings. The entry program and the modules are inferred in
    /// an order the source does not show, so a call and the requirement it
    /// violates may live in files inferred either way round; both sides are
    /// kept and the check re-runs at each program's post-solve.
    pub(crate) generic_calls: Vec<GenericCall>,
    /// #2496: (call site, requirement origin) pairs already reported, so the
    /// per-program re-run never reports one twice.
    pub(crate) interp_reported: std::collections::HashSet<(String, usize, usize, String, usize, usize)>,
    /// Order-sensitive combinator subjects/keys (list.sort/min/max, sort_by's
    /// key) awaiting the post-solve ORDERABLE-element check (E030).
    pub(crate) deferred_ord_elem_checks: Vec<(Ty, Option<crate::ast::Span>, String)>,
    /// Operand types of `==` / `!=` / `assert_eq` / `assert_ne` awaiting the
    /// post-solve EQUALITY check (E016, #2606): a function anywhere in the
    /// type has no equality ("Function types are never Eq",
    /// docs/specs/type-system.md).
    pub(crate) deferred_eq_checks: Vec<EqSite>,
    /// #4239, checker-wide like `interp_reqs`: for each generic fn, the
    /// operand types (in its rigid generics) its body compares with `==` —
    /// a requirement every instantiation must meet: a generic compare is
    /// structural, so no instantiation may hold a Secret (E103).
    pub(crate) eq_reqs: std::collections::HashMap<Sym, Vec<InterpReq>>,
    /// #4239: (call site, requirement origin) pairs already reported.
    pub(crate) eq_reported: std::collections::HashSet<(String, usize, usize, String, usize, usize)>,
    /// Record-update bases (`{ ...b }`) awaiting the post-solve opaque
    /// check (E033): a base whose type is still open at the spread is
    /// judged once it resolves. The third column is the type parameters
    /// with a record-shape bound in scope at the spread: a base that
    /// resolves to any OTHER type parameter is E122 (#4285).
    pub(crate) deferred_opaque_spreads: Vec<(Ty, Option<crate::ast::Span>, Vec<Sym>)>,
    /// Comparison operand pairs awaiting the post-solve one-type check
    /// (E037, #4018 / security row 11b): see `eq_operands.rs`.
    pub(crate) deferred_eq_pair_checks: Vec<eq_operands::EqPairSite>,
    /// Annotation-resolved types awaiting the post-solve UNKNOWN-NAME check
    /// (E029): a `Ty::Named` whose sym is not a declared type compiles to a
    /// nonexistent Rust type (E0412/E0422/E0425) after `check` accepted — the
    /// acceptance-parity gap differential-fuzz seed 20260718 index 940 hit
    /// with a mutated-away `type` declaration. Generic params are immune by
    /// construction: resolve_type_expr turns an in-scope generic into
    /// `Ty::TypeVar` at annotation time, never `Named`.
    pub(crate) deferred_unknown_type_checks: Vec<(Ty, Option<crate::ast::Span>, String)>,
    /// The names a qualified-type E029 already reported (#3336), whole and
    /// with the qualifier stripped (the resolver hands the bare name on): the
    /// plain E029 walk roots them without a second diagnostic.
    pub(crate) qualified_type_misses: std::collections::HashSet<Sym>,
    /// Diagnostics about a value whose type is an UNDECLARED name (#2771):
    /// `e.count` on `e: Entyr` is a consequence of the unknown type, not a
    /// second error, and its hint ("values outside records have no fields")
    /// sends the reader toward the wrong fix. Held here keyed by the name;
    /// post-solve, the E029 walk drops every entry whose name it reported
    /// and emits the rest, so a suppressed site never loses its only error.
    pub(crate) deferred_cascade_diags: Vec<(Sym, Diagnostic)>,
    /// Where the current pass's declaration-body diagnostics begin: the
    /// root-cause E029s are spliced in here, ahead of anything their unknown
    /// type caused, so a reader of the first N diagnostics sees the cause.
    pub(crate) body_diag_start: usize,
    /// Empty-collection producers whose element type must be inferable from
    /// context. Each entry is the producer's result `Ty` (carrying the fresh
    /// element type var), the construct kind (for the diagnostic's wording), and
    /// its span. Validated post-solve by [`Checker::validate_empty_collection_elements`]:
    /// if a slot is STILL an unresolved var after the whole program is solved, the
    /// element type cannot be inferred and it is a compile error (E018) — the
    /// Rust/Swift rule, never silently defaulted. See `docs/contracts` C-058.
    pub(crate) deferred_empty_collection_checks: Vec<EmptyCollectionSite>,
    /// Integer literals whose magnitude exceeds `i64::MAX`, re-checked post-solve
    /// against their CONTEXT so the range is type-aware (#626). A bare literal in
    /// a default `Int` (i64) context that overflows would otherwise SILENTLY fold
    /// to 0 on both targets (`lower` + both codegens parse with `.unwrap_or(0)`).
    /// Two valid forms are exempted at registration time, not here: a literal
    /// bound to / annotated as a wider type (`let u: UInt64 = …`) and the negated
    /// `i64::MIN` magnitude (`-9223372036854775808`).
    pub(crate) deferred_int_overflow_checks: Vec<IntOverflowSite>,
    pub(crate) deferred_float_overflow_checks: Vec<FloatOverflowSite>,
    /// Un-annotated value bindings / discarded expression statements whose
    /// inferred type must be fully decidable. Each entry carries the binding's
    /// value `Ty` (with inference vars intact), an optional binding name (for the
    /// diagnostic's wording / fix), and the span. Validated post-solve by
    /// [`Checker::validate_unresolved_binding_types`]: if the resolved type still
    /// holds an unbound `?`-prefixed inference var ANYWHERE after the whole
    /// program is solved, that slot was never pinned by context (e.g. the error
    /// type of `result.or_else(r0, (e) => ok(0))`, only reachable through the
    /// un-exercised `err` branch). That is a compile error (E025) — the same
    /// Rust/Swift rule E018 enforces for empty collections, never silently
    /// defaulted. Without it the value passed `check` and then tripped the
    /// ConcretizeTypes COMPILER-BUG gate on BOTH targets (#662).
    pub(crate) deferred_unresolved_binding_checks: Vec<UnresolvedBindingSite>,
    /// #3505: the inference vars a constraint the last solve could NOT
    /// satisfy left open — the slot of an expression that already errored
    /// (a `fan.map` callback that returns a bare value leaves its `ok` slot
    /// unbound). Reset by every solve and read by the E025 validation that
    /// follows it: a binding whose only undecidable slots are these is the
    /// prior error's residue, not an undecidable program (the #2096 family).
    pub(crate) errored_slots: Vec<Ty>,
    /// Generic calls whose type parameters must each be determined (#3495,
    /// E025's call edition) — see `uninferable_type_param.rs`.
    pub(crate) deferred_type_param_checks: Vec<TypeParamSite>,
    /// Calls to an `@input_sink` fn awaiting the post-solve input-type
    /// check (E110, row 22) — see `input_sink.rs`.
    pub(crate) deferred_input_sink_checks: Vec<InputSinkSite>,
    /// Protocol bounds whose type parameter was an open inference var at the
    /// call, judged post-solve — see `calls::DeferredBoundSite`.
    pub(crate) deferred_protocol_bounds: Vec<calls::DeferredBoundSite>,
    /// Where E111 (a type over the `type_size` budget, ADR-0030) was
    /// reported, so one site is named once — see `type_budget.rs`.
    pub(crate) type_budget_sites: std::collections::HashSet<(usize, usize)>,
    /// #1123 / ADR-0008 N+1: sites where the pre-switch implementation
    /// inserted implicit propagation (auto-`?`). Post-solve, every site whose
    /// type resolved to Result is a hard error — E042 (must-use: a discarded
    /// statement-position Result, the 5th field true) or E041 (implicit
    /// propagation at every other position class) — with the mechanical `!`
    /// insertion where the span is a plain call.
    /// (ty, span, position label, mechanical, must_use)
    pub(crate) deferred_implicit_prop_checks: Vec<(Ty, Option<ast::Span>, &'static str, bool, bool)>,
    /// Spans `(line, col, end_col)` of calls whose resolved callee is an
    /// `effect fn` declared `-> T` with a non-Result `T` (#2653) — read when an annotated `let` mismatch decides
    /// whether its `!` repair is the spelling of the callee's own declared
    /// type (machine-applicable) or a choice among consumptions.
    pub(crate) effect_call_spans: std::collections::HashSet<(usize, usize, usize)>,
    /// #3515: the E006s on fallible effect callees whose hint names the `!`,
    /// and the cascade E001s they own (`effect_isolation_cascade.rs`).
    pub(crate) isolation_cascade: effect_isolation_cascade::IsolationCascade,
    /// #3522: the calls to effect fns declared `-> Option[T]`, for the `??`
    /// whose fallback is that `T` (`qq_effect_bang.rs`).
    pub(crate) effect_option_calls: qq_effect_bang::EffectOptionCalls,
    /// #2927: the expectation handed to the NEXT `infer_expr` (a tail
    /// position's), and the one of the expression being inferred now. See
    /// `arm_blame.rs`.
    pub(crate) tail_expect: Option<types::TailExpect>,
    pub(crate) expr_expect: Option<types::TailExpect>,
    /// ADR-0006 D1 (#1108 Phase 2a): fns DECLARED with the `-> T!` marker.
    /// Resolution erases the marker into Result[T, String], so the 1-bit
    /// fallibility of a NAMED callback argument (`list.map(xs, parse)`) is
    /// recorded here at declaration time.
    pub(crate) fallible_marker_fns: std::collections::HashSet<Sym>,
    /// Call sites the fallible-HOF normalization REWROTE (`list.map` →
    /// `list.try_map`, keyed by the module Ident's ExprId): the try_
    /// deprecation warning (E043) must fire only on USER-SPELLED try_*.
    pub(crate) hof_rewritten_calls: std::collections::HashSet<almide_lang::ast::ExprId>,
    /// #2601: every `!` inside a lambda whose operand's error type is not
    /// `String` — the lambda's failure channel is `String` when its `!`s disagree (ADR-0021; formerly always, ADR-0012
    /// D4 / ADR-0009 L3), so that `!` erases the typed error into its
    /// Debug text. Recorded (erased type, `!` span) so a LATER `!` that
    /// propagates the erased `String` into a fn with a typed error can name
    /// the callback as the cause instead of only "fails with `String`".
    /// The third field is the enclosing fn (`current_fn`), so a value-consumed
    /// erasure is named only inside the fn that made it (#2722).
    pub(crate) lambda_err_erasures: Vec<(Ty, Option<crate::ast::Span>, Option<Sym>)>,
    /// ADR-0021: every lambda's failure channel ε — open while its body is
    /// inferred, defaulted to the join of its `!` operands, then judged.
    pub(crate) lambda_channels: lambda_channel::LambdaChannels,
    /// Set while a `!` is judged: the `lambda_err_erasures` length before its
    /// operand was inferred, so the erasures inside THAT operand are known.
    pub(crate) bang_erasure_mark: Option<usize>,
    /// Annotated `let`/`var` bindings, re-checked post-solve for the numeric
    /// narrowing direction (#867). The solver joins numeric widths
    /// symmetrically — peer sites like list elements and `assert_eq` args
    /// must not depend on visit order — so the one-way rule (a sized value
    /// does not flow into an `Int`/`Float` slot; write `.to_int64()`) is
    /// enforced at the sites where expected/actual is real: call arguments
    /// (`types_mismatch`) and these annotation sites.
    pub(crate) deferred_numeric_narrowing_checks: Vec<NumericNarrowingSite>,
    /// Top-let `env.top_lets` writes awaiting the post-solve upgrade. The
    /// `TopLet` branch resolves its initializer type BEFORE `solve_constraints`
    /// runs, so a generic-ctor initializer (`let MAYBE = some(Cfg {…})`) stores
    /// `Option[Unknown]` — its payload constraint is still unsolved — and every
    /// cross-module reader then sees an Unknown payload (the
    /// option_record_toplet wasm wall). Each entry is `(top_lets key, ty with
    /// inference vars intact)`; [`Checker::flush_pending_toplet_tys`] re-resolves
    /// after solving and upgrades entries that are still partially Unknown.
    /// Drained by each inference flow AFTER its own solve and BEFORE its
    /// union-find is swapped back (a pending var resolved against a different
    /// UF would produce garbage).
    pub(crate) pending_toplet_tys: Vec<(almide_base::intern::Sym, Ty)>,
}

/// An integer literal that does not fit `i64`, pending a post-solve range check.
#[derive(Debug, Clone)]
pub(crate) struct IntOverflowSite {
    /// The literal's `ExprId` — used to drop the site if a wider annotation
    /// later exempts it (the value of `let u: UInt64 = …`).
    pub expr_id: crate::ast::ExprId,
    /// Raw lexed text (underscores / radix prefix intact).
    pub raw: String,
    /// True when the literal is the operand of a unary minus, so its negation
    /// (down to `i64::MIN`) is the value that must fit — `2^63` is then valid.
    pub negated: bool,
    /// The declared type the literal is bound/annotated to, when it is the direct
    /// value of `let x: T = …` / `var x: T = …`. `None` ⇒ a default `Int` (i64)
    /// context. A wider `T` (e.g. `UInt64`) makes a >i64 literal valid.
    pub context_ty: Option<Ty>,
    pub span: Option<crate::ast::Span>,
}

/// A float literal whose magnitude exceeds f32's finite range, pending the
/// post-solve check: an error ONLY if its effective type resolves to Float32
/// (rustc rejects the emitted `<lit>f32` — the float sibling of the E024
/// integer domain; Wave 4 L7). Unlike ints, no context threading is needed:
/// a float literal's Float32-ness IS its solved type (the C-182 context typing).
#[derive(Debug, Clone)]
pub(crate) struct FloatOverflowSite {
    pub expr_id: crate::ast::ExprId,
    pub value: f64,
    /// The declared type when the literal is the direct value of an annotated
    /// binding/field — a bare literal's own solved type stays `Float`, so the
    /// Float32 context lives on the binding and must be pinned here (the same
    /// reason `IntOverflowSite` carries it).
    pub context_ty: Option<Ty>,
    pub span: Option<crate::ast::Span>,
}

/// An annotated `let`/`var` binding, pending the post-solve numeric-narrowing
/// direction check (#867). See `deferred_numeric_narrowing_checks`.
#[derive(Debug, Clone)]
pub(crate) struct NumericNarrowingSite {
    /// The declared annotation type.
    pub expected: Ty,
    /// The initializer's inferred type, inference vars intact.
    pub actual: Ty,
    /// The binding, for the diagnostic ("let 'x'").
    pub context: String,
    pub span: Option<crate::ast::Span>,
}

// (signed, bit-width) for each sized integer type; None for non-integer types
// (not our diagnostic).
fn int_type_signed_bits(ty: &Ty) -> Option<(bool, u32)> {
    match ty {
        Ty::Int | Ty::Int64 => Some((true, 64)),
        Ty::Int8 => Some((true, 8)), Ty::Int16 => Some((true, 16)), Ty::Int32 => Some((true, 32)),
        Ty::UInt8 => Some((false, 8)), Ty::UInt16 => Some((false, 16)),
        Ty::UInt32 => Some((false, 32)), Ty::UInt64 => Some((false, 64)),
        _ => None,
    }
}

/// The signed type of the same width, for an unsigned integer type. Used to
/// name the concrete alternative in the "unsigned has no negative values"
/// diagnostic, so the hint points at a type instead of at a concept.
pub(crate) fn signed_counterpart(ty: &Ty) -> Option<&'static str> {
    match ty {
        Ty::UInt8 => Some("Int8"), Ty::UInt16 => Some("Int16"),
        Ty::UInt32 => Some("Int32"), Ty::UInt64 => Some("Int64"),
        _ => None,
    }
}

/// Why an int literal does not fit its context. Three deviations exist and they
/// take three different fixes, so the E024 hint has to know WHICH one it is —
/// telling a reader to shrink a literal that no magnitude could rescue, or to
/// widen to a type that does not exist, sends them somewhere there is nothing.
///
/// Deciding it once, here, is deliberate. This file used to answer "does it
/// fit" and the diagnostic used to answer "why not" separately, which is the
/// same hand-synced-copies shape `literals.rs` was extracted to end: two
/// derivations of one fact drift, and the drift shows up as a diagnostic that
/// contradicts the check that produced it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LiteralFit {
    /// Representable in this context.
    Fits,
    /// Too large for the type's own domain — would silently fold to 0.
    Magnitude,
    /// Negated in an UNSIGNED context. Not a magnitude question: an unsigned
    /// type has no negative values at ANY magnitude. `-0` is not this — it is
    /// `0`, which every unsigned type represents.
    Sign,
}

/// The int literal `value` ultimately denotes, seen through any chain of parens
/// and unary minus: its `ExprId`, its raw text, and the NET sign the source
/// applies to it. `None` when `value` is not such a chain.
///
/// The chain has to be walked to the END, and both facts this returns are why.
///
/// REACH: one level is not enough, because a literal is routinely written with
/// more than one node above it. `-(300)` parks a `Paren` between the minus and
/// the digits; `--300` parks a second `Unary`. Stopping at the first node left
/// those forms with no range context at all, so `let m: Int8 = -(300)` passed
/// `check` and rustc then rejected the emitted `-300i8` — the check-vs-build
/// gap E024 exists to close (differential fuzz, seed 1785217538023450905).
///
/// PARITY: the count matters as much as the reach, and in the opposite
/// direction. `-9223372036854775808` is `i64::MIN` and valid; `--9223372036854775808`
/// is +2^63, which NO signed type represents. A walk that recorded "there was a
/// minus somewhere" rather than how many would call the second one valid and let
/// it fold silently — the failure the negated bound was introduced to prevent.
///
/// Derived once, here, because two callers need it: the `Unary` inference marks
/// the site's sign, and the annotated-binding hook pins the site's declared type.
/// They used to peel separately and agree only on the single-minus case.
pub(crate) fn int_literal_chain(
    value: &crate::ast::Expr,
) -> Option<(crate::ast::ExprId, String, bool)> {
    use crate::ast::ExprKind;
    let mut cur = value;
    let mut negated = false;
    loop {
        match &cur.kind {
            ExprKind::Int { raw, .. } => return Some((cur.id, raw.clone(), negated)),
            ExprKind::Paren { expr } => cur = expr,
            ExprKind::Unary { op, operand, .. } if op.as_str() == "-" => {
                negated = !negated;
                cur = operand;
            }
            _ => return None,
        }
    }
}

/// The float sibling of [`int_literal_chain`]: reach a FLOAT literal through any
/// paren/unary-minus chain. Magnitude is sign-symmetric for the f32 range check,
/// so no negation flag is carried.
pub(crate) fn float_literal_chain(value: &crate::ast::Expr) -> Option<(crate::ast::ExprId, f64)> {
    use crate::ast::ExprKind;
    let mut cur = value;
    loop {
        match &cur.kind {
            ExprKind::Float { value: v, .. } => return Some((cur.id, *v)),
            ExprKind::Paren { expr } => cur = expr,
            ExprKind::Unary { op, operand, .. } if op.as_str() == "-" => cur = operand,
            _ => return None,
        }
    }
}

/// Classify `raw` against the range `ty` can represent in this position.
///
/// For a SIGNED type the magnitude bound is `MAX` (or `MAX+1` when `negated`,
/// reaching `MIN`). For an unsigned type it is the unsigned `MAX` — the FULL
/// declared domain: the i64 slot is a 64-bit PATTERN and the `UInt64` upper
/// half is carried in it, with `IntOp::DivU`/`ModU`/`LtU`… reading it
/// unsigned on both targets (#872). (The interim carrier cap that rejected
/// that band is gone with the lane that replaced it.)
///
/// A non-integer type `Fits` — the literal does not belong there, and saying so
/// is the normal type checker's job, not this diagnostic's.
pub(crate) fn classify_int_literal(raw: &str, ty: &Ty, negated: bool) -> LiteralFit {
    let Some((signed, bits)) = int_type_signed_bits(ty) else { return LiteralFit::Fits };
    let clean = raw.replace('_', "");
    let (radix, digits) = crate::literals::radix_and_digits(&clean);
    let Ok(mag) = u128::from_str_radix(digits, radix) else {
        // The digits do not fit even the `u128` this comparison is done in, so
        // no integer width could hold them. This used to return "fits", and
        // `int_value` then folded the literal to 0 — a 44-digit literal printed
        // `0` with no diagnostic, past the end of the very check that exists to
        // stop that. The magnitude is the failure whatever the sign is, unless
        // the sign is independently wrong.
        return if negated && !signed { LiteralFit::Sign } else { LiteralFit::Magnitude };
    };
    let declared: u128 = if signed {
        if negated { 1u128 << (bits - 1) } else { (1u128 << (bits - 1)) - 1 }
    } else {
        (1u128 << bits) - 1
    };
    match () {
        _ if !signed && negated && mag != 0 => LiteralFit::Sign,
        _ if mag > declared => LiteralFit::Magnitude,
        _ => LiteralFit::Fits,
    }
}

/// The inclusive range `ty` accepts, as written in a diagnostic — `0...255`
/// (the Swift-style inclusive spelling, #966 — a diagnostic quoting the
/// retired `..=` would teach the very syntax E031 rejects).
///
/// Rust states this range in a note on its out-of-range literal error, and it
/// is the difference between a hint a reader can act on and one they have to go
/// look something up for. Few readers, human or model, hold `u32::MAX` in mind.
/// `None` for a non-integer type, which has no range to state.
pub(crate) fn int_type_range(ty: &Ty) -> Option<String> {
    let (signed, bits) = int_type_signed_bits(ty)?;
    Some(if signed {
        format!("-{}...{}", 1u128 << (bits - 1), (1u128 << (bits - 1)) - 1)
    } else {
        format!("0...{}", (1u128 << bits) - 1)
    })
}

/// The construct that produced an empty collection whose element type the
/// checker must be able to infer from context. Carried by an
/// [`EmptyCollectionSite`] so the E018 diagnostic can name the exact form and
/// show a matching annotation example.
#[derive(Debug, Clone, Copy)]
pub(crate) enum EmptyCollectionKind {
    /// An empty list literal `[]`.
    ListLiteral,
    /// An empty map literal `[:]` / `{}` (or the desugared `EmptyMap`).
    MapLiteral,
    /// `set.new()` — a generic `Set[A]` constructor with no element argument.
    SetNew,
    /// `list.with_capacity(n)` — a generic `List[A]` constructor whose only
    /// argument is the capacity, not an element.
    ListWithCapacity,
    /// The iterable of a `for _ in []` loop (an empty list literal in iterable
    /// position). Distinguished so the hint can suggest annotating the iterable.
    ForInEmpty,
}

/// One un-annotated binding / discarded expression to re-check after constraint
/// solving for an undecidable (never-pinned) inference var (#662).
#[derive(Debug, Clone)]
pub(crate) struct UnresolvedBindingSite {
    /// The binding's / expression's value type, with inference vars intact.
    /// Resolved against the union-find post-solve; an unbound `?N` survivor means
    /// the type was never pinned by context.
    pub ty: Ty,
    /// The binding name (`let`/`var`), or `None` for a discarded expression
    /// statement. Drives the diagnostic's primary fix (annotate the binding).
    pub name: Option<String>,
    /// Source span of the offending expression.
    pub span: Option<crate::ast::Span>,
}

/// One empty-collection producer to re-check after constraint solving.
#[derive(Debug, Clone)]
pub(crate) struct EmptyCollectionSite {
    /// The producer's result type, e.g. `List[?A]` / `Set[?A]` / `Map[?K, ?V]`.
    /// Resolved against the union-find post-solve; if any element/key/value slot
    /// is still an unresolved var, the element type was never pinned by context.
    pub ty: Ty,
    /// Which construct produced it (drives the diagnostic wording + example).
    pub kind: EmptyCollectionKind,
    /// Source span of the offending expression.
    pub span: Option<crate::ast::Span>,
}

impl Checker {
    /// Create a Checker from a pre-populated TypeEnv (from canonicalize_program).
    pub fn from_env(env: TypeEnv) -> Self {
        Checker {
            env, type_map: crate::types::TypeMap::new(),
            value_callees: std::collections::HashSet::new(),
            diagnostics: Vec::new(),
            source_file: None, source_text: None,
            in_bundled_module: false,
            profile_critical: false,
            imports_unresolved: false,
            critical_allow: Vec::new(),
            outside_guarantee: Vec::new(),
            current_span: None,
            postfix_inner_spans: std::collections::HashMap::new(),
            callee_span_hint: None,
            call_span_hint: None,
            member_call_type_args: None,
            last_mut_params: Vec::new(),
            arg_spans: Vec::new(),
            shadowed_receiver: None,
            named_arg_meta: None,
            next_synth_expr_id: 0xC000_0000,
            lambda_arg_hint: None,
            lambda_slot_effect: false,
            lambda_expect: std::collections::HashMap::new(),
            call_expect: std::collections::HashMap::new(),
            qq_fallback_expect: std::collections::HashMap::new(),
            pending_call_ret: None,
            lambda_ret_expect: None,
            list_elem_expect: None,
            fn_value_slot: None,
            constraints: Vec::new(), result_slot_defaults: Vec::new(), uf: UnionFind::new(),
            unify_named_in_progress: std::collections::HashSet::new(),
            current_module_prefix: None,
            deferred_tuple_indices: Vec::new(),
            deferred_field_accesses: Vec::new(),
            deferred_map_key_checks: Vec::new(),
            deferred_result_interp_checks: Vec::new(),
            deferred_generic_calls: Vec::new(),
            current_fn: None,
            purity: Default::default(),
            interp_reqs: std::collections::HashMap::new(),
            generic_calls: Vec::new(),
            interp_reported: std::collections::HashSet::new(),
            deferred_ord_elem_checks: Vec::new(),
            deferred_eq_checks: Vec::new(),
            eq_reqs: std::collections::HashMap::new(),
            eq_reported: std::collections::HashSet::new(),
            deferred_opaque_spreads: Vec::new(),
            deferred_eq_pair_checks: Vec::new(),
            deferred_empty_collection_checks: Vec::new(),
            deferred_int_overflow_checks: Vec::new(),
            deferred_float_overflow_checks: Vec::new(),
            deferred_numeric_narrowing_checks: Vec::new(),
            deferred_unresolved_binding_checks: Vec::new(),
            errored_slots: Vec::new(),
            deferred_type_param_checks: Vec::new(),
            deferred_input_sink_checks: Vec::new(),
            deferred_protocol_bounds: Vec::new(),
            type_budget_sites: std::collections::HashSet::new(),
            deferred_implicit_prop_checks: Vec::new(),
            effect_call_spans: std::collections::HashSet::new(),
            isolation_cascade: Default::default(),
            effect_option_calls: Default::default(),
            tail_expect: None,
            expr_expect: None,
            fallible_marker_fns: std::collections::HashSet::new(),
            hof_rewritten_calls: std::collections::HashSet::new(),
            lambda_err_erasures: Vec::new(),
            lambda_channels: Default::default(),
            bang_erasure_mark: None,
            deferred_unknown_type_checks: Vec::new(), qualified_type_misses: std::collections::HashSet::new(),
            deferred_cascade_diags: Vec::new(),
            body_diag_start: 0,
            pending_toplet_tys: Vec::new(),
        }
    }

    /// Extract the source substring covered by a single-line span. Returns
    /// `None` when `source_text` is unset (IDE / playground contexts) or
    /// the span is out-of-bounds. Used by Phase 3 diagnostics that need
    /// to interpolate existing source (e.g. E002 method-UFCS rewrites
    /// `x.to_uppercase()` to `string.to_upper(x)` — `x` comes from the
    /// object's span).
    pub(crate) fn source_slice(&self, span: crate::ast::Span) -> Option<String> {
        let text = self.source_text.as_deref()?;
        let mut line_start = 0usize;
        let mut cur_line = 1usize;
        for (i, b) in text.bytes().enumerate() {
            if cur_line == span.line { break; }
            if b == b'\n' {
                cur_line += 1;
                line_start = i + 1;
            }
        }
        if cur_line != span.line { return None; }
        let line_end = text[line_start..].find('\n').map(|i| line_start + i).unwrap_or(text.len());
        let line_slice = &text[line_start..line_end];
        let col_to_byte = |target: usize| -> Option<usize> {
            match line_slice.char_indices().nth(target - 1) {
                Some((b, _)) => Some(b),
                None => {
                    let n = line_slice.chars().count();
                    if target == n + 1 { Some(line_slice.len()) } else { None }
                }
            }
        };
        let start = col_to_byte(span.col)?;
        let end_col = if span.end_col > span.col { span.end_col } else { span.col + 1 };
        let end = col_to_byte(end_col)?;
        if end < start || end > line_slice.len() { return None; }
        Some(line_slice[start..end].to_string())
    }

    /// Push a diagnostic, automatically attaching the current expression's span.
    pub(crate) fn emit(&mut self, mut diag: Diagnostic) {
        if diag.line.is_none() {
            if let Some(span) = &self.current_span {
                if let Some(file) = &self.source_file {
                    diag.file = Some(file.clone());
                }
                diag.line = Some(span.line);
                diag.col = Some(span.col);
                if span.end_col > span.col {
                    diag.end_col = Some(span.end_col);
                }
            }
        }
        self.diagnostics.push(diag);
    }

    pub(crate) fn fresh_var(&mut self) -> Ty {
        let id = self.uf.fresh();
        Ty::TypeVar(sym(&format!("?{}", id)))
    }

    pub(crate) fn constrain(&mut self, expected: Ty, actual: Ty, context: impl Into<String>) {
        self.constrain_with_hint(expected, actual, context, None);
    }

    /// Reject arithmetic that mixes a SIZED numeric type with a canonical
    /// `Int` / `Float` VALUE, and return the sized type so inference carries on.
    ///
    /// The mixed-width rule (`Int32 + Int16`) was enforced on the sized types
    /// only, which let the same mistake through whenever the wide side was
    /// spelled `Int`: `fn add32(a: Int32, b: Int) -> Int32 = a + b` passed
    /// `check`, failed the native build with a rustc E0308, and on wasm — where
    /// every scalar rides one i64 — computed a value outside the declared width
    /// (#902). Spelling the same parameter `Int64` WAS caught, so the rule was
    /// really enforcing a spelling rather than a type.
    ///
    /// The canonical side is exempt only when it is a LITERAL-ONLY expression,
    /// which is the case the permissive pair exists for: `let x: Int32 = 1;
    /// x + 2` must keep working, because the literal adopts the sized width at
    /// lowering. A literal-only tree is the same shape lowering retypes whole —
    /// literals, negation, and arithmetic over them, nothing that could have
    /// chosen a width of its own.
    pub(crate) fn check_mixed_canonical_width(
        &mut self,
        op: &str,
        lc: &Ty,
        rc: &Ty,
        left: &ast::Expr,
        right: &ast::Expr,
    ) -> Option<Ty> {
        let canonical_peer = |sized: &Ty, canon: &Ty| match (sized, canon) {
            (s, Ty::Int) if is_sized_int(s) => true,
            (s, Ty::Float) if matches!(s, Ty::Float32 | Ty::Float64) => true,
            _ => false,
        };
        let (sized, canon_ty, canon_expr) = if canonical_peer(lc, rc) {
            (lc, rc, right)
        } else if canonical_peer(rc, lc) {
            (rc, lc, left)
        } else {
            return None;
        };
        // A LITERAL canonical side is the case the permissive pair exists for: it
        // adopts the sized width at lowering, so it is not an error. But the
        // RESULT is still the SIZED type — returning `None` here let the caller
        // fall through to its `lt.clone()` default and type `0 - int8v` as
        // canonical `Int`, while lowering had already stamped the whole
        // literal-only tree Int8. The checker then said `i64` over an `i8`
        // expression and the generated Rust would not build (the
        // `self_hosted_float_convert` shape: `let nm = 0 - int8.from(f)`).
        // Same rule as the peer join below — the sized member wins.
        if is_literal_numeric_ast(canon_expr) {
            return Some(sized.clone());
        }
        self.emit(err(
            format!(
                "operator '{}' mixes sized numeric type {} with a canonical {} value — \
                 explicit conversion required (e.g. `{}.from(x)`)",
                op,
                sized.display(),
                canon_ty.display(),
                sized.display().to_lowercase()
            ),
            "Convert one side with `<type>.from(x)` (`int32.from(x)`, `float64.from(x)`) before the op. A literal \
             adopts the sized width automatically; a VALUE does not.",
            format!("operator {}", op),
        ));
        Some(sized.clone())
    }

    /// The PEER-JOIN half of the same width rule (#880).
    ///
    /// `check_mixed_canonical_width` above governs the operator sites, where the
    /// two operands really are symmetric. A peer join — list elements, `if` /
    /// `match` arms — is not: it took the FIRST peer's type as the join, so
    /// `[1, u8v]` typed the whole literal `List[Int]` while `[u8v, 1]` typed it
    /// `List[UInt8]`. The same program, elements swapped, two different types;
    /// the `Int` reading then emitted `vec![1i64, 3u8]`, which rustc rejects.
    ///
    /// The SIZED peer is the only one that ever chose a width, so it wins the
    /// join and the canonical peers coerce into it — but a canonical peer may
    /// coerce only when it is a LITERAL (the same exemption as the operator
    /// rule: lowering retypes a literal-only tree whole, and nothing else).
    /// A canonical VALUE keeps its own i64/f64 width and is an error.
    ///
    /// `peers` is `(type, span, is_literal_only)` per member, already inferred —
    /// the caller owns the AST walk, which keeps this free of the borrow that
    /// holding `&ast::Expr` across `&mut self` would need. Returns the joined
    /// (sized) type, or `None` when the peers are not a canonical/sized mix.
    pub(crate) fn join_sized_peers(
        &mut self,
        peers: &[(Ty, Option<ast::Span>, bool)],
        context: &str,
    ) -> Option<Ty> {
        let resolved: Vec<Ty> = peers.iter().map(|(t, _, _)| resolve_ty(t, &self.uf)).collect();
        let sized = resolved.iter().find(|t| is_narrow_sized(t))?.clone();
        let saved = self.current_span;
        for (i, t) in resolved.iter().enumerate() {
            if !is_canonical_peer_of(&sized, t) || peers[i].2 {
                continue;
            }
            self.current_span = peers[i].1.or(saved);
            self.emit(err(
                format!(
                    "{} mixes sized numeric type {} with a canonical {} value — \
                     explicit conversion required (e.g. `{}.from(x)`)",
                    context,
                    sized.display(),
                    t.display(),
                    sized.display().to_lowercase()
                ),
                "Convert the value with `<type>.from(x)` (`int32.from(x)`, `float64.from(x)`) so every peer has \
                 the same width. A literal adopts the sized width automatically; a VALUE \
                 does not.",
                context.to_string(),
            ).with_code("E001"));
        }
        self.current_span = saved;
        Some(sized)
    }

    /// `if` / `while` take a `Bool` condition, full stop — Almide has no
    /// truthiness, and until this constraint existed the checker accepted every
    /// condition type (#896). `if 1 then …` ran with C-style truthiness and
    /// `if "s" then …` passed `check` and then died in codegen as an ICE; both
    /// are now the ordinary E001 the language always claimed they were.
    ///
    /// In an effect fn a condition may still be wearing its `Result[Bool, E]`
    /// wrapper (the same auto-unwrap asymmetry the if-branch comparison below
    /// handles), so compare at the unwrapped level when `auto_unwrap` is on.
    pub(crate) fn constrain_condition(&mut self, cond: &ast::Expr, cond_ty: Ty, keyword: &str) {
        let actual = if self.env.auto_unwrap {
            match resolve_ty(&cond_ty, &self.uf) {
                Ty::Applied(crate::types::TypeConstructorId::Result, ref args) if args.len() == 2 => {
                    // #1123: the condition's Result is stripped implicitly.
                    let mech = matches!(cond.kind, ast::ExprKind::Call { .. });
                    self.deferred_implicit_prop_checks.push((
                        cond_ty.clone(), cond.span, "of this condition", mech, false,
                    ));
                    args[0].clone()
                }
                _ => cond_ty,
            }
        } else {
            cond_ty
        };
        let saved = self.current_span;
        self.current_span = cond.span.or(saved);
        self.constrain(Ty::Bool, actual, format!("{keyword} condition"));
        self.current_span = saved;
    }

    pub(crate) fn constrain_with_hint(
        &mut self,
        expected: Ty,
        actual: Ty,
        context: impl Into<String>,
        fix_hint: Option<FixHint>,
    ) {
        let ctx = context.into();
        self.unify_infer(&expected, &actual);
        self.constraints.push(Constraint {
            expected, actual, context: ctx,
            span: self.current_span,
            fix_hint,
        });
    }

    pub fn set_source(&mut self, file: &str, text: &str) { self.source_file = Some(file.into()); self.source_text = Some(text.into()); }

    /// Drain pending TupleIndex deferrals to a fixed point. A deferral
    /// is registered when `obj.N` is inferred while `obj` is a fresh
    /// inference var — there's no Tuple to index into yet, so the
    /// result is bound to a fresh var and the resolution is parked.
    /// Once the union-find binds `obj_ty` to a concrete `Tuple`, we
    /// unify the parked result with the indexed element. We loop
    /// because a successful unify may unblock another deferral whose
    /// `obj_ty` was itself the parked result of an earlier one.
    pub(crate) fn resolve_deferred_tuple_indices(&mut self) {
        self.drain_deferred_tuple_indices();
        self.drain_deferred_field_accesses();
    }

    // Fixpoint-drain `self.deferred_tuple_indices`: retries each pending
    // `(obj_ty, index, result_ty)` until either the queue is empty or a full
    // pass makes no progress.
    fn drain_deferred_tuple_indices(&mut self) {
        loop {
            let pending = std::mem::take(&mut self.deferred_tuple_indices);
            if pending.is_empty() { break; }
            let mut still_pending = Vec::new();
            let mut progressed = false;
            for (obj_ty, index, result_ty) in pending {
                let resolved = resolve_ty(&obj_ty, &self.uf);
                match &resolved {
                    Ty::Tuple(elems) if index < elems.len() => {
                        self.unify_infer(&result_ty, &elems[index]);
                        progressed = true;
                    }
                    _ => still_pending.push((obj_ty, index, result_ty)),
                }
            }
            self.deferred_tuple_indices = still_pending;
            if !progressed { break; }
        }
    }

    // Drain deferred field accesses: `obj.field` where `obj` was an
    // unresolved inference var at inference time. Now that constraints
    // are solved, resolve the field type and unify.
    fn drain_deferred_field_accesses(&mut self) {
        loop {
            let pending = std::mem::take(&mut self.deferred_field_accesses);
            if pending.is_empty() { break; }
            let mut still_pending = Vec::new();
            let mut progressed = false;
            for (obj_ty, field, result_ty, span) in pending {
                let resolved = resolve_ty(&obj_ty, &self.uf);
                let field_ty = self.resolve_field_type(&resolved, field.as_str());
                if !matches!(field_ty, Ty::Unknown) {
                    self.unify_infer(&result_ty, &field_ty);
                    progressed = true;
                } else {
                    still_pending.push((obj_ty, field, result_ty, span));
                }
            }
            self.deferred_field_accesses = still_pending;
            if !progressed { break; }
        }
        // #847: leftovers whose object DID resolve to a closed record are
        // definitively missing fields — silently dropping them let the
        // Unknown flow to codegen (postcondition ICE / leaked rustc E0609).
        for (obj_ty, field, _result_ty, span) in std::mem::take(&mut self.deferred_field_accesses) {
            let resolved = resolve_ty(&obj_ty, &self.uf);
            let shape = self.env.resolve_named(&resolved);
            if let Ty::Record { fields } = &shape {
                let available = fields.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>().join(", ");
                let suggestion = almide_base::diagnostic::suggest(
                    field.as_str(), fields.iter().map(|(n, _)| n.as_str()));
                let hint = match &suggestion {
                    Some(close) => format!("Did you mean `{}`? Available fields: {}", close, available),
                    None => format!("Available fields: {}", available),
                };
                let mut diag = err(
                    format!("no field '{}' on {}", field, resolved.display()),
                    hint,
                    format!("field access .{}", field),
                ).with_code("E013");
                if let Some(s) = span {
                    diag.file = self.source_file.clone();
                    diag.line = Some(s.line);
                    diag.col = Some(s.col);
                }
                self.emit(diag);
            }
        }
    }

    // ── Main entry point ──

    /// The top-level `let` rules every checked program and every checked
    /// module share (E012 duplicates, E061 lambda-valued lets). Run once per
    /// source file: from `infer_program` for the entry, from `infer_module`
    /// for each imported module (#3396 — an importer used to skip them and
    /// died on an IR-verify ICE instead of reporting E061).
    pub(crate) fn check_top_let_shapes(&mut self, decls: &[ast::Decl]) {
        // E012 for DUPLICATE top-level lets: registration is idempotent by
        // design (it re-runs per driver leg), so the seed insert cannot
        // detect a second declaration — the last one silently won and the
        // native build died on rustc's duplicate definition (diagnostic
        // sweep 2026-08-18). One scan over the source decls, here, where a
        // program is seen exactly once.
        {
            let mut seen: std::collections::HashMap<almide_base::intern::Sym, Option<ast::Span>> =
                std::collections::HashMap::new();
            for decl in decls {
                if let ast::Decl::TopLet { name, span, .. } = decl {
                    if let Some(first) = seen.get(name) {
                        let mut d = err(
                            format!("duplicate top-level binding '{}'", name),
                            format!("'{}' is already declared at module scope — rename one, or merge the two initializers", name),
                            format!("let {}", name),
                        ).with_code("E012");
                        if let Some(sp) = span {
                            d.line = Some(sp.line);
                            d.col = Some(sp.col);
                        }
                        if let Some(fsp) = first {
                            d = d.with_secondary(fsp.line, Some(fsp.col), format!("'{}' first declared here", name));
                        }
                        self.diagnostics.push(d);
                    } else {
                        seen.insert(*name, *span);
                    }
                }
            }
        }
        // A top-level `let` bound to a LAMBDA is rejected with the fn spelling
        // as the fix (#1540): codegen placed the closure in a non-Sync
        // `Rc<dyn Fn>` static (rustc E0277) AND the binding was uncallable
        // (call position resolved E002) — accepted-but-unusable in every
        // spelling, so the honest answer is a check-time diagnostic. Inside a
        // fn/test body both uses work and stay untouched.
        for decl in decls {
            if let ast::Decl::TopLet { name, value, span, .. } = decl {
                if matches!(&value.kind, ast::ExprKind::Lambda { .. }) {
                    let mut d = err(
                        format!("top-level 'let {}' cannot be bound to a function value", name),
                        format!(
                            "a module-level closure has no home in the compiled output and the                              binding is not callable — declare it as a function instead:                              `fn {}(…) = …` (a `let`-bound lambda works inside a fn or test body)",
                            name
                        ),
                        format!("let {} = (…) => …", name),
                    ).with_code("E061");
                    if let Some(sp) = span {
                        d.line = Some(sp.line);
                        d.col = Some(sp.col);
                    }
                    self.diagnostics.push(d);
                }
            }
        }
    }

    /// Type-check a program whose environment was pre-populated by `canonicalize_program`.
    /// Skips import table building and declaration registration — inference only.
    pub fn infer_program(&mut self, program: &mut ast::Program) -> Vec<Diagnostic> {
        // #1311 front-end phase accounting (no-op unless `--timings`).
        let _phase = almide_base::profile::phase_scope(almide_base::profile::Phase::Check);
        self.check_top_let_shapes(&program.decls);
        // ADR-0006 D1 (#1108): record every fn DECLARED `-> T!` before
        // resolution erases the marker, so a named callback argument's
        // fallibility bit is known at HOF call sites.
        for decl in &program.decls {
            if let ast::Decl::Fn { name, return_type, .. } = decl {
                if matches!(return_type, ast::TypeExpr::Generic { name: g, .. } if g.as_str() == "!") {
                    self.fallible_marker_fns.insert(*name);
                }
            }
        }
        // #1108 Phase 2b-iii (D2, Cell 1): a fallible callback in a USER HOF's
        // bare `(A) -> B` slot routes the call to a GENERATED `__fallible__`
        // twin — same pre-inference name-swap discipline as the list HOFs'
        // hand-written twins, so everything downstream is the proven D3
        // explicit-slot path. Runs before any inference so the twins register
        // like ordinary decls.
        let n_twins =
            fallible_user_hof::normalize_fallible_user_hofs(program, &self.fallible_marker_fns);
        // The twins were appended AFTER `register_decls` ran (registration is
        // part of canonicalize, upstream of this checker entry) — register
        // their signatures through the same path so call resolution sees them
        // like any parsed decl.
        if n_twins > 0 {
            let start = program.decls.len() - n_twins;
            for decl in &program.decls[start..] {
                let ast::Decl::Fn {
                    name, effect, visibility, generics, params, return_type, span, ..
                } = decl
                else {
                    continue;
                };
                crate::canonicalize::registration::register_fn_sig(
                    &mut self.env,
                    &crate::canonicalize::registration::FnSigToRegister {
                        name: name.as_str(),
                        params,
                        return_type,
                        effect,
                        generics,
                        prefix: None,
                        span: span.as_ref(),
                        visibility: *visibility,
                        attrs: &[],
                    },
                );
            }
        }
        // `main` takes NO parameters (#789): the parameter form typechecked but no
        // codegen leg wires the argument — native emitted an uncallable driver
        // ("codegen produced invalid Rust — this is an Almide bug") and the v1 wasm
        // `_start` glue a structurally invalid module. Reject it HERE with the
        // documented convention (`env.args()`) instead of blaming the compiler
        // downstream.
        for decl in &program.decls {
            let ast::Decl::Fn { name, params, span, .. } = decl else { continue };
            if name.as_str() != "main" || params.is_empty() {
                continue;
            }
            let mut diag = err(
                "main() takes no parameters",
                "program arguments are read with `env.args()` inside the body \
                 (add `import env`): `effect fn main() { let args = env.args() ... }`",
                "fn main",
            )
            .with_code("E028");
            if let Some(s) = span {
                diag.file = self.source_file.clone();
                diag.line = Some(s.line);
                diag.col = Some(s.col);
            }
            self.diagnostics.push(diag);
        }
        // A PURE `main` returns Unit (#912 diagnostic-divergence lens, round 1):
        // the C/Go-style `fn main() -> Int` typechecked but the entry is emitted
        // verbatim — native produced `pub fn main() -> i64` (rustc E0277,
        // surfaced as "codegen produced invalid Rust"). An EFFECT main may
        // declare any Ok type: its wrapper unwraps the carrier and discards the
        // payload, which every leg supports (e008-fan-captures-mut pins it).
        // Same #789 discipline as the parameter rule above: reject at the seam
        // with the documented convention instead of blaming the compiler
        // downstream.
        for decl in &program.decls {
            let ast::Decl::Fn { name, effect, return_type, span, .. } = decl else { continue };
            if name.as_str() != "main" || effect.unwrap_or(false) {
                continue;
            }
            // The RESOLVED type, not the spelling (#2880): in a file that
            // declares `type Unit`, `-> Unit` names that record (§4.5).
            let ret = self.resolve_type_expr(return_type);
            if ret == Ty::Unit {
                continue;
            }
            let hint = match solving::declared_builtin_named(&ret) {
                Some(n) => solving::builtin_named_decl_hint(&n),
                None => "a program's result is its output, not a return value — print it, \
                         or set the exit code with `process.exit(n)` (import process). \
                         Declare the entry `fn main() -> Unit` (or `effect fn main() -> Unit`)"
                    .to_string(),
            };
            let mut diag = err("main() returns Unit", hint, "fn main")
            .with_code("E044");
            if let Some(s) = span {
                diag.file = self.source_file.clone();
                diag.line = Some(s.line);
                diag.col = Some(s.col);
            }
            self.diagnostics.push(diag);
        }
        // #785 for the ENTRY program itself: a generic-ctor top-let (`let
        // MAYBE = some(Cfg {…})`) seeds `Option[Unknown]`, and a same-file
        // reader consumes that seed DURING constraint collection — before the
        // post-solve flush below can upgrade it. Pre-solve the entry's
        // top-lets in the same isolated bracket the module refresh uses; the
        // real pass right after re-checks them and owns all reporting.
        self.refresh_top_lets(program, toplet_order::TopLetScope::Entry);
        self.validate_protocol_refs(program);
        self.validate_type_spellings(program);
        self.validate_alias_cycles(&program.decls);
        self.body_diag_start = self.diagnostics.len();
        self.reject_user_prim_import(&program.imports);
        let saved_top_effect_aliases = self.collect_top_effect_aliases(&program.decls);
        // #4878: the value-bound callees this program's bounded check reads.
        self.value_callees.clear();
        for decl in program.decls.iter_mut() { self.check_decl(decl); }
        self.env.top_effect_aliases = saved_top_effect_aliases;
        self.solve_constraints();
        self.resolve_deferred_tuple_indices();
        self.flush_pending_toplet_tys();
        resolve_type_map(&mut self.type_map, &self.uf);
        self.report_type_budget_hit(None);
        self.validate_after_solve(program);
        self.report_type_budget_hit(None);
        // Unused import warnings. Usage is judged SYNTACTICALLY first
        // (#1783): every `alias.x` spelling in the file — call targets,
        // record/variant constructors, type annotations, patterns — marks
        // its alias, so a self-module import used only through a type
        // or a `m.Box { .. }` literal is used; the call-site marks the
        // checker recorded along the way are the second source.
        let spelled = import_spellings(program);
        for head in &spelled.heads {
            if self.env.import_table.aliases.contains_key(head) {
                self.env.import_table.used.insert(*head);
            }
        }
        // A QUALIFIED protocol reference (`[R: ports.Repository[K, V]]`,
        // `type M: ports.Store`, #1589) spells its module's alias just as
        // `ports.Row` does in a type position — judged syntactically, so the
        // verdict does not depend on the protocol having resolved.
        for w in written_protocol_refs(program) {
            if let Some(m) = w.r.and_then(|r| r.module)
                && self.env.import_table.aliases.contains_key(&m)
            {
                self.env.import_table.used.insert(m);
            }
        }
        // Third source: a spelling that resolves WITHOUT an alias, so it
        // names no import head — matched through the declaring module's
        // canonical name against each import's canonical instead:
        //   - a BARE protocol name in a generic bound or a conformance list
        //     (`[S: Store]`, `type Mem: Store`), through the protocol's origin;
        //   - a BARE stdlib-owned type name in a type position or at a record
        //     head (`a: IpAddr`, `List[FileStat]`, `FileStat { .. }`), through
        //     `STDLIB_OWNED_TYPES` (#1853) — the type alone pulls the module's
        //     declaration into the IR, so the import is not unused;
        //   - a BARE constructor of a stdlib-owned variant (`V4`),
        //     through the constructor table to its type, then as above.
        // A name THIS file declares is the user's own (`type IpAddr` is
        // `self.IpAddr`, #1837), so its bare spelling marks nothing.
        let owned_origin = |ty: &Sym| -> Option<Sym> {
            if spelled.declared.contains(ty) { return None; }
            almide_lang::stdlib_info::stdlib_owned_type_owner(ty.as_str()).map(sym)
        };
        let ctor_origin = |ctor: &Sym| -> Option<Sym> {
            if spelled.declared.contains(ctor) { return None; }
            self.env.constructors.get(ctor)?.iter().find_map(|(ty, owner, _)| {
                let origin = almide_lang::stdlib_info::stdlib_owned_type_owner(ty.as_str())?;
                // Only the OWNING stdlib module's own case maps: a user
                // `type IpAddr` (#1837) registers its cases under the user
                // scope, and the stdlib's `V4` spelled beside that
                // shadow is still the stdlib's — judged by the case's owner,
                // not by the type name the shadow reuses.
                owner.is_some_and(|m| m.as_str() == origin).then(|| sym(origin))
            })
        };
        let bound_origins: std::collections::HashSet<Sym> = bare_protocol_refs(program).iter()
            .filter_map(|p| self.env.protocols.get(p).and_then(|d| d.origin))
            .chain(spelled.bare_types.iter().map(|(n, _)| n).filter_map(owned_origin))
            .chain(spelled.bare_ctors.iter().filter_map(ctor_origin))
            .collect();
        // The verdict needs a fully parsed file: recovery drops the text that
        // may have been the use, and the parse error is already the diagnosis.
        // It also needs the imported modules (#4589): checked without them, a
        // use through an import's alias is not recorded, and the resolution
        // failure is what `almide check` reports.
        let judge_unused = !program.parse_recovered && !self.imports_unresolved;
        for imp in program.imports.iter().filter(|_| judge_unused) {
            let (path, alias, names, span) = match imp {
                ast::Decl::Import { path, alias, names, span } => (path, alias, names, span),
                _ => continue,
            };
            let import_name = alias.as_ref().cloned()
                .unwrap_or_else(|| path.last().cloned().unwrap_or_default());
            // A self-module import is judged like any other (#1783): its
            // alias enters `used` on qualified calls AND type positions, so
            // an unreferenced `import self.x as h` warns with the same
            // removal fix.
            // A plain `import self` is used through the package's name (#5256).
            let scope_name = match (path.as_slice(), alias, self.env.import_table.self_root) {
                ([only], None, Some(root)) if only.as_str() == "self" => root,
                _ => sym(&import_name),
            };
            let used_via_bound = self.env.import_table.aliases.get(&scope_name)
                .is_some_and(|canon| bound_origins.contains(canon));
            // A selectively imported TYPE or CONSTRUCTOR is spelled bare
            // (`import self.t.{T, V}` then `-> T`, `V(1)`, #3384), and so is
            // a selectively imported FUNCTION (`import p.common.{items}` then
            // `items()`, #4318): that spelling is the import's use, and
            // deleting the line would strand it. Judged from the spelling,
            // not from the call-site mark — that mark records the module's
            // canonical path (`p.common`), which is not the name this verdict
            // keys on (`common`), so a package submodule's selective import
            // was judged unused however many of its names were called.
            let used_via_selective = names.as_ref().is_some_and(|ns| ns.iter().any(|n| {
                !spelled.declared.contains(n)
                    && (spelled.bare_ctors.contains(n)
                        || spelled.bare_values.contains(n)
                        || spelled.bare_types.iter().any(|(t, _)| t == n))
            }));
            if import_name.is_empty()
                || self.env.import_table.used.contains(&scope_name)
                || import_name.starts_with('_')
                || used_via_bound
                || used_via_selective
            { continue; }
            let line = span.as_ref().map(|s| s.line).unwrap_or(0);
            let mut diag = Diagnostic::warning(
                format!("unused import '{}'", import_name),
                format!("Remove the import or prefix with '_' to suppress: _{}", import_name),
                format!("import at line {}", line),
            ).with_code("E060");
            // Machine-applicable (#1486): NOTHING references the name, so
            // blanking the import line is a pure deletion — nothing is decided
            // for the author. (The duplicate-import sibling in import_table.rs
            // stays display-only: deleting a duplicate can strand references
            // to its alias, which needs a reference rewrite.)
            if let Some(s) = span {
                diag = diag.with_machine_fix(s.line, s.col, s.end_col, "");
                diag.line = Some(s.line);
                diag.col = Some(s.col);
                diag.end_col = Some(s.end_col);
            }
            self.diagnostics.push(diag);
        }
        self.check_reimpl_lint(program);
        std::mem::take(&mut self.diagnostics)
    }

    /// Advisory name/signature comparison for computational stdlib functions.
    /// Bodies are not compared, so E015 carries no replacement edit (#2113).
    pub(crate) fn check_reimpl_lint(&mut self, program: &ast::Program) {
        // A bundled module's own source declares the very fns the lint
        // compares against: `fn encode(b: Bytes) -> String` in base64.almd IS
        // `base64.encode`, not a reimplementation of it.
        if self.in_bundled_module { return; }
        for decl in &program.decls {
            let ast::Decl::Fn { name, params, return_type, span, .. } = decl else { continue };
            let user_name = name.as_str();
            if user_name.starts_with("__") { continue; }
            if user_name.contains('.') { continue; } // convention method like `Type.encode`
            let user_param_tys: Vec<Ty> = params.iter()
                .map(|p| self.resolve_type_expr(&p.ty))
                .collect();
            let user_ret = self.resolve_type_expr(return_type);
            if user_param_tys.iter().any(|t| matches!(t, Ty::Unknown)) { continue; }
            if matches!(user_ret, Ty::Unknown) { continue; }
            let Some((module, stdlib_fn)) = self.find_stdlib_reimpl(user_name, &user_param_tys, &user_ret)
                else { continue };
            let mut diag = Diagnostic::warning(
                format!("fn '{}' has the same signature as stdlib `{}.{}`", user_name, module, stdlib_fn),
                format!(
                    "Only the name and signature were compared; equivalent behaviour is not established. \
                     Review `{}.{}` before deciding whether it implements your intended operation.",
                    module, stdlib_fn
                ),
                format!("fn {}", user_name),
            ).with_code("E015");
            if let Some(s) = span {
                diag.file = self.source_file.clone();
                diag.line = Some(s.line);
                diag.col = Some(s.col);
                if s.end_col > s.col {
                    diag.end_col = Some(s.end_col);
                }
            }
            self.diagnostics.push(diag);
        }
    }

    /// Structural type-equality for reimpl-lint: `TypeVar` at the
    /// stdlib side matches any concrete Ty at the user side (a
    /// monomorphic `List[Int]` fn should match the generic
    /// `list.binary_search[T]`). Nested `Applied` compares
    /// element-wise, everything else is exact match.
    fn find_stdlib_reimpl(
        &self,
        user_name: &str,
        user_param_tys: &[Ty],
        user_ret: &Ty,
    ) -> Option<(&'static str, &'static str)> {
        // #2113: only exact names in computational modules are candidates.
        // Host/environment wrappers (including pure-looking args.option) must
        // never be suggested as replacements for a portable helper.
        for &module in almide_lang::stdlib_info::BUNDLED_MODULES {
            if !matches!(module, "list" | "int" | "float" | "math" | "bytes"
                | "string" | "map" | "set" | "option" | "result" | "value"
                | "base64" | "hex" | "hash" | "regex" | "json" | "matrix"
                | "path" | "html" | "url" | "zlib") { continue; }
            // The declaration index answers "does it declare this name" without
            // parsing the module (#4458); only a module that does is read.
            if !almide_lang::decl_index::fn_names(module).is_some_and(|fs| fs.contains(&user_name)) { continue; }
            for fn_name in crate::stdlib::module_functions_all(module) {
                if user_name != fn_name || fn_name.starts_with("__") { continue; }
                let Some(sig) = crate::stdlib::lookup_sig(module, fn_name) else { continue };
                if sig.is_effect || sig.params.len() != user_param_tys.len() { continue; }
                if !sigs_match_structurally(&sig.params, &sig.ret, user_param_tys, user_ret) {
                    continue;
                }
                return Some((module, fn_name));
            }
        }
        None
    }

}

/// The sized INT widths (the sized floats are matched separately, since their
/// canonical peer is `Float`, not `Int`).
fn is_sized_int(t: &Ty) -> bool {
    matches!(
        t,
        Ty::Int8 | Ty::Int16 | Ty::Int32 | Ty::Int64 | Ty::UInt8 | Ty::UInt16 | Ty::UInt32 | Ty::UInt64
    )
}

/// The sized widths that are NOT the canonical runtime type. `Int64` and
/// `Float64` are deliberately absent: they are `Int` / `Float` at runtime and
/// `compatible` bridges them in BOTH directions, so a join that mixes them can
/// neither lose a width nor emit a rustc mismatch — rejecting it would be a
/// false rejection. Everything here is reachable only through the one-way
/// literal coercion, which is what #880 makes conditional on being a literal.
pub(crate) fn is_narrow_sized(t: &Ty) -> bool {
    matches!(
        t,
        Ty::Int8 | Ty::Int16 | Ty::Int32
            | Ty::UInt8 | Ty::UInt16 | Ty::UInt32 | Ty::UInt64
            | Ty::Float32
    )
}

/// Whether `other` is the canonical type whose values coerce into `sized`
/// (`Int` / `Int64` for the integer widths, `Float` / `Float64` for `Float32`) —
/// the exact pairs `compatible_numeric_coerce` accepts one-way.
pub(crate) fn is_canonical_peer_of(sized: &Ty, other: &Ty) -> bool {
    match sized {
        Ty::Float32 => matches!(other, Ty::Float | Ty::Float64),
        s if is_narrow_sized(s) => matches!(other, Ty::Int | Ty::Int64),
        _ => false,
    }
}

/// Whether this expression is built ONLY from numeric literals — literals,
/// parentheses, negation, and arithmetic over them. Such an expression chose no
/// width of its own, so it adopts its context's; anything else is a value with a
/// width already, and mixing it with a different width is an error.
pub(crate) fn is_literal_numeric_ast(e: &ast::Expr) -> bool {
    match &e.kind {
        ast::ExprKind::Int { .. } | ast::ExprKind::Float { .. } => true,
        ast::ExprKind::Paren { expr } => is_literal_numeric_ast(expr),
        ast::ExprKind::Unary { op, operand } if op.as_str() == "-" => is_literal_numeric_ast(operand),
        ast::ExprKind::Binary { op, left, right } if matches!(op.as_str(), "+" | "-" | "*" | "/" | "%" | "^") => {
            is_literal_numeric_ast(left) && is_literal_numeric_ast(right)
        }
        _ => false,
    }
}

include!("post_solve_validation.rs");
include!("unknown_type_root.rs");
include!("qualified_type_head.rs");
include!("interp_string_form.rs");
include!("polymorphic_recursion.rs");
include!("generic_eq.rs");
include!("lint_error_surface.rs");
include!("bounded.rs");
include!("concurrent_reach_check.rs");
include!("regex_literal_check.rs");
include!("body_rules.rs");
include!("store_rules.rs");
include!("abort_site_check.rs");
include!("scoped.rs");
include!("scoped_walk.rs");
include!("scoped_shape.rs");
include!("module_inference.rs");
include!("generic_scope.rs");

/// What the file SPELLS that can mark an import used (#1783, #1853).
/// Purely syntactic, so it is deterministic under the spine's checker
/// clones and complete over every usage form the resolver knows.
#[derive(Default)]
struct ImportSpellings {
    /// Every import-alias head of a qualified spelling: the `h` of
    /// `h.open()`, `m.Box { .. }`, `g.Point` in any type position, `c.Red`
    /// in a pattern.
    heads: std::collections::HashSet<Sym>,
    /// Every BARE name in a type position or at a record head (`a: IpAddr`,
    /// `List[FileStat]`, `FileStat { .. }`). A stdlib module OWNS some of
    /// these (`STDLIB_OWNED_TYPES`), and spelling one uses that module's
    /// import (#1853). Each carries how it was spelled, which decides
    /// whether the resolver's builtin table answers it (#2839).
    bare_types: std::collections::HashSet<(Sym, TypeSpelling)>,
    /// Every BARE capitalised value or pattern spelling — a variant
    /// constructor's (`V4(..)`, `V4(..) => ..`). The E060 pass
    /// maps each to its declaring type through the constructor table.
    bare_ctors: std::collections::HashSet<Sym>,
    /// Every BARE lower-case value spelling — a call target or a function
    /// value (`items(..)`, `xs |> list.map(sep)`). A selective import's
    /// function is used by exactly this spelling (#4318); a local of the
    /// same name over-approximates, which only ever keeps an import.
    bare_values: std::collections::HashSet<Sym>,
    /// Every type name and variant case THIS file declares. A bare spelling
    /// of one is the file's own declaration — a user `type IpAddr` shadows
    /// the stdlib's, it never uses `import net` (#1837).
    declared: std::collections::HashSet<Sym>,
    /// Every QUALIFIED name in a type position (`v.View`, `List[m.Row]`),
    /// whole — the qualifier check (#3336) reads it.
    qualified_types: std::collections::HashSet<Sym>,
    /// Collect only `bare_types` (#3340): the visibility check reads nothing
    /// else, and skipping the value spellings spares a text lookup of every
    /// identifier in the file.
    types_only: bool,
}

impl ImportSpellings {
    /// `h.x` marks the alias `h`; a bare `X` is a type-position spelling.
    fn ty_name(&mut self, name: Sym, spelling: TypeSpelling) {
        match name.as_str().split_once('.') {
            Some((h, _)) => {
                self.heads.insert(sym(h));
                if spelling != TypeSpelling::RecordHead {
                    self.qualified_types.insert(name);
                }
            }
            None => { self.bare_types.insert((name, spelling)); }
        }
    }
    /// `c.Red` marks the alias `c`; a bare `Red` is a constructor spelling.
    /// Lower-case bare names are variables, which no constructor table
    /// holds — skipped so the set stays the constructor candidates.
    fn value_name(&mut self, name: Sym) {
        if self.types_only {
            return;
        }
        match name.as_str().split_once('.') {
            Some((h, _)) => { self.heads.insert(sym(h)); }
            None if name.as_str().starts_with(|c: char| c.is_ascii_uppercase()) => {
                self.bare_ctors.insert(name);
            }
            None => { self.bare_values.insert(name); }
        }
    }
}

fn import_spellings(program: &mut ast::Program) -> ImportSpellings {
    spellings(program, false)
}

/// The bare type spellings alone (`ImportSpellings::bare_types`), by the same
/// walk with the value spellings skipped (#3340).
fn bare_type_spellings(program: &mut ast::Program) -> std::collections::HashSet<(Sym, TypeSpelling)> {
    spellings(program, true).bare_types
}

fn spellings(program: &mut ast::Program, types_only: bool) -> ImportSpellings {
    fn walk_ty(te: &ast::TypeExpr, s: &mut ImportSpellings) {
        match te {
            ast::TypeExpr::Simple { name } => s.ty_name(*name, TypeSpelling::Bare),
            ast::TypeExpr::Generic { name, args } => {
                s.ty_name(*name, TypeSpelling::Applied(args.len()));
                for a in args { walk_ty(a, s); }
            }
            ast::TypeExpr::Record { fields } | ast::TypeExpr::OpenRecord { fields } => {
                for f in fields { walk_ty(&f.ty, s); }
            }
            ast::TypeExpr::Fn { params, ret, .. } => {
                for p in params { walk_ty(p, s); }
                walk_ty(ret, s);
            }
            ast::TypeExpr::Tuple { elements } | ast::TypeExpr::Union { members: elements } => {
                for e in elements { walk_ty(e, s); }
            }
            ast::TypeExpr::Variant { cases, .. } => {
                for c in cases {
                    match c {
                        ast::VariantCase::Tuple { fields, .. } => for t in fields { walk_ty(t, s); },
                        ast::VariantCase::Record { fields, .. } => for f in fields { walk_ty(&f.ty, s); },
                        ast::VariantCase::Unit { .. } => {}
                    }
                }
            }
            ast::TypeExpr::ConstLit { .. } => {}
        }
    }
    fn walk_pat(p: &ast::Pattern, s: &mut ImportSpellings) {
        match p {
            ast::Pattern::Constructor { name, args } => {
                s.value_name(*name);
                for a in args { walk_pat(a, s); }
            }
            ast::Pattern::RecordPattern { name, fields, .. } => {
                s.ty_name(*name, TypeSpelling::RecordHead);
                for f in fields { if let Some(fp) = &f.pattern { walk_pat(fp, s); } }
            }
            ast::Pattern::Tuple { elements } | ast::Pattern::List { elements, .. } => {
                for e in elements { walk_pat(e, s); }
            }
            ast::Pattern::Some { inner } | ast::Pattern::Ok { inner } | ast::Pattern::Err { inner } => {
                walk_pat(inner, s)
            }
            ast::Pattern::Or { alts } => for a in alts { walk_pat(a, s); },
            ast::Pattern::Wildcard | ast::Pattern::Ident { .. } | ast::Pattern::None
            | ast::Pattern::Literal { .. } => {}
            // `x @ c.Red` (#1461): the binder names nothing qualified; the
            // inner pattern may. Exhaustive on purpose — a new pattern form
            // must be walked here, or an alias used only inside it is a
            // false E060 the multi-file corpus would catch.
            ast::Pattern::As { inner, .. } => walk_pat(inner, s),
        }
    }
    fn walk_generics(gs: &Option<Vec<ast::GenericParam>>, s: &mut ImportSpellings) {
        for g in gs.iter().flatten() {
            if let Some(b) = &g.structural_bound { walk_ty(b, s); }
        }
    }
    fn walk_where(wc: &ast::TestWhere, s: &mut ImportSpellings) {
        match wc {
            ast::TestWhere::Override { path, .. } | ast::TestWhere::CallResponse { target: path, .. } => {
                if path.len() > 1 { s.heads.insert(path[0]); }
                if let ast::TestWhere::CallResponse { params, .. } = wc {
                    for p in params { walk_pat(p, s); }
                }
            }
            ast::TestWhere::Case { bindings, .. } => for b in bindings { walk_where(b, s); },
            ast::TestWhere::Bind { .. } => {}
        }
    }
    let mut s = ImportSpellings { types_only, ..ImportSpellings::default() };
    for decl in &program.decls {
        match decl {
            ast::Decl::Fn { params, return_type, generics, .. } => {
                walk_generics(generics, &mut s);
                for p in params { walk_ty(&p.ty, &mut s); }
                walk_ty(return_type, &mut s);
            }
            ast::Decl::TopLet { ty: Some(t), .. } => walk_ty(t, &mut s),
            ast::Decl::Type { name, ty, generics, .. } => {
                s.declared.insert(*name);
                if let ast::TypeExpr::Variant { cases, .. } = ty {
                    for c in cases {
                        let (ast::VariantCase::Unit { name } | ast::VariantCase::Tuple { name, .. }
                            | ast::VariantCase::Record { name, .. }) = c;
                        s.declared.insert(*name);
                    }
                }
                walk_generics(generics, &mut s);
                walk_ty(ty, &mut s);
            }
            ast::Decl::Protocol { generics, methods, .. } => {
                walk_generics(generics, &mut s);
                for m in methods {
                    for p in &m.params { walk_ty(&p.ty, &mut s); }
                    walk_ty(&m.return_type, &mut s);
                }
            }
            ast::Decl::Test { where_clauses: wcs, .. } | ast::Decl::TestWhereDef { clauses: wcs, .. } => {
                for wc in wcs { walk_where(wc, &mut s); }
            }
            ast::Decl::TopLet { ty: None, .. } | ast::Decl::Module { .. } | ast::Decl::Import { .. } => {}
        }
    }
    ast::visit_exprs_mut(program, &mut |e: &mut ast::Expr| {
        match &e.kind {
            ast::ExprKind::Ident { name } | ast::ExprKind::TypeName { name } => s.value_name(*name),
            ast::ExprKind::Record { name: Some(n), .. } => s.ty_name(*n, TypeSpelling::RecordHead),
            ast::ExprKind::Call { type_args: Some(tas), .. } => {
                for t in tas { walk_ty(t, &mut s); }
            }
            ast::ExprKind::TypeAscription { ty, .. } => walk_ty(ty, &mut s),
            ast::ExprKind::Lambda { params, .. } => {
                for p in params { if let Some(t) = &p.ty { walk_ty(t, &mut s); } }
            }
            ast::ExprKind::Block { stmts, .. } => {
                for st in stmts {
                    match st {
                        ast::Stmt::Let { ty: Some(t), .. } | ast::Stmt::Var { ty: Some(t), .. } => walk_ty(t, &mut s),
                        ast::Stmt::LetDestructure { pattern, .. } => walk_pat(pattern, &mut s),
                        _ => {}
                    }
                }
            }
            ast::ExprKind::Match { arms, .. } => {
                for arm in arms { walk_pat(&arm.pattern, &mut s); }
            }
            _ => {}
        }
    });
    s
}

/// Every protocol name spelled BARE in a bound or a conformance list
/// (#1783): `[S: Store]` on a fn, type or protocol, and `type Mem: Store`.
/// These resolve without a module alias, so `import_spellings`' heads cannot
/// see them; the E060 pass maps each through the protocol's origin instead.
fn bare_protocol_refs(program: &ast::Program) -> std::collections::HashSet<Sym> {
    fn take(gs: &Option<Vec<ast::GenericParam>>, refs: &mut std::collections::HashSet<Sym>) {
        for g in gs.iter().flatten() {
            for b in g.bounds.iter().flatten() { refs.insert(*b); }
        }
    }
    let mut refs = std::collections::HashSet::new();
    for decl in &program.decls {
        match decl {
            ast::Decl::Fn { generics, .. } | ast::Decl::Protocol { generics, .. } => take(generics, &mut refs),
            ast::Decl::Type { generics, deriving, .. } => {
                take(generics, &mut refs);
                for d in deriving.iter().flatten() { refs.insert(*d); }
            }
            _ => {}
        }
    }
    refs
}

/// Where a bare protocol reference goes in one file (#2715, #2839).
enum BareProtocolOrigin {
    /// Declared by this file (or the entry file), or built in and not
    /// redeclared.
    Here,
    /// Built in, redeclared only by a module this file does not import.
    Builtin,
    /// Declared by a module this file imports under `alias`.
    Imported { module: Sym, alias: Sym },
    /// Declared only by a module this file never imports: E029.
    OutOfScope(Sym),
}

/// One protocol reference as written in a bound or a conformance list
/// (#1589): the bare name, its qualifier / arguments, and where it was
/// written. `is_bound` is false for a `type X: P` conformance, whose argument
/// count `validate_protocol_impls` judges against the implementation.
struct WrittenProtocolRef<'a> {
    name: Sym,
    r: Option<&'a ast::ProtocolRef>,
    span: Option<ast::Span>,
    is_bound: bool,
    owner: String,
}

fn written_protocol_refs(program: &ast::Program) -> Vec<WrittenProtocolRef<'_>> {
    use crate::canonicalize::registration::SCALAR_TYPE_NAMES;
    fn take<'a>(gs: &'a Option<Vec<ast::GenericParam>>, owner: &str, out: &mut Vec<WrittenProtocolRef<'a>>) {
        for g in gs.iter().flatten() {
            let Some(bounds) = &g.bounds else { continue };
            if let [only] = bounds.as_slice() && SCALAR_TYPE_NAMES.contains(&only.as_str()) { continue; }
            for (i, b) in bounds.iter().enumerate() {
                out.push(WrittenProtocolRef {
                    name: *b, r: ast::protocol_ref_at(&g.bound_refs, i), span: g.bound_spans.get(i).copied(),
                    is_bound: true, owner: format!("bound '{}' of {}", g.name, owner),
                });
            }
        }
    }
    let mut out = Vec::new();
    for decl in &program.decls {
        match decl {
            ast::Decl::Fn { name, generics, .. } => take(generics, &format!("'{}'", name), &mut out),
            ast::Decl::Protocol { name, generics, .. } => take(generics, &format!("protocol '{}'", name), &mut out),
            ast::Decl::Type { name, generics, deriving, deriving_refs, deriving_spans, .. } => {
                take(generics, &format!("type '{}'", name), &mut out);
                for (i, d) in deriving.iter().flatten().enumerate() {
                    out.push(WrittenProtocolRef {
                        name: *d, r: ast::protocol_ref_at(deriving_refs, i), span: deriving_spans.get(i).copied(),
                        is_bound: false, owner: format!("type '{}'", name),
                    });
                }
            }
            _ => {}
        }
    }
    out
}

impl Checker {
    /// #1589: protocol references are qualified by module the way types are.
    ///   - `ports.Store` must name a module this file imports, and that
    ///     module must be the one declaring `Store`;
    ///   - a BARE reference to another module's protocol still resolves (it
    ///     always has — protocol names resolve globally) but is deprecated,
    ///     with the qualified spelling as a machine fix;
    ///   - a bound's type arguments match the protocol's parameter count;
    ///   - one type parameter bound by the same protocol twice is ambiguous.
    pub(crate) fn validate_protocol_refs(&mut self, program: &ast::Program) {
        let saved = self.current_span;
        let mut seen_per_owner: std::collections::HashMap<(String, Sym), usize> = std::collections::HashMap::new();
        for w in written_protocol_refs(program) {
            self.current_span = w.span;
            let Some(proto) = self.env.protocols.get(&w.name).cloned() else { continue };
            let here = self.current_module_prefix.as_deref().map(sym);
            match w.r.and_then(|r| r.module) {
                Some(m) => {
                    let canon = self.env.import_table.aliases.get(&m).copied();
                    if canon.is_some() { self.env.import_table.used.insert(m); }
                    if canon.is_none() || proto.origin != canon {
                        let declared_in = match proto.origin {
                            Some(o) if Some(o) == here => "this module".to_string(),
                            Some(o) => format!("module '{}'", o),
                            None => "the entry file (or it is built in)".to_string(),
                        };
                        let fix = match proto.origin.and_then(|o| self.alias_for_module(o)) {
                            Some(a) => format!("Write `{}.{}`", a, w.name),
                            None => format!("Write the bare name `{}`", w.name),
                        };
                        let msg = if canon.is_none() {
                            format!("'{}.{}': no module '{}' is imported in this file", m, w.name, m)
                        } else {
                            format!("protocol '{}' is not declared in module '{}' — it is declared in {}", w.name, m, declared_in)
                        };
                        self.emit(err(msg, format!("{} — a qualified protocol name names the module that declares it, as a qualified type does", fix), w.owner.clone()));
                    }
                }
                None => match self.locate_bare_protocol(w.name, proto.origin) {
                    BareProtocolOrigin::Here => {}
                    // A built-in protocol's name is in scope in every file:
                    // an unimported module that redeclares it does not take
                    // the bare spelling away (#2839).
                    BareProtocolOrigin::Builtin => continue,
                    // A protocol of a module this file never imports is out
                    // of scope, as a type is (#2715): the bare name resolved
                    // only because the protocol table is program-wide.
                    BareProtocolOrigin::OutOfScope(o) => {
                        let leaf = o.as_str().rsplit('.').next().unwrap_or(o.as_str()).to_string();
                        self.emit(err(
                            format!("protocol '{}' is not in scope here: it is declared in module '{}', which this file does not import", w.name, o),
                            format!("Import the module that declares it and write the qualified name, e.g. `{}.{}`", leaf, w.name),
                            w.owner.clone(),
                        ).with_code("E029"));
                        continue;
                    }
                    BareProtocolOrigin::Imported { module: o, alias: a } => {
                        let hint = format!("Write `{}.{}`: a protocol from another module is named with its module, the same way a type is (`{}.SomeType`). The bare name still resolves for now", a, w.name, a);
                        let mut diag = almide_base::diagnostic::Diagnostic::warning(
                            format!("protocol '{}' from module '{}' is referenced by its bare name", w.name, o),
                            hint,
                            w.owner.clone(),
                        );
                        if let Some(sp) = w.span {
                            let end = sp.col + w.name.as_str().chars().count();
                            diag = diag.with_machine_fix(sp.line, sp.col, end, format!("{}.{}", a, w.name));
                        }
                        self.emit(diag);
                    }
                },
            }
            let given = w.r.map_or(0, |r| r.args.len());
            if w.is_bound && given != proto.generics.len() {
                let ctx = format!("{} : {}", w.owner, w.name);
                self.emit(crate::canonicalize::registration::protocol_arg_count_err(&proto, given, &w.owner, &ctx));
            }
            if w.is_bound {
                let n = seen_per_owner.entry((w.owner.clone(), w.name)).or_insert(0);
                *n += 1;
                if *n == 2 {
                    self.emit(err(
                        format!("{} names protocol '{}' twice — which conformance a call uses would be ambiguous", w.owner, w.name),
                        format!("Bound the parameter by '{}' once. A type conforms to a protocol exactly once, so two different argument lists can never both hold", w.name),
                        w.owner.clone(),
                    ));
                }
            }
        }
        self.current_span = saved;
    }

    /// A bare type name the file spells must name a type the file can see:
    /// its own, one of a module it imports, or the stdlib's (#2715). A type
    /// only a module the file never imports declares used to resolve anyway —
    /// through the program-wide bare key (the last module to register that
    /// name) or the "unique owner" fallback — so the answer depended on which
    /// other modules were in the program, and adding a same-named type
    /// anywhere changed or broke a file that never mentioned it. Now it is
    /// E029 naming the module to import and the qualified spelling.
    /// `bare_types` is the file's `ImportSpellings::bare_types`.
    fn validate_bare_type_visibility(&mut self, program: &mut ast::Program, bare_types: std::collections::HashSet<(Sym, TypeSpelling)>) {
        use crate::canonicalize::resolve::{FileTypeScope, TypeNameOrigin};
        let own: std::collections::HashSet<Sym> = program.decls.iter()
            .filter_map(|d| match d { ast::Decl::Type { name, .. } => Some(*name), _ => None })
            .collect();
        // One walk of the whole file (in place, no copy) finds the bare type
        // names it spells; the per-declaration walk below, which only supplies
        // each error's span, runs only when one of them is actually out of
        // scope. A clean file costs one walk and one scan of the type table.
        // A record head the checker resolves as a variant case the file sees
        // (its own `| Leaf { .. }`) names that case, not a type, whatever a
        // module the file never imports declares under the name (#3176).
        let cur = self.current_module_prefix.clone();
        let names_a_case = |env: &crate::types::TypeEnv, n: Sym, sp: TypeSpelling|
            sp == TypeSpelling::RecordHead && env.lookup_ctor_in(&n, cur.as_deref()).is_some();
        let spelled: Vec<(Sym, TypeSpelling)> = bare_types
            .into_iter().filter(|(n, sp)| !names_a_case(&self.env, *n, *sp)).collect();
        let names: std::collections::HashSet<Sym> = spelled.iter().map(|(n, _)| *n).collect();
        let scope = FileTypeScope::new(&self.env, self.current_module_prefix.as_deref(), own, &names);
        // The one decision: the resolver's answer for each spelling. E029 is
        // `OutOfScope` and nothing else — a builtin, the file's own type, an
        // imported module's or the stdlib's never reaches it (#2839).
        if !spelled.iter().any(|(n, sp)| matches!(scope.locate(*n, *sp), TypeNameOrigin::OutOfScope(_))) {
            return;
        }
        let mut shell = program.clone();
        shell.decls.clear();
        let saved = self.current_span;
        let mut reported: std::collections::HashSet<Sym> = std::collections::HashSet::new();
        for decl in &program.decls {
            let (span, generics) = match decl {
                ast::Decl::Fn { span, generics, .. } | ast::Decl::Type { span, generics, .. }
                | ast::Decl::Protocol { span, generics, .. } => (*span, generics.clone()),
                ast::Decl::TopLet { span, .. } | ast::Decl::Test { span, .. }
                | ast::Decl::TestWhereDef { span, .. } => (*span, None),
                ast::Decl::Module { .. } | ast::Decl::Import { .. } => continue,
            };
            let letters: std::collections::HashSet<Sym> = generics.iter().flatten().map(|g| sym(&g.name)).collect();
            shell.decls = vec![decl.clone()];
            let mut here: Vec<(Sym, TypeSpelling)> = bare_type_spellings(&mut shell)
                .into_iter()
                .filter(|(n, sp)| !letters.contains(n) && !names_a_case(&self.env, *n, *sp))
                .collect();
            here.sort_by(|a, b| a.0.as_str().cmp(b.0.as_str()).then(a.1.cmp(&b.1)));
            for (name, spelling) in here {
                let TypeNameOrigin::OutOfScope(mods) = scope.locate(name, spelling) else { continue };
                if !reported.insert(name) {
                    continue;
                }
                let spellings = mods.iter()
                    .map(|m| format!("`{}.{}`", m.as_str().rsplit('.').next().unwrap_or(m.as_str()), name))
                    .collect::<Vec<_>>().join(" or ");
                let modules = mods.iter().map(|m| format!("'{}'", m)).collect::<Vec<_>>().join(" and ");
                self.current_span = span;
                self.emit(err(
                    format!("type '{}' is not in scope here: it is declared in {} {}, which this file does not import", name, if mods.len() == 1 { "module" } else { "modules" }, modules),
                    format!("Import the module that declares it and write the qualified name, e.g. {}. A type is visible from the file that declares it and from the files that import that file, never through another import", spellings),
                    format!("type {}", name),
                ).with_code("E029"));
            }
        }
        self.current_span = saved;
    }

    /// Where a BARE protocol reference goes in this file, given the origin
    /// of the protocol the program-wide table holds under that name — the
    /// one decision the protocol checks read (#2715, #2839).
    fn locate_bare_protocol(&self, name: Sym, origin: Option<Sym>) -> BareProtocolOrigin {
        let here = self.current_module_prefix.as_deref().map(sym);
        let Some(o) = origin.filter(|o| Some(*o) != here) else { return BareProtocolOrigin::Here };
        match self.alias_for_module(o) {
            Some(alias) => BareProtocolOrigin::Imported { module: o, alias },
            None if crate::canonicalize::protocols::builtin_protocol(name.as_str()).is_some() => BareProtocolOrigin::Builtin,
            None => BareProtocolOrigin::OutOfScope(o),
        }
    }

    /// The alias this file imports canonical module `m` under, if any.
    fn alias_for_module(&self, m: Sym) -> Option<Sym> {
        let mut hits: Vec<Sym> = self.env.import_table.aliases.iter()
            .filter(|(_, c)| **c == m).map(|(a, _)| *a).collect();
        hits.sort_by_key(|a| a.as_str().to_string());
        hits.into_iter().next()
    }
}
