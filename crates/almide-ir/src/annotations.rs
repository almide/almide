use std::collections::{HashSet, HashMap, BTreeSet};
use crate::{VarId, IrExpr, ParamBorrow};

/// How a variable is stored at the Rust codegen level.
///
/// Each mutable binding falls into one of four categories, determined once
/// during program rendering and looked up at every read/write site.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VarStorage {
    /// Plain local variable (immutable let or mutable Copy-type var).
    Local,
    /// Local `var` of non-Copy type → `RcCow<T>` (Swift-style COW).
    RcCow,
}
// Module-global storage (Cell / RcRefCell / Const / Lazy) lives in
// `top_let_storage::TopLetStorage` since §4 — VarStorage is LOCALS-ONLY.

/// How a package fn's host face (the `pub fn` native code calls back, in the
/// host's std spelling) hands one param to the fn it wraps. Decided by
/// `HostFacePass` from the param's final borrow mode and type; the walker
/// spells the conversion it names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostFaceParam {
    /// The host's spelling is the fn's own (a fn value, a `&str`, a type with
    /// no list inside): passed through unchanged.
    Direct,
    /// An owned list of elements the host spells the same: the host `Vec`
    /// becomes the list without a per-element copy.
    OwnList,
    /// Owned: copied from the host shape into the fn's.
    OwnCopy,
    /// `&mut`: copied in, lent mutably, copied back into the host's value.
    MutCopyBack,
    /// A slice: its elements copied into a local list, lent as a slice.
    SliceCopy,
    /// Borrowed: copied into the fn's shape and lent.
    RefCopy,
}

/// The key a loop's facts are published under (`CodegenAnnotations::loop_appends`):
/// the address of the loop's head expression (a `while` condition, a `for`
/// iterable) in the IR the walker renders. Each head is its own boxed node, so
/// no two loops share one; the facts are published by the pipeline's last
/// pass, so no rewrite moves a head between the publication and the render.
pub type LoopKey = usize;

/// Annotations populated by Nanopass passes, read by the walker.
#[derive(Debug, Clone, Default)]
pub struct CodegenAnnotations {
    /// The standard native codegen meters the program's `fan.bounded` /
    /// `fan.race` / `fan.timeout` regions itself (#3673): `MeterChargePass`
    /// places the deterministic charges, and `MeteredRegionDelegatePass`
    /// leaves the regions in place. Set from `CodegenOptions` before the
    /// pipeline runs — the CLI chooses it when a region is outside the v1
    /// render's subset.
    pub meter_in_codegen: bool,
    /// `for` binders whose head `MeterChargePass` metered (#3673): the walker
    /// iterates `__almd_meter_iter(<iterable>)`, which charges every head
    /// evaluation, the exhausting one included.
    pub metered_loop_vars: HashSet<VarId>,
    /// Unified variable storage classification.
    /// Keyed by VarId for local vars (RcCow) and module vars with known ids.
    pub var_storage: HashMap<VarId, VarStorage>,
    /// Temps that must ALWAYS clone on use (CaptureClone's `__cap_*` clone
    /// bindings, LICM's `__licm_*` hoists) — marked by the PRODUCING pass via
    /// a VarId snapshot, replacing the name-prefix tests in CloneInsertion
    /// (the #486-class fragility: a rename scheme change silently broke
    /// classification with no gate).
    pub always_clone_vars: HashSet<VarId>,
    /// `for x in xs` binders the body only ever BORROWS (every occurrence
    /// sits directly under a shared `Borrow`, a `Member` read, or a `Clone`),
    /// so the Rust loop iterates `xs.iter()` and binds `x: &T` — no per-element
    /// copy at all (#1673). Decided by `CloneInsertionPass` after it has
    /// placed the body's clones and moves. A bare (moving) use, a `&mut`, a
    /// closure capture, a match on `x`, or a tuple binder keeps `.cloned()`.
    pub borrowed_loop_vars: HashSet<VarId>,
    /// Payload binders of a `match` whose subject is a by-reference param
    /// (a variant param the borrow pass keeps `&T`) or another such binder:
    /// Rust's default binding modes bind them `&T`. Decided by
    /// `BorrowLoweringPass`; the walker's box-pattern rewrite reads it to
    /// spell a borrowed subject's guards and move-outs through the reference.
    pub ref_binders: HashSet<VarId>,
    /// Every variable a `match` arm's guard reads. Published by
    /// `BorrowLoweringPass` from the final IR; the walker's box-pattern
    /// rewrite reads it to bind, inside the guard, the names a boxed nested
    /// pattern binds and the guard reads (#3414) — a binder is scoped to its
    /// own arm, so membership here means its arm's guard reads it.
    pub guard_read_vars: HashSet<VarId>,
    /// Binders of a str-view match's binding arms (#4296: `match &*x { "a"
    /// => .., other => .. }` binds `other: &str`) whose arm wants the binder
    /// as a value, or touches the subject's variable: the arm opens with its
    /// own owned copy, `let other: AlmideString = other.to_almide();`.
    /// Decided by `StrViewRebindPass` on the final IR; the walker spells it.
    pub str_view_owned_binders: HashSet<VarId>,
    /// Pattern binders of a recursive enum's boxed field: the Almide type is
    /// `T`, the Rust binding is `Box<T>`, and every read is a `Deref`.
    /// Decided by `BoxDerefPass`; `CaptureClonePass` reads it so a closure's
    /// capture binds the unboxed `T` its declared type promises (#3174).
    pub box_binders: HashSet<VarId>,
    /// First parameter of every iterator-chain step / collector lambda: the
    /// closure runs synchronously inside the chain and never escapes it, so
    /// it renders without `move` and borrows what it reads for the chain's
    /// duration. Decided by StreamFusion, which builds the chains. (A lambda
    /// at a callee's `&dyn Fn` slot, #2288, is the same kind of scope; the
    /// walker reads that one off the `Borrow` node `BorrowInsertion` spells
    /// around it, so a zero-param lambda needs no entry here.)
    pub borrowed_lambda_params: HashSet<VarId>,
    /// `let`-bound closures that are SCOPES (#3455): the closure cannot
    /// outlive its fn and only reads what it captures, so the bind is the
    /// non-`move` `&|..| ..` (`Borrow { Lambda }`) and the binder is a
    /// reference to it — calling it needs no `Rc` handle and no clone.
    /// Decided by BorrowInsertion (`commit_scoped_closures`).
    pub scope_closure_binders: HashSet<VarId>,
    /// List-field loops whose owned root is dead after the head evaluation.
    /// The body needs owned elements, so move them with into_iter rather than clone.
    pub consumed_loop_vars: HashSet<VarId>,
    /// `let r = <lit>..<e` binders whose EVERY read is a single-variable
    /// `for-in` head (#1857, the native twin of the wasm leg's #1400
    /// `range_counting_vars`). The walker binds them as a bare
    /// `std::ops::Range<i64>` and each head iterates `r.clone()` — two
    /// scalars, never a materialized `Vec<i64>`. Decided at pipeline end by
    /// `RangeCountingVarsPass`, so the set names exactly the shapes the
    /// walker renders. A read anywhere else (indexed, measured, passed, a
    /// tuple head) keeps the var on the materializing `range_expr` path.
    pub range_counting_vars: HashSet<VarId>,
    /// §4 Stage 1 — the unified top-let storage attribute, computed once by
    /// `TopLetStoragePass` and asserted equal to every legacy predicate by
    /// the walker-side agreement verifier. Stage 2 makes consumers read THIS
    /// and deletes the legacy sets above.
    pub globals: HashMap<VarId, crate::top_let_storage::GlobalInfo>,
    /// Synthetic cross-module use-site VarId → declaration VarId.
    pub global_alias: HashMap<VarId, VarId>,
    /// ONE init/eager order (declaration order, root then modules) — the
    /// vector both the native force loop and wasm `__init_globals` are
    /// meant to consume in stage 2 (C-007 by construction).
    pub global_init_order: Vec<VarId>,
    /// Variant case name -> the enum that declares it. Keyed by the BARE case
    /// name program-wide, so a name two enums share keeps only the last one
    /// registered: read it through the walker's `ctor_enum_for`, which asks
    /// `enum_cases` about the value's own type first.
    pub ctor_to_enum: HashMap<String, String>,
    /// Enum name -> its case names: every enum the program renders, keyed by
    /// the enum, so an enum whose cases another enum's same-named cases
    /// overwrote in `ctor_to_enum` is still known as an enum with those cases
    /// (#3176).
    pub enum_cases: HashMap<String, HashSet<String>>,
    /// (enum, case) -> the case's payload positions and declared types: a
    /// tuple payload's by index (`"0"`, `"1"`, the `boxed_fields` spelling), a
    /// record payload's by field name. The walker reads it to give a NESTED
    /// pattern the type of its position, so a case name two enums share is
    /// qualified by the enum the value has there (#3176).
    pub case_fields: HashMap<(String, String), Vec<(String, almide_lang::types::Ty)>>,
    pub anon_records: HashMap<Vec<String>, String>,
    /// Anon-record keys (sorted field names) whose struct has a closure (`Fn`)
    /// field — its generated struct derives `Clone` only (a closure is not
    /// `Debug`/`PartialEq`), like a `type`-declared record's `has_fn_fields` path.
    pub anon_records_with_fn: std::collections::HashSet<Vec<String>>,
    /// The declared record types a STRUCTURAL record can be, matched on field
    /// names AND types (#3189); each shape's label is its Rust struct name.
    pub named_records: crate::record_shape::RecordShapeIndex,
    /// Almide name → the runtime's reserved Rust spelling for every
    /// runtime-owned nominal type this program references (`Value` →
    /// `AlmideValue`, `HttpRequest` → `AlmideHttpRequest`, …), minus the names
    /// a user declaration claims. Computed by the walker's program setup from
    /// `walker/runtime_owned.rs`; read by every type / record-literal /
    /// pattern spelling site (#1821).
    pub runtime_owned_types: HashMap<String, String>,
    /// Post-flatten Rust type name -> the name the type was DECLARED with
    /// (`almide_rt_m_Cfg` -> `Cfg`), for every module type the link flatten
    /// renamed. The generated `AlmideRepr` impl prints THIS spelling, so a
    /// module record reprs as `Cfg { a: 1, b: 2 }` — the same bytes the
    /// entry program's `type Cfg` prints, and the same bytes wasm and the
    /// interp print (#1836, C-009). Keyed by the renamed name because the
    /// mangle is not invertible: `almide_rt_<mod>_<Type>` cannot be split
    /// back when either part carries an underscore. A root decl keeps its
    /// bare name and needs no entry. Populated by `mangle_qualified_type_names`.
    pub repr_names: HashMap<String, String>,
    /// Field count of each nominal record type (name → number of fields).
    /// Used to decide whether a record destructure pattern needs a trailing
    /// `..` to cover fields the user didn't name.
    pub record_field_counts: HashMap<String, usize>,
    pub recursive_enums: HashSet<String>,
    /// The `__rgn_` twin enums `RegionWindowPass` synthesized (#1991): the
    /// walker renders their recursive fields as `AlmideRgn<T>` handles into
    /// the prelude's bump arena instead of `Box<T>`, constructs them with
    /// `almide_rgn_alloc` instead of `Box::new`, and adds `impl Copy`. A
    /// subset of `recursive_enums` whenever the twin is recursive.
    pub region_enums: HashSet<String>,
    pub boxed_fields: HashSet<(String, String)>,
    /// `boxed_fields` keyed by (enum, case, field): the bare case name is
    /// shared by every enum declaring it (#3176).
    pub boxed_case_fields: HashSet<(String, String, String)>,
    /// (record type, field) for every field of a RECURSIVE record that names
    /// a cycle member (#4251): the field is an `AlmideBox`, read through a
    /// deref and built with `AlmideBox::new`. Keyed by the record's type name
    /// (the `Ty::Named` spelling a member access carries).
    pub boxed_record_fields: HashSet<(String, String)>,
    pub default_fields: HashMap<(String, String), IrExpr>,
    /// A record-payload case's field defaults keyed by (enum, case, field):
    /// `default_fields` keys a case by its bare name alone, so two modules'
    /// `| Leaf { .. }` shared one key and a literal of one was filled with
    /// the other's defaults (#3176). The walker reads this one whenever the
    /// literal's type names the enum.
    pub case_default_fields: HashMap<(String, String, String), IrExpr>,
    /// User-defined record/enum names whose generated Rust struct cannot
    /// derive `PartialEq` (a field transitively blocks equality — e.g.
    /// contains a Matrix or a function pointer).
    pub eq_blocked_types: HashSet<String>,
    /// User-defined record/enum names that transitively CONTAIN a function
    /// value (directly, in a container, or through another fn-blocked named
    /// type). Such a type lowers to `Rc<dyn Fn>` somewhere inside, so its
    /// struct/enum derives `Clone` only — no `Debug`, no `PartialEq`, no
    /// generated `AlmideRepr` impl. One level deep was #1674: a type
    /// containing a fn-carrying type still derived Debug and rustc refused
    /// the generated Rust.
    pub fn_blocked_types: HashSet<String>,
    /// Some module `var`'s type has room for a closure, so any fn may run one
    /// it was never handed.
    pub var_global_holds_fn: bool,
    /// User-defined record/enum names that transitively contain an
    /// `Rc`-backed value — a closure, or a `Bytes` / `Matrix` (`AlmideRcCow`).
    /// A value of one is neither `Send` nor `Sync`, so a top-level `let` of it
    /// cannot be a `static LazyLock` (#3287).
    pub rc_blocked_types: HashSet<String>,
    /// Record types ALL of whose generic params are phantom (declared but used
    /// by no field). Rust rejects an unused type param (`error[E0392]`), so the
    /// Rust struct is emitted WITHOUT generics and every `Ty::Named` reference to
    /// it drops its type args — the params carry no runtime data (codegen erases
    /// types), so `Tagged[String]` and `Tagged[Int]` share one representation,
    /// matching the wasm target which already erases them (#621). Construction
    /// and patterns are unaffected (struct literals carry no type args).
    pub phantom_param_structs: HashSet<String>,
    /// `Mutability::Var` locals that are captured-and-mutated by a closure. On the
    /// Rust target these are lowered to a shared `Rc<Cell<T>>` / `Rc<RefCell<T>>`
    /// cell (declaration, every read/write, and the closure capture go through the
    /// cell) so a mutation inside the closure is observed by the enclosing scope —
    /// a plain `move` closure would capture a *copy* and silently drop the mutation.
    /// (Closure v2, P3.)
    pub shared_mut_vars: HashSet<VarId>,
    /// A `mut` param a closure captures and the fn writes (#3154) is rebound
    /// at entry onto a `var` local that takes the shared-cell lowering: this
    /// maps that local to the param, so the walker renders its bind as the
    /// cell plus the guard that writes it back into the caller's place.
    pub mut_param_cells: HashMap<VarId, VarId>,
    /// Heap-typed function-local vars that are BOTH copy-aliased (some other live
    /// binding shares their heap value via `var b = a`, `let b = a`, `b = r.field`,
    /// an if/match arm, or a destructure element) AND mutated in place (IndexAssign,
    /// FieldAssign, ListSwap/Reverse/RotateLeft/CopySlice, or an in-place stdlib
    /// mutator like `list.push`/`bytes.put_u8`). Without a copy-on-write at the
    /// mutation, the sibling binding would observe the mutation — violating Almide's
    /// value semantics (RcCow doc, `lib.rs`). Populated by `AliasCowPass`.
    ///
    /// A `BTreeSet` (not `HashSet`) so iteration order is deterministic: the WASM
    /// emitter reads this to gate per-site COW, and a non-deterministic order could
    /// perturb emit and break the host-deterministic wasm32-vs-native byte gate.
    pub needs_cow: BTreeSet<VarId>,
    /// Bindings whose declared IR type is REAL (the postcondition gate verifies
    /// it) but whose Rust-side representation is a borrow the `Ty` system cannot
    /// spell (a TCO borrow-preserved `Bytes` param temp is `&Vec<u8>`): the
    /// walker renders their annotation as `_` and lets Rust infer. Replaces the
    /// old smuggle of `Ty::Unknown` through the temp's type, which the
    /// ConcretizeTypes postcondition rightly refuses. Populated by
    /// `TailCallOptPass`.
    pub infer_binding_tys: BTreeSet<VarId>,
    /// Bindings declared without a value (`let mut r: T;`) and assigned on
    /// every path before they are read — the TCO loop's result variable, whose
    /// every exit assigns it and then `break`s. rustc's definite-initialisation
    /// check proves the assignment, so the binding needs no default value of
    /// `T` and the rewrite applies to every return type (a record, a variant, a
    /// `Set`, `Bytes`, …). The IR value is an unspanned `Hole` the walker never
    /// renders. Populated by `TailCallOptPass`.
    pub deferred_init: BTreeSet<VarId>,
    /// TCO loop params whose clone/move decisions the `TailCallOptPass` made
    /// ITSELF: every consuming read in the rewritten loop body is either
    /// explicitly `Clone`-wrapped by the pass or a deliberate bare move at a
    /// read the pass proved dead afterwards (the accumulator's last read
    /// before its reassignment / the base case's read before `break`).
    /// `CloneInsertionPass` must skip these ids entirely — its blanket
    /// inside-a-loop-always-clone rule is what made every tail-recursive
    /// list/string accumulator O(n²) on native while the wasm renderer's
    /// in-place reuse ran O(n) (the nightly Hang-divergence class, seed
    /// 1785824938231857375 index 303). rustc's borrow checker verifies every
    /// bare move: a wrong decision here is a LOUD E0382/E0505 codegen bug,
    /// never a silent wrong value.
    pub tco_owned_params: HashSet<VarId>,
    /// Every fn param's final borrow mode, by var (#2186): the ONE table the
    /// walker consults where a param's mode still decides a statement's
    /// spelling — a reassignment THROUGH a `&mut` param is `*p = v`. Published
    /// by `BorrowLoweringPass` after TCO has forced its loop params owned, so
    /// the modes are the ones the signatures render with.
    pub param_borrows: HashMap<VarId, ParamBorrow>,
    /// The `fan { … }` blocks whose arms run inline on the calling thread,
    /// by source span (#3459): an arm captures an `Rc`-backed value (a
    /// closure, a `Bytes` / `Matrix`), which cannot move onto a spawned
    /// thread. Published by `FanLoweringPass`. A span shared by two fans (two
    /// monomorphic copies, two modules) runs both inline, which is the
    /// sequential evaluation and only gives up the overlap.
    pub inline_fans: HashSet<(usize, usize, usize)>,
    /// The module fn each minted call symbol names (`almide_rt_env_set` ->
    /// (`env`, `set`)), recorded where the symbol is minted — ResolveCalls'
    /// bundled-stdlib rename and StdlibLowering's intra-module rename — so a
    /// later reader asks the fn's own declaration (`@ordered`, its body)
    /// instead of reconstructing the module from the spelling.
    pub minted_call_symbols: HashMap<almide_base::intern::Sym, (almide_base::intern::Sym, almide_base::intern::Sym)>,
    /// The list vars a loop appends one element to by a whole statement, each
    /// with its number of append statements, in order of first append (#4906).
    /// Published by `LoopAppendersPass` (last of all) for a loop holding no
    /// closure; the walker gives the first one whose every mention in the
    /// rendered loop is such an append an appender that keeps its length local.
    pub loop_appends: HashMap<LoopKey, Vec<(VarId, usize)>>,
    /// Every fn param's host-face conversion, by var. Published by
    /// `HostFacePass` from the final param modes; the walker spells it.
    pub host_face_params: HashMap<VarId, HostFaceParam>,
}

impl CodegenAnnotations {
    /// Is field `field` of a value typed `ty` an `AlmideBox` — a field closing
    /// a recursive record's cycle (#4251)? A structurally typed value (an
    /// unannotated `let c = { .. }`) is the declared record its shape renders
    /// as — the `named_records` label its literal and binding spell. The ONE
    /// answer the walker's literal/member rendering and `BoxTakeLowering`'s
    /// place decision share.
    pub fn record_field_is_boxed(&self, ty: &almide_lang::types::Ty, field: &str) -> bool {
        use almide_lang::types::Ty;
        let boxed = |n: &str| self.boxed_record_fields.contains(&(n.to_string(), field.to_string()));
        match ty {
            Ty::Named(n, _) => boxed(n.as_str()),
            Ty::Record { fields } | Ty::OpenRecord { fields } =>
                self.named_records.label_for(fields).is_some_and(|n| boxed(&n)),
            _ => false,
        }
    }

    /// Look up the storage mode for a variable. Checks VarId first (precise),
    /// then falls back to uppercased name for cross-module synthetic refs only.
    pub fn get_var_storage(&self, var: &VarId) -> VarStorage {
        self.var_storage.get(var).copied().unwrap_or(VarStorage::Local)
    }

    pub fn is_rc_cow(&self, var: &VarId) -> bool {
        matches!(self.var_storage.get(var), Some(VarStorage::RcCow))
    }

    /// True if `var` is a closure-captured mutable local lowered to a shared cell
    /// (`Rc<Cell<T>>`/`Rc<RefCell<T>>`) on the Rust target. (Closure v2, P3.)
    pub fn is_shared_mut(&self, var: &VarId) -> bool {
        self.shared_mut_vars.contains(var)
    }

    /// True if `var` is a copy-aliased, in-place-mutated heap local that needs a
    /// copy-on-write at its mutation sites to preserve value semantics. (AliasCowPass.)
    pub fn needs_cow(&self, var: &VarId) -> bool {
        self.needs_cow.contains(var)
    }

    /// True if `var`'s binding must render its type annotation as `_` on the
    /// Rust target (the runtime representation is a borrow the `Ty` system
    /// cannot spell). The IR type stays real. (TailCallOptPass.)
    pub fn is_infer_binding(&self, var: &VarId) -> bool {
        self.infer_binding_tys.contains(var)
    }

    /// True if `var` is declared without a value and assigned before every
    /// read (see [`Self::deferred_init`]). (TailCallOptPass.)
    pub fn is_deferred_init(&self, var: &VarId) -> bool {
        self.deferred_init.contains(var)
    }

    /// The key [`Self::inline_fans`] is indexed by.
    pub fn fan_key(span: almide_base::span::Span) -> (usize, usize, usize) {
        (span.line, span.col, span.end_col)
    }

    /// True if the fan at `span` runs its arms inline (#3459).
    pub fn is_inline_fan(&self, span: Option<almide_base::span::Span>) -> bool {
        span.is_some_and(|s| self.inline_fans.contains(&Self::fan_key(s)))
    }

    /// The key [`Self::loop_appends`] is indexed by, for the loop headed by `head`.
    pub fn loop_key(head: &IrExpr) -> LoopKey {
        head as *const IrExpr as usize
    }

    /// Alias-resolved global lookup — the ONLY way stage-2 consumers are
    /// meant to ask "is this VarId a module global, and how is it stored?".
    pub fn global(&self, id: VarId) -> Option<&crate::top_let_storage::GlobalInfo> {
        let decl = self.global_alias.get(&id).copied().unwrap_or(id);
        self.globals.get(&decl)
    }
}
