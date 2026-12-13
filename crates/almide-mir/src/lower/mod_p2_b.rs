
/// Lower a function body expression to MIR (the param-free testable core;
/// `lower_function` is the wrapper that seeds parameters first).
#[cfg(test)]
pub(crate) fn lower_body(body: &IrExpr, name: &str) -> Result<MirFunction, LowerError> {
    let mut ctx = LowerCtx::default();
    let ret = ctx.lower_body_into(body)?;
    Ok(MirFunction { name: name.to_string(), ops: ctx.ops, ret, ..Default::default() })
}

/// Like [`lower_body`] but returns the main function PLUS any lambda-lifted auxiliaries
/// the body produced (index 0 is the main). The plain [`lower_body`] discards the lifted
/// set, so a test that lifts a closure must use this to see (and verify) the lifted
/// function where the closure's body — and its captured calls — now live.
#[cfg(test)]
pub(crate) fn lower_body_all(body: &IrExpr, name: &str) -> Result<Vec<MirFunction>, LowerError> {
    let mut ctx = LowerCtx { fn_name: name.to_string(), ..Default::default() };
    let ret = ctx.lower_body_into(body)?;
    let lifted = std::mem::take(&mut ctx.lifted);
    let mut all =
        vec![MirFunction { name: name.to_string(), ops: ctx.ops, ret, ..Default::default() }];
    all.extend(lifted);
    Ok(all)
}

/// Like [`lower_body`] but seeds the declared GLOBAL set (top-level `let`s) so a
/// reference to one is admitted by `value_or_global` instead of walled. Test/diagnostic
/// entry — `lower_function` builds the same context for real programs.
#[cfg(test)]
pub(crate) fn lower_body_with_globals(
    body: &IrExpr,
    name: &str,
    globals: HashMap<VarId, Ty>,
) -> Result<MirFunction, LowerError> {
    let mut ctx = LowerCtx { globals, ..Default::default() };
    let ret = ctx.lower_body_into(body)?;
    Ok(MirFunction { name: name.to_string(), ops: ctx.ops, ret, ..Default::default() })
}

#[derive(Default)]
pub(crate) struct LowerCtx {
    ops: Vec<Op>,
    /// Above 0 while lowering the concat chain a string INTERPOLATION desugars to.
    /// ALS-DT2 charges bulk concat — the `+` the writer spelled — and not
    /// interpolation (the wasm emitter, the codegen meter, the interp and the
    /// reference evaluator all leave `${…}` uncharged), so the dyn charge is
    /// emitted only outside an interpolation (#3778).
    in_interp: u32,
    /// VarId → the MIR value it denotes. Aliases map to the SAME ValueId.
    value_of: HashMap<VarId, ValueId>,
    /// Heap handles in binding order, for scope-end drops (one Drop per handle).
    live_heap_handles: Vec<ValueId>,
    /// The MIR values that are BORROWED heap parameters (the v1 calling
    /// convention): the caller owns the reference. A direct move-out/return or
    /// in-place mutation of one needs an explicit acquire (`Dup`) the body does
    /// not perform, so it is walled — never lowered to an unbacked cert event.
    param_values: HashSet<ValueId>,
    next_value: u32,
    /// recursive-eq brick (synth_eq.rs): the variant types whose synthesized eq
    /// helper exists / is being generated in THIS fn (a self-typed field inside
    /// a generating body emits the helper CALL instead of re-inlining), and the
    /// generated helper MirFunctions (returned with the cluster like `lifted`).
    synth_eq_types: std::collections::BTreeSet<String>,
    synth_eq_fns: Vec<MirFunction>,
    /// Depth of enclosing control-flow FRAMES (branch arms / loop bodies). A heap
    /// reassignment at depth > 0 must NOT rebind `value_of` — the new handle would
    /// be frame-local (dropped at the frame's end), yet the var is read on the next
    /// iteration or after the branch merges, dereferencing a freed handle (a UAF the
    /// flat fold cannot see). Inside a frame such a reassignment is DEFERRED: the var
    /// keeps its still-live handle and the new value is carried like every `Opaque`.
    in_frame: u32,
    /// #1400: `let`-bound RANGE vars whose only use is a `for-in` head → the Range
    /// initializer, kept as IR so the loop can take the counting path. Populated
    /// once per body by `range_counting_vars`; the bind for one of these emits
    /// NOTHING (no `list.range` block), and `lower_for_in` reads the stored Range.
    /// Empty for every body without such a var, so nothing else changes.
    range_counting_vars: HashMap<VarId, IrExpr>,
    /// Depth of enclosing DEFUNCTIONALIZED HOF bodies (`list.map((x) => …)`) being lowered inline.
    /// When > 0, a SELF-RECURSIVE call in a heap-result body is BOUNDED (the map iterates a finite
    /// list; a `render_el(child, …)` recurses to the tree's depth, not unbounded), so it is ADMITTED —
    /// unlike a function-tail self-call (the unbounded TCO shape that overflows the stack), which the
    /// `lower_heap_result_arm` self-call gate still WALLS when this is 0.
    in_defunc_body: u32,
    /// Depth of enclosing SCALAR-STATE loops being lowered with real markers
    /// (`LoopStart`/`LoopBreakUnless`/`LoopEnd`). When > 0, a scalar `Assign` reassigns
    /// the var's STABLE local via [`Op::SetLocal`] (the loop-carried state) instead of
    /// rebinding `value_of` to a fresh value (which a loop back-edge could not see), and a
    /// HEAP reassignment ERRORS — that aborts the scalar-loop attempt so `lower_while`
    /// falls back to its sound model-one-iteration form (a heap accumulator is deferred,
    /// not run, exactly as before).
    scalar_loop_depth: u32,
    /// Depth of enclosing EXECUTABLE Unit (statement) `if`/`match` arms — lowered with
    /// real markers (`IfThen`/`Else`/`EndIf`) so exactly ONE arm runs at runtime. When
    /// > 0, a scalar `Assign` to a var that ALREADY has a stable local (declared outside
    /// the arm — `var r = 0`) mutates that local via [`Op::SetLocal`] instead of rebinding
    /// `value_of` to a fresh value. A fresh rebind is frame-local: `value_of[var]` ends up
    /// pointing at whichever arm was lowered LAST (last-writer-wins), so a read after the
    /// branch sees a local only that arm's `local.set` wrote — but at runtime the OTHER
    /// arm ran, leaving it unset (the `match n { 0 => {r=100}, x => {r=999} }` 0-vs-999
    /// silent miscompile). SetLocal-to-the-stable-local is the faithful in-place mutation
    /// v0 performs. Distinct from `scalar_loop_depth` (loops also block heap rebinds and
    /// roll back the whole attempt); here a heap reassignment keeps the existing branch-arm
    /// DEFER behavior. Cert-neutral: a scalar `SetLocal` carries no heap ownership (the
    /// same no-op `verify_ownership` already proves for the loop-carried SetLocal).
    unit_arm_depth: u32,
    /// The in-place mutator's RECEIVER handle, staged by `mutable_global_cow` for the
    /// one argument read that follows it (#946). The COW loads the slot's handle and
    /// makes it unique; handing that SAME unique handle to the mutator as a BORROW —
    /// instead of letting `read_mutable_global_slot` re-load and `Dup` it — is what
    /// keeps the block at rc == 1 for the NEXT write in the same body. The Dup was a
    /// value-semantics reference the scope releases only at its end, so a second
    /// `bytes.copy_from(dst, …)` in one loop body saw rc == 2 at its COW and paid a
    /// full O(|dst|) copy EVERY iteration — nendo's three-copies-per-vertex VRM loop
    /// ran 23 s where three single-copy loops ran 2 ms. Consumed by `value_or_global`
    /// on the first read of the matching var (the receiver, args[0]) and cleared at
    /// every statement boundary, so it can never leak past the mutator's own
    /// statement into an alias-creating read.
    pending_inplace_receiver: Option<(VarId, ValueId)>,
    /// The module's top-level `let` bindings (VarId → declared Ty). A reference to one
    /// of these resolves to no FUNCTION-local `value_of` entry; this DECLARED set lets
    /// `value_or_global` distinguish a legitimate global reference (materialize a fresh
    /// external value) from a genuine lowering gap (a local that should have been bound
    /// — still WALLED). Confirming against the declared set, not merely a `value_of`
    /// miss, is what keeps the boundary a wall instead of a silent hole.
    globals: HashMap<VarId, Ty>,
    /// The module-level globals' INITIALIZER expressions (VarId → its `let` value). A HEAP
    /// global reference materializes a FRESH OWNED copy by lowering this initializer in place
    /// (`value_or_global`) — sound value semantics (each reference is an independent copy,
    /// dropped at scope end). Only initializers inside the lowering subset (a string literal,
    /// `bytes.from_list([…])`, a scalar-list literal) succeed; anything else keeps the wall.
    /// Empty for the simple entries; populated by the real pipeline from the program's top_lets.
    global_inits: HashMap<VarId, IrExpr>,
    /// MIR values KNOWN to be MATERIALIZED Options (the 0-or-1-element-list layout:
    /// `Some(x)` = `Init::OptSome` len=1, `None` = `Init::Opaque` len=0). A variant
    /// `match` may EXECUTE (read `len` as the tag, extract `data[0]`) ONLY over a
    /// subject in this set — every other Option (a closure/range/deferred `Opaque`, a
    /// non-self-host Option-returning call) is `Opaque` with len=0 and would MISREAD as
    /// `None`, so it keeps the sound LINEARIZED match. This is the gate that makes the
    /// len-as-tag execution safe without any global materialization invariant.
    /// #1414 shape-at-birth: THE per-value variant shape — one map, one fact
    /// per value (law 4: the type IS the knowledge, attached when the value is
    /// seeded). Replaces the three former membership sets
    /// (materialized_options / materialized_results / materialized_results_str):
    /// "untracked" is now the ABSENCE of a shape in one place, never a
    /// disagreement between sets, and a shape overwrite is a plain insert.
    value_shapes: Journaled<HashMap<ValueId, crate::lower::VariantShape>>,
    /// #1414 drop dimension: ONE record per value (see `DropFacts`). Replaces
    /// heap_elem_lists / variant_drop_handles / the *_result_results family /
    /// list_list_str_lists / str_str_elem_lists.
    value_drops: Journaled<HashMap<ValueId, crate::lower::DropFacts>>,
    /// MIR values KNOWN to be MATERIALIZED Results (the DynListStr len-as-tag layout: `Ok(int)` =
    /// len 0 with the value in slot 0, `Err(string)` = len 1 owning the message). An `Ok`/`Err`
    /// `match` may EXECUTE (read `len` as the tag — len 0 → Ok, len != 0 → Err — and extract slot
    /// 0) ONLY over a subject in this set; any other Result is a deferred `Opaque` (len 0 → MISREADS
    /// MIR values KNOWN to be MATERIALIZED HEAP-Ok Results (`Result[String, String]` etc.): a 1-slot
    /// DynListStr (cap 1, len 1 — IDENTICAL block size to every String, so the free-list reuses it)
    /// that ALWAYS owns one String in slot 0's LOW 32 bits (@12 — Ok's value OR Err's message), with
    /// the Ok/Err TAG in slot 0's HIGH 32 bits (@16: 0=Ok, 1=Err). `DropListStr` `i32.wrap`s the slot
    /// to the low-32 handle, so the high-32 tag is inert. An `Ok`/`Err` `match` reads @16 and binds
    /// Lambda-lifted auxiliary functions produced while lowering this function's body
    /// (a non-capturing `let f = (x) => …` or a lambda call-argument lifts its body to a
    /// fresh MirFunction here, bound via `Op::FuncRef`). `lower_function_all` returns these
    /// alongside the main function so the program assembler tables + verifies them.
    lifted: Vec<crate::MirFunction>,
    /// The enclosing source function's name — the file-unique prefix for lifted lambda
    /// names (`__lambda_<fn_name>_<n>`). The corpus harness keys the in-profile map by name
    /// within a file, so two source functions each lifting `__lambda_0` would COLLIDE
    /// without this prefix (one lambda's certificate silently lost). Set by
    /// `lower_function_all`; empty for the param-free testable `lower_body` entry.
    fn_name: String,
    /// MIR values that denote a CLOSURE BLOCK — the uniform first-class function
    /// representation: a heap `[rc][len][cap][fnidx][captured…]` block (`lift_lambda`).
    /// A later call whose callee is one of these (`f(args)` where `f` bound a lambda /
    /// a function-typed param or call result) lowers to `Op::CallIndirect` through the
    /// block (fnidx loaded from slot 0, the block passed as the borrowed env arg —
    /// `emit_closure_call`) instead of deferring — the closure EXECUTES.
    closure_values: Journaled<HashSet<ValueId>>,
    /// C1 DIRECT-CALL INLINE: source-`VarId` → the INLINE lambda (`params`, `body`) a `let f =
    /// (x) => body` statically bound. A later DIRECT call `f(args)` whose callee is this `f`
    /// is DEFUNCTIONALIZED — the body is lowered INLINE with each param bound to its arg, and
    /// the captures resolve through `value_of` (they are in scope at the call site). This is
    /// what makes `let s = "ab"; let f = (x) => string.len(s) + x; f(1)` EXECUTE (return 3)
    /// instead of deferring the capturing lambda to an Opaque + `Const 0`. A lambda that ALSO
    /// lifts (non-capturing) keeps its `funcref_values` CallIndirect path; this map is the
    /// inline route for the CAPTURING / non-lifted case (recorded for BOTH, the call site
    /// prefers inline). Cleared per function (Default).
    lambda_bindings: HashMap<VarId, (Vec<(VarId, Ty)>, IrExpr)>,
    /// Every local's DECLARED type, recorded at its `Bind` (reassignment keeps the type).
    /// `FieldAssign` resolves the TARGET's record layout through this — the stmt itself
    /// carries only the VarId, and the field-slot store (`r.f = v` → `ListSetScalar`)
    /// needs the container type's field offsets.
    var_decl_tys: HashMap<VarId, Ty>,
    /// SHARED-CELL vars (closures Rung 6): locals that are BOTH captured by some lambda
    /// AND mutated (an `Assign`/in-place mutator anywhere in the fn — enclosing scope or
    /// any lambda body). A plain env value-copy capture silently LOSES such mutations
    /// (the closure rebinds its copy — the container-stored-closure miscompile class), so
    /// these vars live in a heap CELL instead: a 1-slot block holding the current
    /// value/handle, read fresh at every reference and written through at every assign —
    /// the LOCAL analogue of the mutable-global slot machinery (`value_or_global` /
    /// `__mg_take`+Store). Computed by `collect_cell_vars` over the final desugared body
    /// before lowering, so bind/read/write/capture all agree on which vars are cells.
    cell_vars: HashSet<VarId>,
    /// VarId → how many times it is READ in the WHOLE (final, desugared) body.
    /// Computed once before lowering, because `LowerCtx` lowers statement by
    /// statement and cannot otherwise see whether a variable is read LATER.
    ///
    /// Consumer: the in-place accumulator fold (`try_lower_line_cond_acc`),
    /// which rebinds the else-arm variable's SLOT — sound only when this bind
    /// is that variable's LAST reader (the source-level shadow rebind `let acc
    /// = if c then acc + [x] else acc`). Comparing this whole-body count with
    /// the count inside the bind's own value decides exactly that; a var read
    /// anywhere else declines the fold. Empty map = "unknown", which declines.
    var_read_counts: HashMap<VarId, u32>,
    /// var → its live CELL BLOCK value (`cell_vars` members only, populated at the
    /// `Bind`). Reads load slot 0 fresh (never cached in `value_of` — an intervening
    /// closure call may have written it); assigns take+drop the old slot value and
    /// store the new one; `lift_lambda` captures the CELL handle (rc-shared), so the
    /// closure and the enclosing scope address the same storage.
    cell_of: HashMap<VarId, ValueId>,
    /// MIR values that are `List[String]` (NESTED-OWNERSHIP lists — their i64 slots hold OWNED
    /// String handles). A scope-end drop of one emits [`Op::DropListStr`] (recursive free),
    /// not a flat [`Op::Drop`] — so the element Strings are reclaimed. Populated when an
    /// `alloc_list_str` result or a `List[String]`-typed bind is created (Machinery 2).
    /// MIR values that are a `List[List[String]]` (the csv `rows` shape: a list whose element slots
    /// hold owned `List[String]` blocks). A scope-end drop emits [`Op::DropListListStr`] (a NESTED
    /// free: each row's cell Strings, then each row block, then the outer block) — a flat
    /// `DropListStr` would only `rc_dec` each inner-list handle, LEAKING the cells. Populated by the
    /// list-of-lists concat (`rows + [cur]`).
    /// MIR values that are a `Result[Value, String]` (the `ok(value.array(...))` shape). A scope-end
    /// drop emits [`Op::DropResultValue`] (tag-dispatch: Ok → `$__drop_value`, Err → `rc_dec`) — a
    /// flat `DropListStr` would leak the Ok Value's nested payload.
    /// MIR values that are a `Result[(String, Int), String]` wrapper (toml `parse_key_part`'s
    /// `ok((slice, pos))`). A scope-end drop emits [`Op::DropResultStrInt`] (tag-dispatch: Ok → free
    /// the `(String, Int)` tuple @12 recursively (its String slot only), Err → `rc_dec` the String) —
    /// a flat `DropListStr` would leak the Ok tuple's String + free the tuple block as if it were one.
    /// MIR values that are a `Result[(Value, Int), String]` wrapper (toml `parse_val`'s
    /// `ok((value.…, pos))`). A scope-end drop emits [`Op::DropResultValueInt`] (Ok → free the
    /// (Value, Int) tuple recursively via `$__drop_value_tuple`, Err → `rc_dec` the String) — a flat
    /// `DropListStr` would leak the Value's nested payload.
    /// MIR values that are a `Result[(List[Value], Int), String]` wrapper (toml `collect_array_items`'s
    /// `ok((items, np))`). A scope-end drop emits [`Op::DropResultListValueInt`] (Ok → free the
    /// (List[Value], Int) tuple recursively via `$__drop_list_value_tuple`, Err → `rc_dec` the String).
    /// MIR values that are a `Result[(List[String], Int), String]` wrapper (toml `parse_key` /
    /// `parse_table_key`'s `ok((keys, pos))`). A scope-end drop emits [`Op::DropResultListStrInt`]
    /// (Ok → free the (List[String], Int) tuple recursively: each element String, the List block, the
    /// tuple block; Err → `rc_dec` the String) — a flat `DropListStr` would leak the List's Strings.
    /// MIR values that are a `Result[List[String], String]` wrapper (the `fs.list_dir` `ok([name,…])`
    /// shape — NO tuple). A scope-end drop emits [`Op::DropResultListStr`] (Ok → free the List[String]
    /// payload recursively: each element String, then the List block; Err → `rc_dec` the String) — a
    /// flat `DropListStr` would `rc_dec` only the @12 List HANDLE, leaking the element Strings + block.
    /// MIR values KNOWN to be a REAL, POPULATED list block (a list LITERAL, a heap-list PARAM —
    /// the v1 convention passes a genuine block —, or a self-host list-returning CALL whose closure
    /// args ALL lifted, so the callee actually fills it). A direct `xs[i]` (`lower_scalar_index_access`)
    /// computes a bounds-checked `$elem_addr` load that TRAPS on `i >= cap`, so it may fire ONLY over
    /// a value in this set: an Opaque/deferred list (a `list.map` whose param-invoking lambda could
    /// NOT lift → an empty/garbage block) has cap 0 and would TRAP at `xs[0]`, a NEW crash where the
    /// deferred `Const 0` merely mis-valued. Gating on real materialization keeps `xs[i]` from
    /// regressing an unmaterialized-list program to a runtime trap.
    materialized_lists: Journaled<HashSet<ValueId>>,
    /// Heap binds that fell to the DEFERRED `Alloc{Opaque}` model (an EMPTY block whose
    /// content is never populated — sound only while nothing READS through it). A
    /// custom-variant `match` over such a subject would read a garbage tag and execute
    /// the wrong arm (the record-ctor mt2 miscompile), so the match paths WALL on it.
    pub(crate) deferred_opaque_binds: HashSet<ValueId>,
    /// Set true by `lower_pure_module_call_args` when a closure ARGUMENT to a pure combinator could
    /// NOT be lifted to a FuncRef (a capturing / param-invoking lambda — `list.map(fns, (f) => f(10))`)
    /// and so fell back to `record_elided_calls`. The auto-linked self-host combinator then runs with
    /// a MISSING closure slot → an empty / garbage result list, NOT a faithfully-filled one. The
    /// `list.map` bind reads this to decide whether the result is a `materialized_lists` member (safe
    /// to index directly) — a genuinely-lifted map fills the list (admit `xs[i]`), an unlifted one
    /// does not (defer `xs[i]` to `Const 0`, no trap). Reset before each module-call arg lowering.
    last_call_had_unlifted_closure: bool,
    /// MIR values of the dynamic `Value` type (the Codec data model). A scope-end drop emits
    /// [`Op::DropValue`] (runtime-tag-dispatched: a Str/Array/Object Value frees its one heap
    /// payload, a scalar Value just frees the block) instead of a flat [`Op::Drop`]. Populated
    /// when a `Value`-typed bind is created.
    value_handles: Journaled<HashSet<ValueId>>,
    /// MIR values that are `List[Value]` (a list whose i64 slots hold OWNED dynamic `Value` handles,
    /// each itself possibly a heap-payload Str/Array). A scope-end drop emits [`Op::DropListValue`]
    /// (recursive `$__drop_value` per element) instead of the flat [`Op::DropListStr`], which would
    /// leak each element Value's nested payload. Populated when a `List[Value]` literal/arg is
    /// materialized. Distinct from `heap_elem_lists` (String elements, whose `rc_dec` is the full free).
    value_elem_lists: Journaled<HashSet<ValueId>>,
    /// MIR values that are a `List[(String, Value)]` whose element slots hold owned (String, Value)
    /// TUPLE blocks (the yaml `pairs` shape). A scope-end drop emits [`Op::DropListStrValue`]
    /// (`$__drop_list_str_value`: per tuple, rc_dec the String slot + recursive `$__drop_value` the Value
    /// slot, then the tuple, then the list) — a flat [`Op::DropListStr`] would leak each tuple's payloads.
    /// Populated when a `List[(String,Value)]` concat is materialized via `__list_concat_rc`.
    str_value_elem_lists: Journaled<HashSet<ValueId>>,
    /// MIR values that are a `List[(String, String)]` (the `map.to_list` / svg render_attrs shape) —
    /// element slots hold owned (String, String) TUPLE blocks. A scope-end drop emits
    /// [`Op::DropListStrStr`] (`$__drop_list_str_str`: per tuple, rc_dec BOTH String slots, then the
    /// tuple, then the list). The (String,String) counterpart of `str_value_elem_lists`.
    /// MIR values that are a `value.as_array` Result `Result[List[Value], String]` (the cap-as-tag
    /// 1-slot block whose Ok payload @12 is a `List[Value]`). A scope-end drop emits
    /// [`Op::DropResultListValue`] (`$__drop_result_lv`: Ok → recursive list free, Err → String free)
    /// instead of the flat [`Op::DropListStr`] (which leaks the list's element Values). Read by the
    /// SAME cap@16 match machinery as a str-result (`materialized_results_str`); only the DROP differs.
    /// MIR values KNOWN to be a record/tuple block this brick MATERIALIZED with the uniform
    /// slot layout (`try_lower_scalar_record_construct` / `try_lower_record_construct` /
    /// `try_lower_scalar_tuple_construct` / scalar-tuple/list-slot), plus aggregate-typed
    /// params (the v1 convention passes the same-layout block pointer). A PRECISE field read
    /// that DEREFERENCES a loaded slot — a heap-field BORROW (`b.label`), which passes the
    /// loaded handle to a String/List consumer — is admitted ONLY over a value in this set:
    /// a DEFERRED `Alloc{Opaque}` aggregate (a spread record / a call result) has ZERO
    /// (garbage) slot handles, so loading + dereferencing one would TRAP at `rc_dec`. (A
    /// scalar field read does not dereference, so it tolerates a 0 slot as a benign mis-read;
    /// but a heap-field deref must be gated on REAL materialization.)
    materialized_aggregates: Journaled<HashSet<ValueId>>,
    /// MIR values that are MIXED scalar+heap record/tuple blocks → the i64-SLOT INDICES that
    /// hold an OWNED heap handle (a `String`/`List`/nested-aggregate field). Such a value's
    /// scope-end / per-iteration drop emits a [`Op::DropListStr`] (cert = the SAME single `d`
    /// as any drop — each heap field was accounted `m` when stored), and the render frees
    /// exactly these slots (then the block) via the per-value mask carried on the
    /// [`MirFunction::heap_slot_masks`] side table. A value here is treated like a
    /// `heap_elem_lists` member for drop-op SELECTION, but the mask makes the recursive free
    /// touch only the heap slots (NOT every slot — the scalar fields must not be `rc_dec`'d).
    record_masks: Journaled<HashMap<ValueId, Vec<usize>>>,
    /// All-scalar tuple and record blocks → their declared type
    /// ([`MirFunction::aggregate_blocks`]).
    pub(crate) aggregate_blocks: Journaled<std::collections::BTreeMap<ValueId, String>>,
    /// A straight-line scalar reassignment's value → its `var`'s declaring
    /// value ([`MirFunction::slot_origins`]).
    pub(crate) slot_origins: std::collections::BTreeMap<ValueId, ValueId>,
    /// The CURRENT binding (`lower_bind`) is a MUTABLE `var` (set by `lower_stmt` from the
    /// `Bind` mutability). A `var b = r.items` heap-field extraction may be COW-mutated later,
    /// so it must take an OWNED container-grain `Dup` (mutable in place), NOT a precise borrow
    /// (a shared field handle the value-model refuses to mutate). Read by `lower_heap_extraction`.
    binding_is_mutable: bool,
    /// #3261 / #3265: the vars whose block, or a block on their field path, may be
    /// released or written in place in this function ([`borrow_release_roots`]:
    /// `list.pop(cell.words)`, `xs = …` under a branch). A `let v = root.f…` or
    /// `let v = root…[i]` bound before it must not keep a mere borrow of that
    /// block's field or element: it takes a reference of its own.
    borrow_release_roots: std::collections::HashSet<VarId>,
    /// Count of SYNTHETIC temp VarIds allocated while lowering this function (for ANF-lifting a
    /// Call-result whose heap field/element/tuple is extracted directly — `f(x).field`). Each
    /// synthetic id is `u32::MAX - n`, descending from the top of the VarId space so it can never
    /// collide with a frontend-assigned source VarId. See [`LowerCtx::fresh_synth_var`].
    synth_var_count: u32,
    /// The VarId of the CURRENT `Bind` being lowered (set by `lower_stmt`), so the value-lowering
    /// can ask whether THIS var is loop-reassigned (`loop_reassigned_vars`). `None` outside a
    /// statement bind (a sub-expression / argument materialization).
    binding_var: Option<VarId>,
    /// VarIds that are the TARGET of an `Assign` lexically INSIDE a loop (`while`/`for`) in the
    /// current function body — the loop-carried-reassignment (option-C) slots. A MUTABLE `var x =
    /// r.field` whose `x` is in this set must NOT take the owned field-`Dup` (the initial owned copy
    /// + the option-C per-iteration drop are an UNPROVEN ownership coordination that the kernel cert
    /// REJECTS as a leak); such a bind WALLS (`lower_heap_extraction`). A var reassigned only at
    /// straight-line top level is NOT here (that owned-Dup + scope-end drop is balanced). Computed
    /// once per function in `lower_body_into`.
    loop_reassigned_vars: std::collections::HashSet<VarId>,
    reassigned_vars: std::collections::HashSet<VarId>,
    /// Named-record layout registry (the VALUE-MODEL field structure): type NAME →
    /// (declared generic param names, declared fields in declaration order). A record
    /// literal / field access typed `Ty::Named(name, args)` resolves its fields here
    /// (substituting the generic params with `args`), so `r.x` loads from the same slot
    /// construction stored to. Empty when lowering without a type registry (the
    /// param-free testable entry) — a `Ty::Named` aggregate then stays walled, a
    /// `Ty::Record`/`Ty::Tuple` (structurally typed) still resolves directly.
    record_layouts: RecordLayouts,
    /// Custom-variant (ADT) layout registry (the tag + per-constructor field structure):
    /// type NAME → its [`VariantLayout`], with a ctor-name → type reverse index. A variant
    /// CONSTRUCT / `match` resolves its tag and field slots here, the value-model sibling of
    /// `record_layouts`. Empty when lowering without a type registry — a variant value then
    /// stays walled (the pre-ADT-brick status quo). Populated by [`build_variant_layouts`]
    /// and threaded via [`lower_function_all_with_layouts`].
    variant_layouts: VariantLayouts,
    /// Constructed CUSTOM-VARIANT values whose scope-end drop must be the RECURSIVE
    /// [`Op::DropVariant`] (a nested-variant type — `Add(Expr, Expr)` — whose flat free would leak
    /// child blocks), mapped to their TYPE NAME (so the render calls the generated `$__drop_<ty>`).
    /// `drop_op_for` consults this before the flat/masked drops. Populated by
    /// `try_lower_variant_ctor` for a type that [`VariantLayouts::needs_recursive_drop`] (ADT brick 5b).
    /// True when THIS function's DECLARED return type is an explicit `Result`/`Option` (e.g.
    /// `effect fn fs.write(...) -> Result[Unit, String]`). Such a return is a REAL inspectable
    /// heap value the caller `match`es on — so a `Result[Unit, _]` TAIL must produce the heap
    /// Result (the heap path), NOT be voided. It is ONLY the SYNTHETIC `Result[Unit, _]` of an
    /// `effect fn … -> Unit` (declared return `Unit`, this flag FALSE) that the
    /// `is_unit_result_ty` voiding in `lower_tail` should turn into a void wasm function. Without
    /// this discriminator a `-> Result[Unit, String]` fn (fs.write) would be emitted void while
    /// its call site treats it as a heap result — a `(local.set $r (call $void))` type mismatch
    /// (invalid wasm). EXACTLY the `lifted_effect_fn_names` predicate's complement (an effect fn
    /// already declaring Result/Option is NOT lifted — its return is real). Set in
    /// `lower_function_all_impl`; defaults false (the void convention) for the bare entries.
    decl_ret_is_result: bool,
    /// The fn's REAL compiled ABI returns `Result[T, String]` — either GENUINELY declared
    /// `-> Result[..]` (STRICTLY Result: an `-> Option[..]` fn is excluded, since a bare tail
    /// Option-`!` there is a same-repr pass-through, which is already correct), or auto-wrapped
    /// via [`AUTO_WRAP_ABI_FNS`]. Gates the bare-tail-Option-`!` desugar
    /// (`desugar_tail_effect_unwrap`): under a Result ABI that pass-through returns the RAW
    /// Option handle AS the Result — a confirmed silent wrong-value. Threaded as an explicit
    /// per-fn FACT (the `unit_main` pattern) so the desugar never trusts a tree-local `.ty`.
    ret_is_result_abi: bool,
    /// The DECLARED `Result[..]` return's [`ResultFamily`] — the carrier-compat
    /// fact the R2 `!` bind rule reads: the err layout is FAMILY-uniform, so a
    /// same-family callee carrier IS a valid value of this fn's Result ABI on
    /// the err path (direct `Op::Return`, no rebox). `None` = no declared
    /// Result return (lifted/auto-wrapped fns decline the rule for now).
    decl_ret_family: Option<crate::lower::ResultFamily>,
    /// The fn's declared return is literally `Unit` — the void convention.
    /// Gates the R2 rule's ABORT exit (a `!` in a fn with no Result channel
    /// dies with the message); a non-Unit channel-less fn (a pure fn
    /// returning a tuple, whose `!` belongs to an enclosing fallible lambda)
    /// must NOT abort.
    decl_ret_ty_is_unit: bool,
    /// This fn's effective ERR type: the declared `Result[_, E]`'s `E`, or `String` for a
    /// lifted effect fn (the synthetic `Result[T, String]`); `None` when no Result ABI applies
    /// (a declared `-> Option[..]` fn, a lifted lambda sub-ctx). Gates the tail-`!` pass-through
    /// (tail.rs): `f() = g()!` returns g's Result AS f's, which is sound only when the err
    /// components match — v0 coerces a mismatch with `.map_err(...)` at the `?` site, so the
    /// unchecked pass-through type-punned the err payload (the collect_map! class, 2026-07-17).
    decl_fn_err: Option<Ty>,
    /// The carrier type this fn's compiled ABI returns: the declared `Result`/`Option`, or
    /// the synthetic `Result[<declared>, String]` of a lifted effect fn; `None` without one.
    /// The native render types a carrier by its declaration, so an early exit may hand a
    /// callee's carrier back as it stands only when the two types are this same one.
    decl_ret_carrier: Option<Ty>,
    /// An err that leaves this fn ends the process with the `Error: <msg>` line: the void
    /// `main`, a native test entry, an abort-site body, or a channel-less lambda lifted out
    /// of one. Only here may a `!` that no rewrite gave a continuation die where it stands;
    /// in any other fn the err belongs to a caller, so the native render refuses the fn
    /// rather than end the process or drop the err (see [`Self::unrewritten_bang_wall`]).
    bang_dies: bool,
    /// Raised while an arm of the both-arms linearization is lowered: its ops run whether
    /// or not the arm is taken, so nothing in it may leave the function.
    linearized: u32,
    /// Set when [`Self::unrewritten_bang_wall`] refused a `!` in this fn. The refusal is
    /// raised inside attempts that roll back and try another route, and no later route
    /// gives that `!` its propagation, so the fn is refused once its body is lowered.
    bang_refused: Option<(&'static str, Option<almide_ir::Span>)>,
}

/// Type NAME → (generic param names, declaration-ordered fields) — the VALUE-MODEL
/// field registry threaded into lowering (see [`LowerCtx::record_layouts`]).
pub type RecordLayouts =
    HashMap<String, (Vec<almide_lang::intern::Sym>, Vec<(almide_lang::intern::Sym, Ty)>)>;

/// One constructor of a variant type, as the value model sees it: its name, its `tag`
/// (the declaration index — `type E = Lit(Int) | Add(E,E) | Neg(E)` gives Lit=0, Add=1,
/// Neg=2), and its declaration-ordered fields. A TUPLE constructor's positional fields
/// are named `_0`, `_1`, … and a RECORD constructor keeps its declared names — the same
/// synthesis v0 (`emit_wasm` variant registration) uses, so the two backends agree on
/// field identity. A UNIT constructor has no fields.
#[derive(Clone, Debug)]
pub struct VariantCaseLayout {
    pub ctor: almide_lang::intern::Sym,
    pub tag: u32,
    pub fields: Vec<(almide_lang::intern::Sym, Ty)>,
}