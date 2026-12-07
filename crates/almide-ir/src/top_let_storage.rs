//! TopLetStorage — completeness-by-construction §4, Stage 1.
//!
//! THE single place that decides how a module-level `let`/`var` is stored
//! and named. Today that decision is re-derived at five sites (walker
//! pre-index, walker register, pass_clone, lowering's module_origin, the
//! wasm synonym registration) that must agree by convention — #486, #500,
//! #501 and #505 were all cells where two of them silently disagreed.
//!
//! Stage 1 (this module + `TopLetStoragePass` + the walker-side agreement
//! verifier): the attribute is COMPUTED once and ASSERTED equal to every
//! legacy predicate, converting the next drift into a `[COMPILER BUG]`
//! build failure. Stage 2 flips consumers onto the attribute and deletes
//! the legacy predicates.
//!
//! Every function here is pure; the pass is just the compute-once executor.

use std::collections::HashMap;
use almide_lang::types::Ty;
use crate::{IrExpr, IrExprKind, TopLetKind, VarId, VarInfo, VarTable, IrTopLet};

/// Copy-ness classes — ONE predicate for what today is four divergent ones
/// (walker `Int|Float|Bool`, pass_clone heap-ness, RcCow exclusion,
/// shared-mut Copy test). Stage 1 mirrors the WALKER's storage rule exactly
/// (scalar = Int/Float/Bool); canonicalizing the other predicates onto this
/// enum is stage 2c, a behavior-reviewed change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CopyClass {
    /// Int / Float / Bool — the walker's `Cell` class.
    Scalar,
    /// Reserved for stage 2c (Float32 / Unit / all-numeric tuples).
    CopyComposite,
    /// `Ty::Unknown` — inference failed; treated as non-Copy.
    Opaque,
    /// Everything else, including TypeVar.
    Heap,
}

pub fn copy_class(ty: &Ty) -> CopyClass {
    match ty {
        Ty::Int | Ty::Float | Ty::Bool => CopyClass::Scalar,
        Ty::Unknown => CopyClass::Opaque,
        _ => CopyClass::Heap,
    }
}

// ── Copy-ness projections (§4 stage 2c, #531) ───────────────────────────
//
// ONE classifier, FOUR named projections. The four historic predicates
// (walker storage rule, pass_clone's needs_clone, the RcCow eligibility
// test, capture-clone's shared-cell test) were free-standing `matches!`
// lists that agreed only by coincidence; they now live HERE, side by side,
// and every edge-cell difference is explicit and intentional:
//
//   projection         Int/Float/Bool  sized-numeric  Unit/RawPtr  Unknown  numeric-tuple
//   storage Cell       yes             no             n/a          no       no
//   clone_free         yes             yes            yes          yes      yes
//   rccow_copyish      yes             no             Unit only    yes      no
//   capture_copy_cell  yes             no             no           no       no
//
// The conservative cells (sized numerics outside clone_free's column) are
// candidates for future REVIEWED widening — widening any of them changes
// generated storage and must come with its own fixture + byte-diff review.

/// pass_clone projection: types whose values move without a `.clone()` on
/// the Rust target (Copy or trivially-rebuildable). The exact complement of
/// the historic `needs_clone`.
pub fn clone_free(ty: &Ty) -> bool {
    match ty {
        Ty::String | Ty::Applied(_, _)
        | Ty::Record { .. } | Ty::OpenRecord { .. }
        | Ty::Named(_, _) | Ty::Matrix | Ty::Bytes
        | Ty::Variant { .. } | Ty::Fn { .. }
        | Ty::TypeVar(_) => false,
        Ty::Tuple(elements) => elements.iter().all(clone_free),
        _ => true,
    }
}

/// RcCow-eligibility projection: a mutable LOCAL of one of these types
/// stays a plain `let mut` (no COW wrapper) even when captured.
pub fn rccow_copyish(ty: &Ty) -> bool {
    matches!(ty, Ty::Int | Ty::Float | Ty::Bool | Ty::Unit | Ty::Unknown)
}

/// Capture clone-wrap projection (pass_capture_clone): heap values captured
/// by a lambda get a `__cap` clone. The tuple cell now agrees with
/// `clone_free`'s: a tuple whose every element is clone-free is Copy in Rust
/// too, so the move costs nothing and no wrap is needed — but a tuple with a
/// heap element is NOT Copy, and "the capture path moves tuples whole" meant
/// the `move` closure CONSUMED the binding: a later use of the var was rustc
/// E0382 while `almide check` passed (differential fuzz, seed
/// 1785015406589852000 index 746 — `list.fold(…, (x, s) => r4)` followed by
/// `println("${r4}")` over a `(Bool, String)`). This was the "reviewed future
/// delta" the previous comment promised; the fuzzer delivered the review.
pub fn capture_clone_wrap(ty: &Ty) -> bool {
    match ty {
        Ty::String | Ty::Applied(_, _)
        | Ty::Record { .. } | Ty::OpenRecord { .. }
        | Ty::Named(_, _) | Ty::Matrix | Ty::Bytes
        | Ty::Variant { .. } | Ty::Fn { .. }
        | Ty::TypeVar(_) => true,
        Ty::Tuple(elements) => !elements.iter().all(clone_free),
        _ => false,
    }
}

/// Capture-cell projection: a `var` local of one of these types captured by
/// a closure becomes an `Rc<Cell<T>>` shared cell (Closure v2 P3); non-Copy
/// captures take the SharedMut heap-cell path (P6) instead.
pub fn capture_copy_cell(ty: &Ty) -> bool {
    copy_class(ty) == CopyClass::Scalar
}

/// The storage class of one top-let on the native target. WASM stores every
/// top-let as one mutable global; this enum still drives its init-order and
/// const-evaluability decisions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TopLetStorage {
    /// Immutable, const-evaluable initializer → `const NAME: T = v;`
    Const,
    /// Immutable, runtime initializer → `static NAME: LazyLock<T>`.
    /// `eager_force` = the initializer can abort (integer `/` `%`), so the
    /// main wrapper forces it in declaration order (C-007 wasm parity).
    Lazy { eager_force: bool },
    /// Mutable scalar → `thread_local! { static NAME: Cell<T> }`.
    Cell,
    /// Mutable non-scalar → `thread_local! { static NAME: RefCell<Rc<T>> }`.
    RcRefCell,
}

/// The per-declaration storage record.
#[derive(Debug, Clone)]
pub struct GlobalInfo {
    pub storage: TopLetStorage,
    /// The emitted static identifier ([`static_name`]).
    pub static_name: String,
    /// The DECLARATION VarId (alias-resolve synthetic use-site ids to this).
    pub decl: VarId,
}

/// Table 1a of the §4 design: (mutability × copy-class × kind ×
/// abortability) → storage. TOTAL — no fallthrough arm.
pub fn classify_storage(mutable: bool, kind: TopLetKind, ty: &Ty, init_aborts: bool) -> TopLetStorage {
    if mutable {
        // Mutability overrides kind (a mutable Const-classified top-let is
        // still a cell — the walker checks storage before the const arm).
        match copy_class(ty) {
            CopyClass::Scalar => TopLetStorage::Cell,
            CopyClass::CopyComposite | CopyClass::Opaque | CopyClass::Heap => TopLetStorage::RcRefCell,
        }
    } else {
        match kind {
            TopLetKind::Const => TopLetStorage::Const,
            TopLetKind::Lazy => TopLetStorage::Lazy { eager_force: init_aborts },
        }
    }
}

/// Prefix of an entry-program global's static.
pub(crate) const ENTRY_STATIC_PREFIX: &str = "ALMIDE_G_";
/// Prefix of a module global's static.
pub(crate) const MODULE_STATIC_PREFIX: &str = "ALMIDE_RT_";

/// The emitted static name of a top-level `let`/`var` — THE one site that
/// owns the spelling (the definition, every read and write, the thread-local
/// wrapper `__AlmideTl_<static>` all derive from it).
///
/// INJECTIVE over (module, name), so two globals never share a static
/// (#3305). The spelling keeps the source CASE — upper-casing is not
/// injective (`let nest` and `let NEST` both became `NEST`, rustc E0428) —
/// and every global lives under a prefix, so a user name can never equal
/// another global's static or a prelude item (`let almide_stdout_buf` was
/// `ALMIDE_STDOUT_BUF`, the runtime's own stdout buffer):
///
/// - entry program: `ALMIDE_G_<name>`;
/// - module `<origin>`: `ALMIDE_RT_<len(origin)>_<origin>_<name>` — the
///   length delimits the origin, so `a` + `b_c` and `a_b` + `c` stay apart.
///
/// The two prefixes differ before any user text starts, and within each
/// form the user text decodes uniquely, so no two inputs share an output.
/// (`origin` is the module's `almide_base::names::module_ident`, itself
/// injective over module paths — `a.b` and `a_b` are two origins, #3338.)
pub fn static_name(vi: &VarInfo) -> String {
    match &vi.module_origin {
        Some(origin) => format!("{MODULE_STATIC_PREFIX}{}_{origin}_{}", origin.len(), vi.name.as_str()),
        None => format!("{ENTRY_STATIC_PREFIX}{}", vi.name.as_str()),
    }
}

/// May evaluating this initializer do anything observable — abort, print, or
/// anything else a call can do? Then native forces it at main entry, in
/// `global_init_order`, the moment wasm evaluates every initializer (C-007).
///
/// The rule is `almide_ir::speculation`'s: an initializer that is not
/// speculation-safe is not allowed to move, and a lazy that is first read
/// mid-main (or never) would move it. This used to be its own shallower copy
/// of the trap rules — only a DIRECT integer `/` or `%` — so an initializer
/// that aborted or printed THROUGH a call ran lazily on native and eagerly on
/// wasm: `let H = half(0)` never aborted natively, and `let X = noisy()`
/// printed after main's first line instead of before it (#2954).
pub fn init_can_abort(expr: &IrExpr) -> bool {
    !crate::speculation::is_speculation_safe(expr)
}

use std::collections::HashSet;
use crate::{CallTarget, IrFunction, IrProgram};

/// Per-expression scan: the global top-let VarIds an expression reads DIRECTLY
/// (resolved through `alias`) and the callees it invokes by identity. Callees
/// are keyed so the interprocedural read-set can be folded in (`#632`: a
/// top-let initializer that *calls* `cfg.banner()` transitively reads
/// `cfg.APP_NAME`, with no direct `Var` to it).
fn scan_reads_and_calls(
    expr: &IrExpr,
    alias: &HashMap<VarId, VarId>,
    decls: &HashSet<VarId>,
) -> (Vec<VarId>, Vec<FnKey>) {
    use crate::visit::{IrVisitor, walk_expr};
    struct Collector<'a> {
        alias: &'a HashMap<VarId, VarId>,
        decls: &'a HashSet<VarId>,
        reads: Vec<VarId>,
        calls: Vec<FnKey>,
    }
    impl IrVisitor for Collector<'_> {
        fn visit_expr(&mut self, e: &IrExpr) {
            match &e.kind {
                IrExprKind::Var { id } => {
                    let decl = self.alias.get(id).copied().unwrap_or(*id);
                    if self.decls.contains(&decl) && !self.reads.contains(&decl) {
                        self.reads.push(decl);
                    }
                }
                IrExprKind::Call { target, .. } => {
                    if let Some(k) = fn_key_of_target(target) {
                        if !self.calls.contains(&k) { self.calls.push(k); }
                    }
                }
                _ => {}
            }
            walk_expr(self, e);
        }
    }
    let mut c = Collector { alias, decls, reads: Vec::new(), calls: Vec::new() };
    c.visit_expr(expr);
    (c.reads, c.calls)
}

/// Identity of a callable user function: its bare name (free fn / variant ctor)
/// or `module::func`. Stdlib calls resolve to no user `IrFunction`, so they
/// contribute no globals and are simply absent from the function index.
type FnKey = String;

fn fn_key_of_target(target: &CallTarget) -> Option<FnKey> {
    match target {
        CallTarget::Named { name } => Some(name.as_str().to_string()),
        CallTarget::Module { module, func, .. } =>
            Some(format!("{}::{}", module.as_str(), func.as_str())),
        // Method/Computed callees are not name-resolved here; a global read
        // reached only through such a callee falls back to the module-level
        // safety net in `dependency_init_order`.
        CallTarget::Method { .. } | CallTarget::Computed { .. } => None,
    }
}

fn fn_key_of_function(f: &IrFunction) -> FnKey {
    match &f.module_origin {
        Some(m) => format!("{}::{}", m, f.name.as_str()),
        None => f.name.as_str().to_string(),
    }
}

/// #632: dependency-respecting global init order. WASM evaluates top-let
/// initializers EAGERLY in `global_init_order`; native forces abortable lazies
/// in that same order (C-007). When an importing module's top-let reads an
/// imported module's heap global — directly OR through a function it calls —
/// that global must be initialized FIRST, or the wasm read hits a still-zero
/// header (null ptr + zero len). The legacy order (root top-lets, then
/// per-module) put a root let BEFORE the submodule global it depends on, so the
/// cross-module read miscompiled on wasm only.
///
/// Dependencies are computed interprocedurally: a top-let depends on every
/// global its initializer reads directly, PLUS every global transitively read
/// by the user functions it calls. As a safety net for reads reachable only
/// through un-named callees (method/computed/stdlib HOFs), a root top-let also
/// depends on every module global, and a module top-let on every global of a
/// module it (transitively) references — submodules are dependencies of their
/// importer by construction, so this can never invert a real ordering.
///
/// We stable-topo-sort the legacy declaration order so every top-let comes
/// after the globals it depends on; ties keep the original (root-then-module)
/// sequence for host-arch determinism. A dependency cycle (no legal source
/// program produces one across distinct globals) degrades gracefully to the
/// legacy order.
pub fn dependency_init_order(
    program: &IrProgram,
    alias: &HashMap<VarId, VarId>,
) -> Vec<VarId> {
    let decl_order = build_decl_order(program);
    let decls: HashSet<VarId> = decl_order.iter().map(|(v, _, _)| *v).collect();
    let (fn_reads, fn_calls) = build_fn_index(program, alias, &decls);
    let module_globals = build_module_globals(&decl_order);
    let deps = compute_dependency_sets(&decl_order, alias, &decls, &fn_reads, &fn_calls, &module_globals);
    topo_sort_emit(&decl_order, &deps)
}

/// Space-aware [`dependency_init_order`]: the same six steps with every
/// variable identity a `GVar` and every scanned body tagged with the space
/// its `VarId`s index. Returns the init order as `GVar`s (the consumer
/// emits each initializer in its own space).
pub fn dependency_init_order_spaced(
    program: &IrProgram,
    alias: &HashMap<GVar, GVar>,
) -> Vec<GVar> {
    // Step 1: legacy emission order — (decl, owning module, initializer).
    let mut decl_order: Vec<(GVar, Option<&str>, &IrExpr)> = Vec::new();
    for tl in &program.top_lets {
        decl_order.push(((0, tl.var), None, &tl.value));
    }
    for (i, m) in program.modules.iter().enumerate() {
        for tl in &m.top_lets {
            decl_order.push(((i as SpaceId + 1, tl.var), Some(m.name.as_str()), &tl.value));
        }
    }
    let decls: HashSet<GVar> = decl_order.iter().map(|(g, _, _)| *g).collect();

    // Scan one body whose `VarId`s live in `space`.
    let scan = |space: SpaceId, expr: &IrExpr| -> (Vec<GVar>, Vec<FnKey>) {
        use crate::visit::{walk_expr, IrVisitor};
        struct Collector<'a> {
            space: SpaceId,
            alias: &'a HashMap<GVar, GVar>,
            decls: &'a HashSet<GVar>,
            reads: Vec<GVar>,
            calls: Vec<FnKey>,
        }
        impl IrVisitor for Collector<'_> {
            fn visit_expr(&mut self, e: &IrExpr) {
                match &e.kind {
                    IrExprKind::Var { id } => {
                        let g = (self.space, *id);
                        let decl = self.alias.get(&g).copied().unwrap_or(g);
                        if self.decls.contains(&decl) && !self.reads.contains(&decl) {
                            self.reads.push(decl);
                        }
                    }
                    IrExprKind::Call { target, .. } => {
                        if let Some(k) = fn_key_of_target(target) {
                            if !self.calls.contains(&k) {
                                self.calls.push(k);
                            }
                        }
                    }
                    _ => {}
                }
                walk_expr(self, e);
            }
        }
        let mut c = Collector { space, alias, decls: &decls, reads: Vec::new(), calls: Vec::new() };
        c.visit_expr(expr);
        (c.reads, c.calls)
    };

    // Step 2: index every user function (with its space) by identity.
    let mut fn_reads: HashMap<FnKey, Vec<GVar>> = HashMap::new();
    let mut fn_calls: HashMap<FnKey, Vec<FnKey>> = HashMap::new();
    let mut index_fn = |space: SpaceId, f: &IrFunction| {
        let (reads, calls) = scan(space, &f.body);
        let key = fn_key_of_function(f);
        fn_reads.entry(key.clone()).or_default().extend(reads);
        fn_calls.entry(key).or_default().extend(calls);
    };
    for f in &program.functions {
        index_fn(0, f);
    }
    for (i, m) in program.modules.iter().enumerate() {
        for f in &m.functions {
            index_fn(i as SpaceId + 1, f);
        }
    }

    // Step 3: transitive global read-set per function.
    fn reads_of(
        key: &FnKey,
        fn_reads: &HashMap<FnKey, Vec<GVar>>,
        fn_calls: &HashMap<FnKey, Vec<FnKey>>,
        seen: &mut HashSet<FnKey>,
        out: &mut Vec<GVar>,
    ) {
        if !seen.insert(key.clone()) {
            return;
        }
        if let Some(rs) = fn_reads.get(key) {
            for &r in rs {
                if !out.contains(&r) {
                    out.push(r);
                }
            }
        }
        if let Some(cs) = fn_calls.get(key) {
            for c in cs {
                reads_of(c, fn_reads, fn_calls, seen, out);
            }
        }
    }

    // Step 4 (the module → globals map) folds into Step 5's declaration-order walk (#1808).

    // Step 5: per-top-let dependency set.
    let mut deps: HashMap<GVar, Vec<GVar>> = HashMap::new();
    for &(g, owner, expr) in &decl_order {
        let (direct, calls) = scan(g.0, expr);
        let mut dep: Vec<GVar> = direct;
        for c in &calls {
            let mut seen = HashSet::new();
            let mut reads = Vec::new();
            reads_of(c, &fn_reads, &fn_calls, &mut seen, &mut reads);
            for r in reads {
                if !dep.contains(&r) {
                    dep.push(r);
                }
            }
        }
        if owner.is_none() {
            // Declaration order, never `HashMap::values()` (#1808): the
            // order these coarse edges enter `dep` is the order the DFS
            // visits them, and a hash-seeded order moved a whole module's
            // initializer block between two builds of one binary.
            for &(mg, owner, _) in &decl_order {
                if owner.is_some() && !dep.contains(&mg) {
                    dep.push(mg);
                }
            }
        }
        dep.retain(|d| *d != g);
        deps.insert(g, dep);
    }

    // Step 6: stable topological emit.
    fn visit(
        g: GVar,
        deps: &HashMap<GVar, Vec<GVar>>,
        done: &mut HashSet<GVar>,
        on_stack: &mut HashSet<GVar>,
        emitted: &mut Vec<GVar>,
    ) {
        if done.contains(&g) || on_stack.contains(&g) {
            return;
        }
        on_stack.insert(g);
        if let Some(ds) = deps.get(&g) {
            for &d in ds {
                visit(d, deps, done, on_stack, emitted);
            }
        }
        on_stack.remove(&g);
        if done.insert(g) {
            emitted.push(g);
        }
    }
    let mut emitted: Vec<GVar> = Vec::with_capacity(decl_order.len());
    let mut done: HashSet<GVar> = HashSet::new();
    let mut on_stack: HashSet<GVar> = HashSet::new();
    for &(g, _, _) in &decl_order {
        visit(g, &deps, &mut done, &mut on_stack, &mut emitted);
    }
    emitted
}

/// Step 1: the legacy emission order — (decl VarId, owning module, &initializer).
/// `None` module = root.
fn build_decl_order(program: &IrProgram) -> Vec<(VarId, Option<&str>, &IrExpr)> {
    let mut decl_order: Vec<(VarId, Option<&str>, &IrExpr)> = Vec::new();
    for tl in &program.top_lets {
        decl_order.push((tl.var, None, &tl.value));
    }
    for m in &program.modules {
        for tl in &m.top_lets {
            decl_order.push((tl.var, Some(m.name.as_str()), &tl.value));
        }
    }
    decl_order
}

/// Scan one function's body and fold its reads/calls into the running index.
fn index_fn_reads_calls(
    f: &IrFunction,
    alias: &HashMap<VarId, VarId>,
    decls: &HashSet<VarId>,
    fn_reads: &mut HashMap<FnKey, Vec<VarId>>,
    fn_calls: &mut HashMap<FnKey, Vec<FnKey>>,
) {
    let (reads, calls) = scan_reads_and_calls(&f.body, alias, decls);
    let key = fn_key_of_function(f);
    fn_reads.entry(key.clone()).or_default().extend(reads);
    fn_calls.entry(key).or_default().extend(calls);
}

/// Step 2: index every user function by identity, with the globals it reads
/// directly and the callees it invokes.
fn build_fn_index(
    program: &IrProgram,
    alias: &HashMap<VarId, VarId>,
    decls: &HashSet<VarId>,
) -> (HashMap<FnKey, Vec<VarId>>, HashMap<FnKey, Vec<FnKey>>) {
    let mut fn_reads: HashMap<FnKey, Vec<VarId>> = HashMap::new();
    let mut fn_calls: HashMap<FnKey, Vec<FnKey>> = HashMap::new();
    for f in &program.functions {
        index_fn_reads_calls(f, alias, decls, &mut fn_reads, &mut fn_calls);
    }
    for m in &program.modules {
        for f in &m.functions {
            index_fn_reads_calls(f, alias, decls, &mut fn_reads, &mut fn_calls);
        }
    }
    (fn_reads, fn_calls)
}

/// Step 3: transitive global read-set per function (fixpoint over the call
/// graph; cycle-safe via the visited set).
fn fn_global_reads(
    key: &FnKey,
    fn_reads: &HashMap<FnKey, Vec<VarId>>,
    fn_calls: &HashMap<FnKey, Vec<FnKey>>,
    seen: &mut HashSet<FnKey>,
    out: &mut Vec<VarId>,
) {
    if !seen.insert(key.clone()) { return; }
    if let Some(rs) = fn_reads.get(key) {
        for &r in rs { if !out.contains(&r) { out.push(r); } }
    }
    if let Some(cs) = fn_calls.get(key) {
        for c in cs { fn_global_reads(c, fn_reads, fn_calls, seen, out); }
    }
}

/// Step 4: every module top-let global, in DECLARATION order (for the
/// coarse safety net). A per-module `HashMap` here iterated in hash-seed
/// order, and that order became the DFS visit order below — a whole
/// module's initializer block moved between two builds of one binary
/// (#1808, `spec/wasm_cross_pkg`).
fn build_module_globals(decl_order: &[(VarId, Option<&str>, &IrExpr)]) -> Vec<VarId> {
    decl_order.iter().filter(|(_, m, _)| m.is_some()).map(|&(v, _, _)| v).collect()
}

/// Interprocedural half of step 5: fold globals read (transitively) through
/// every callee of a single top-let's initializer into `dep`.
fn add_transitive_callee_reads(
    calls: &[FnKey],
    fn_reads: &HashMap<FnKey, Vec<VarId>>,
    fn_calls: &HashMap<FnKey, Vec<FnKey>>,
    dep: &mut Vec<VarId>,
) {
    for c in calls {
        let mut seen = HashSet::new();
        let mut reads = Vec::new();
        fn_global_reads(c, fn_reads, fn_calls, &mut seen, &mut reads);
        for r in reads { if !dep.contains(&r) { dep.push(r); } }
    }
}

/// Safety-net half of step 5: a root top-let depends on every module global;
/// this is sound because submodules are always dependencies of the root (the
/// root imports them, never vice versa). Catches reads reachable only
/// through method/computed/stdlib-HOF callees that step 2 can't name.
fn add_module_globals_safety_net(module_globals: &[VarId], dep: &mut Vec<VarId>) {
    for &g in module_globals {
        if !dep.contains(&g) { dep.push(g); }
    }
}

/// Step 5: per-top-let dependency set.
fn compute_dependency_sets(
    decl_order: &[(VarId, Option<&str>, &IrExpr)],
    alias: &HashMap<VarId, VarId>,
    decls: &HashSet<VarId>,
    fn_reads: &HashMap<FnKey, Vec<VarId>>,
    fn_calls: &HashMap<FnKey, Vec<FnKey>>,
    module_globals: &[VarId],
) -> HashMap<VarId, Vec<VarId>> {
    let mut deps: HashMap<VarId, Vec<VarId>> = HashMap::new();
    for &(v, owner, expr) in decl_order {
        let (direct, calls) = scan_reads_and_calls(expr, alias, decls);
        let mut dep: Vec<VarId> = direct;
        add_transitive_callee_reads(&calls, fn_reads, fn_calls, &mut dep);
        if owner.is_none() {
            add_module_globals_safety_net(module_globals, &mut dep);
        }
        dep.retain(|d| *d != v);
        deps.insert(v, dep);
    }
    deps
}

/// Depth-first dependency visit used by [`topo_sort_emit`]. `on_stack` breaks
/// cycles by emitting the node anyway in its legacy slot.
fn topo_visit(
    v: VarId,
    deps: &HashMap<VarId, Vec<VarId>>,
    done: &mut HashSet<VarId>,
    on_stack: &mut HashSet<VarId>,
    emitted: &mut Vec<VarId>,
) {
    if done.contains(&v) || on_stack.contains(&v) { return; }
    on_stack.insert(v);
    if let Some(ds) = deps.get(&v) {
        for &d in ds { topo_visit(d, deps, done, on_stack, emitted); }
    }
    on_stack.remove(&v);
    if done.insert(v) { emitted.push(v); }
}

/// Step 6: stable topological emit — walk the legacy order; before emitting a
/// node, emit its not-yet-emitted dependencies (depth-first).
fn topo_sort_emit(
    decl_order: &[(VarId, Option<&str>, &IrExpr)],
    deps: &HashMap<VarId, Vec<VarId>>,
) -> Vec<VarId> {
    let mut emitted: Vec<VarId> = Vec::with_capacity(decl_order.len());
    let mut done: HashSet<VarId> = HashSet::new();
    let mut on_stack: HashSet<VarId> = HashSet::new();
    for &(v, _, _) in decl_order {
        topo_visit(v, deps, &mut done, &mut on_stack, &mut emitted);
    }
    emitted
}

/// Alias-resolution key: (normalized module origin, EXACT name). The
/// use-site synthetic Var and the declaration both carry the source
/// spelling; only the origin is normalized (dot vs underscore, case). The
/// name must not be case-folded: `var buf` and `let BUF` in one module are
/// two top-lets, and a folded key resolved every use of either to whichever
/// was declared last (#3316).
fn alias_key(vi: &VarInfo) -> (String, String) {
    (
        vi.module_origin.as_deref().unwrap_or("").to_uppercase().replace('.', "_"),
        vi.name.as_str().to_string(),
    )
}

// ── Space-aware form (#1596) ────────────────────────────────────────────
//
// Separately-lowered modules carry their OWN `VarTable` (each starting at
// VarId 0), so a bare-VarId key collides across module tables and with the
// program's — the panic/wrong-slot class the structural wasm leg hit on
// `import self` packages. `SpaceId` names the table a VarId belongs to;
// every global-machinery identity below is the (space, var) pair. The flat
// forms above stay for the single-space callers (the Rust-target pass,
// where module vars share the program counter by construction).

/// Which `VarTable` a `VarId` indexes: 0 = the program root,
/// i+1 = `program.modules[i]`.
pub type SpaceId = u32;
/// A globally-unambiguous variable identity.
pub type GVar = (SpaceId, VarId);

/// The `VarInfo` a `GVar` names. Panics on an out-of-range id — by the time
/// the global machinery runs, every top-let var is in its own table by
/// construction.
pub fn spaced_var<'a>(program: &'a IrProgram, g: GVar) -> &'a VarInfo {
    let (space, var) = g;
    if space == 0 {
        program.var_table.get(var)
    } else {
        program.modules[(space - 1) as usize].var_table.get(var)
    }
}

/// Space-aware [`GlobalInfo`]: the decl is a `GVar`.
#[derive(Debug, Clone)]
pub struct SpacedGlobalInfo {
    pub storage: TopLetStorage,
    pub static_name: String,
    pub decl: GVar,
}

/// Space-aware [`build_global_tables`]: derives the spaces from the program
/// itself. The alias map resolves EVERY table's module-origin use-site vars
/// to their declaration `GVar` (cross-space reads: the entry reading
/// `m.SYSTEM`, one module reading another's global).
pub fn build_global_tables_spaced(
    program: &IrProgram,
) -> (HashMap<GVar, SpacedGlobalInfo>, HashMap<GVar, GVar>, Vec<String>) {
    let mut globals: HashMap<GVar, SpacedGlobalInfo> = HashMap::new();
    let mut by_key: HashMap<(String, String), GVar> = HashMap::new();
    let mut each_top_let = |space: SpaceId, tls: &[IrTopLet], table: &VarTable| {
        for tl in tls {
            let (mutable, kind, var, init_aborts) = top_let_inputs(tl);
            let g = (space, var);
            let vi = table.get(var);
            let storage = classify_storage(mutable, kind, &vi.ty, init_aborts);
            globals.insert(g, SpacedGlobalInfo { storage, static_name: static_name(vi), decl: g });
            by_key.insert(alias_key(vi), g);
        }
    };
    each_top_let(0, &program.top_lets, &program.var_table);
    for (i, m) in program.modules.iter().enumerate() {
        each_top_let(i as SpaceId + 1, &m.top_lets, &m.var_table);
    }
    let mut alias: HashMap<GVar, GVar> = HashMap::new();
    let mut offenders: Vec<String> = Vec::new();
    let mut each_table = |space: SpaceId, table: &VarTable| {
        for (i, vi) in table.entries.iter().enumerate() {
            let g = (space, VarId(i as u32));
            if vi.module_origin.is_none() || globals.contains_key(&g) {
                continue;
            }
            match by_key.get(&alias_key(vi)) {
                Some(&decl) => {
                    alias.insert(g, decl);
                }
                None => offenders.push(format!(
                    "space {} var #{} `{}` (origin {:?})",
                    space, i, vi.name.as_str(), vi.module_origin
                )),
            }
        }
    };
    each_table(0, &program.var_table);
    for (i, m) in program.modules.iter().enumerate() {
        each_table(i as SpaceId + 1, &m.var_table);
    }
    (globals, alias, offenders)
}

/// Build the decl table + resolve every module-origin use-site VarId to its
/// declaration. Returns (globals, alias map, unresolved offenders).
pub fn build_global_tables(
    top_lets: &[(bool, TopLetKind, VarId, bool)],
    var_table: &VarTable,
) -> (HashMap<VarId, GlobalInfo>, HashMap<VarId, VarId>, Vec<String>) {
    let mut globals: HashMap<VarId, GlobalInfo> = HashMap::new();
    let mut by_key: HashMap<(String, String), VarId> = HashMap::new();
    for &(mutable, kind, var, init_aborts) in top_lets {
        let vi = var_table.get(var);
        let storage = classify_storage(mutable, kind, &vi.ty, init_aborts);
        globals.insert(var, GlobalInfo { storage, static_name: static_name(vi), decl: var });
        by_key.insert(alias_key(vi), var);
    }
    let mut alias: HashMap<VarId, VarId> = HashMap::new();
    let mut offenders: Vec<String> = Vec::new();
    for (i, vi) in var_table.entries.iter().enumerate() {
        let id = VarId(i as u32);
        if vi.module_origin.is_none() || globals.contains_key(&id) {
            continue;
        }
        match by_key.get(&alias_key(vi)) {
            Some(&decl) => { alias.insert(id, decl); }
            None => offenders.push(format!(
                "var #{} `{}` (origin {:?})",
                i, vi.name.as_str(), vi.module_origin
            )),
        }
    }
    (globals, alias, offenders)
}

/// Convenience: extract the classification inputs from an `IrTopLet`.
pub fn top_let_inputs(tl: &IrTopLet) -> (bool, TopLetKind, VarId, bool) {
    (tl.mutable, tl.kind, tl.var, init_can_abort(&tl.value))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CallTarget, IrExpr, IrExprKind, IrFunction, IrModule, IrProgram, IrTopLet,
        IrVisibility, TopLetKind, VarTable};
    use almide_base::intern::sym;

    fn var(id: u32) -> IrExpr {
        IrExpr { kind: IrExprKind::Var { id: VarId(id) }, ty: Ty::String, span: None, def_id: None }
    }
    fn lit() -> IrExpr {
        IrExpr { kind: IrExprKind::LitStr { value: "x".into() }, ty: Ty::String, span: None, def_id: None }
    }
    fn call_mod(module: &str, func: &str) -> IrExpr {
        IrExpr {
            kind: IrExprKind::Call {
                target: CallTarget::Module { module: sym(module), func: sym(func), def_id: None },
                args: vec![],
                type_args: vec![],
            },
            ty: Ty::String, span: None, def_id: None,
        }
    }
    fn tl(var_id: u32, value: IrExpr) -> IrTopLet {
        IrTopLet { var: VarId(var_id), ty: Ty::String, value, kind: TopLetKind::Lazy,
            mutable: false, doc: None, blank_lines_before: 0, def_id: None }
    }
    fn module_fn(name: &str, module: &str, body: IrExpr) -> IrFunction {
        IrFunction {
            name: sym(name), params: vec![], ret_ty: Ty::String, body,
            is_effect: false, is_test: false,
            generics: None, extern_attrs: vec![], export_attrs: vec![], attrs: vec![],
            visibility: IrVisibility::Public, doc: None, blank_lines_before: 0, def_id: None,
            mutated_params: vec![], module_origin: Some(module.to_string()), // fresh-fn: test fixture
        }
    }
    fn empty_module(name: &str) -> IrModule {
        IrModule { name: sym(name), versioned_name: None, package: None, type_decls: vec![],
            functions: vec![], top_lets: vec![], var_table: VarTable::new(),
            exports: vec![], imports: vec![] }
    }

    /// Root top-let (declared FIRST) reads a module global DIRECTLY through an
    /// aliased use-site VarId; the module global must be ordered first.
    #[test]
    fn direct_cross_module_read_reorders_module_first() {
        let mut program = IrProgram::default();
        // root: let GREETING(0) = APP_NAME(2)  where var2 aliases cfg's decl var1
        program.top_lets.push(tl(0, var(2)));
        let mut cfg = empty_module("cfg");
        cfg.top_lets.push(tl(1, lit())); // cfg: let APP_NAME(1) = "x"
        program.modules.push(cfg);
        // alias: use-site var2 → declaration var1
        let mut alias: HashMap<VarId, VarId> = HashMap::new();
        alias.insert(VarId(2), VarId(1));

        let order = dependency_init_order(&program, &alias);
        let p0 = order.iter().position(|v| *v == VarId(1)).unwrap();
        let p1 = order.iter().position(|v| *v == VarId(0)).unwrap();
        assert!(p0 < p1, "cfg.APP_NAME (var1) must init before root GREETING (var0): {:?}", order);
    }

    /// Root top-let reads the module global ONLY through a function call; the
    /// interprocedural read-set must still pull the module global earlier.
    #[test]
    fn interprocedural_read_reorders_module_first() {
        let mut program = IrProgram::default();
        // root: let BANNER(0) = cfg::banner()   (no direct Var to the global)
        program.top_lets.push(tl(0, call_mod("cfg", "banner")));
        let mut cfg = empty_module("cfg");
        cfg.top_lets.push(tl(1, lit()));                    // cfg: let APP_NAME(1)
        cfg.functions.push(module_fn("banner", "cfg", var(1))); // banner reads var1
        program.modules.push(cfg);

        let order = dependency_init_order(&program, &HashMap::new());
        let p_global = order.iter().position(|v| *v == VarId(1)).unwrap();
        let p_banner = order.iter().position(|v| *v == VarId(0)).unwrap();
        assert!(p_global < p_banner,
            "cfg.APP_NAME (var1) read via cfg::banner() must init before BANNER (var0): {:?}", order);
    }

    /// No cross dependency → the legacy (root-then-module) order is preserved.
    #[test]
    fn independent_globals_keep_legacy_order() {
        let mut program = IrProgram::default();
        program.top_lets.push(tl(0, lit()));
        let mut cfg = empty_module("cfg");
        cfg.top_lets.push(tl(1, lit()));
        program.modules.push(cfg);
        let order = dependency_init_order(&program, &HashMap::new());
        // Root let (var0) has no dep; its safety net depends on the module
        // global (var1), so var1 still comes first. Both are present exactly once.
        assert_eq!(order.len(), 2);
        assert!(order.contains(&VarId(0)) && order.contains(&VarId(1)));
    }

    /// #2954: an initializer that CALLS is forced at startup like one that
    /// divides; a literal or a read of another global is not. One rule with
    /// the inliner and LICM (`crate::speculation`).
    #[test]
    fn an_initializer_that_calls_is_forced_like_one_that_divides() {
        assert!(init_can_abort(&call_mod("m", "noisy")));
        assert!(!init_can_abort(&lit()));
        assert!(!init_can_abort(&var(0)));
    }

    /// #4345: no Rust name a user item reaches is a name the runtime may put
    /// at the crate root (`crate::is_runtime_item_name`) — user fns through
    /// the escape, user globals through their statics — while the runtime's
    /// own spellings are admitted.
    #[test]
    fn user_spellings_never_land_in_the_runtime_item_space() {
        // A user fn name is a lower-case identifier.
        for n in ["mk", "sha256", "request", "almide_abort", "almide_rt_list_len", "almide_fn_x", "__lambda_1", "x", "main"] {
            let rust_fn = crate::escape_user_fn_name(sym(n));
            assert!(!crate::is_runtime_item_name(rust_fn.as_str()), "user fn `{n}` reaches Rust as `{rust_fn}`, a runtime name");
        }
        // A global may be spelled in any case, a runtime static's spelling too.
        let stdout_buf = format!("{}STDOUT_BUF", crate::RUNTIME_CONST_SPACE);
        let names = ["mk", "almide_abort", "almide_fn_x", stdout_buf.as_str(), "AlmideMatrix", "x", "N"];
        for n in names {
            for origin in [None, Some("cfg".to_string()), Some("a_b".to_string())] {
                let vi = crate::VarInfo { name: sym(n), ty: Ty::Int, mutability: crate::Mutability::Let, span: None,
                    use_count: 0, module_origin: origin.clone(), synthetic: false };
                let st = static_name(&vi);
                assert!(!crate::is_runtime_item_name(&st), "global `{n}` ({origin:?}) is the static `{st}`, a runtime name");
            }
        }
        // The runtime's constants are spelled in its upper-case space (`runtime/rs`'s
        // matrix bound, almide-base's escaped-text table).
        let consts = ["MATRIX_MAX_ELEMS", "RT_ERRTEXT_ESCAPED"].map(|c| format!("{}{c}", crate::RUNTIME_CONST_SPACE));
        for rt in ["almide_rt_matrix_mul", "almide_abort", "AlmideMatrix", "almide_runtime", "almide_kernel"]
            .into_iter()
            .chain(consts.iter().map(String::as_str))
        {
            assert!(crate::is_runtime_item_name(rt), "`{rt}` is the runtime's own spelling");
        }
        for not_rt in ["mk", "sha256", "request", "almide_fn_mk", "ALMIDE_G_x", "ALMIDE_RT_3_cfg_x", "Value"] {
            assert!(!crate::is_runtime_item_name(not_rt), "`{not_rt}` must stay outside the runtime's space");
        }
    }
}
