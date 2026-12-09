//! Target configuration: defines which passes and templates each target uses.
//!
//! Adding a new target = implement this module:
//! 1. Create templates in crates/almide-codegen/templates/<target>.toml
//! 2. Select which Nanopass passes to enable
//! 3. Implement any target-specific passes
//!
//! Target addition cost (estimated):
//! - GC language (Python, TS): ~500 LOC (no borrow/clone passes)
//! - Ownership language (Rust, Go): ~800 LOC (need borrow analysis)

use super::pass::{
    BorrowInsertionPass, FanLoweringPass, Pipeline, Target,
};
use super::pass_box_deref::BoxDerefPass;
use super::pass_capture_clone::CaptureClonePass;
use super::pass_shared_cell_borrow::SharedCellBorrowPass;
use super::pass_clone::CloneInsertionPass;
use super::pass_builtin_lowering::BuiltinLoweringPass;
use super::pass_decode_slot_hint::DecodeSlotHintPass;
use super::pass_decode_err_frame::DecodeErrFramePass;
use super::pass_result_propagation::ResultPropagationPass;
use super::pass_intrinsic_lowering::IntrinsicLoweringPass;
use super::pass_normalize_runtime_calls::NormalizeRuntimeCallsPass;
use super::pass_stdlib_lowering::StdlibLoweringPass;
use super::pass_stream_fusion::StreamFusionPass;
use super::pass_chain_source_borrow::ChainSourceBorrowPass;
use super::pass_match_subject::MatchSubjectPass;
use super::pass_pattern_literal_guard::PatternLiteralGuardPass;
use super::pass_effect_inference::EffectInferencePass;
use super::pass_tco::TailCallOptPass;
use super::pass_owned_source_hoist::OwnedSourceHoistPass;
use super::pass_licm::LICMPass;
use super::pass_peephole::PeepholePass;
use super::pass_range_counting::RangeCountingVarsPass;
use super::pass_str_view_rebind::StrViewRebindPass;
use super::pass_host_faces::HostFacePass;
use super::pass_loop_appenders::LoopAppendersPass;
use super::pass_metered_region_delegate::MeteredRegionDelegatePass;
use super::pass_meter_charge::MeterChargePass;
use super::pass_egg_saturation::EggSaturationPass;
use super::pass_matrix_shape_spec::MatrixShapeSpecPass;
use super::pass_const_fold::ConstFoldPass;
use super::pass_rust_lowering::RustLoweringPass;
use super::pass_lambda_type_resolve::LambdaTypeResolvePass;
use super::pass_concretize_types::ConcretizeTypesPass;
use super::pass_resolve_calls::ResolveCallsPass;
use super::pass_region_window::RegionWindowPass;
use super::pass_list_pattern::ListPatternLoweringPass;
use super::pass_own_place_operands::OwnPlaceOperandsPass;
use super::pass_unify_var_tables::UnifyVarTablesPass;
use super::pass_top_let_storage::TopLetStoragePass;
use super::pass_var_storage::VarStoragePass;
use super::pass_borrow_lowering::BorrowLoweringPass;
use super::pass_slice_binders::SliceBindersPass;
use super::pass_str_map_key::StrMapKeyPass;
use super::pass_thread_share::ThreadShareMarksPass;
use super::pass_instance_factory::InstanceFactoryPass;
use super::pass_box_take::BoxTakeLoweringPass;
use super::pass_ir_link_flatten::IrLinkFlattenPass;
use super::template::TemplateSet;

/// Full configuration for a codegen target.
pub struct TargetConfig {
    pub target: Target,
    pub pipeline: Pipeline,
    pub templates: TemplateSet,
}

/// Build the pipeline and templates for a target.
pub fn configure(target: Target) -> TargetConfig {
    let pipeline = build_pipeline(target);
    let templates = build_templates(target);
    TargetConfig {
        target,
        pipeline,
        templates,
    }
}

/// Every pass name a target's pipeline declares, over every target — what
/// `ALMIDE_SKIP_PASS` names are read against (a name valid for one target is
/// not refused when another target's pipeline runs).
pub fn every_pass_name() -> Vec<String> {
    [Target::Rust, Target::Wgsl].into_iter().flat_map(|t| build_pipeline(t).pass_names()).collect()
}

fn build_pipeline(target: Target) -> Pipeline {
    // Stage 1 egg flip landed: `EggSaturationPass` is the fusion driver
    // for matrix chains. The imperative `MatrixFusionPass` was retired
    // with it; list-combinator fusion is `StreamFusionPass` (#2045,
    // after StdlibLowering — the egg list rules composed lambdas by
    // substitution and duplicated callback side effects, so the list
    // arm of the saturation target is off). The `fma / fma3` legacy optimisations
    // the imperative matrix pass also handled are not yet ported
    // to egg; they were performance-only (no spec depends on
    // them) and are earmarked for Stage 4's profile-guided cost
    // function.
    match target {
        Target::Rust => {
            Pipeline::new()
                // #5024: an operand of `m[k] = v` that can write `m` is bound
                // before the write (the IR's own-place rule, #5018). Before
                // the var tables merge: it allocates in the module's table.
                .add(OwnPlaceOperandsPass)
                // Merge every `IrModule.var_table` into `program.var_table` up
                // front so downstream passes see a single unified table.
                // See `active/var-table-unification.md`.
                .add(UnifyVarTablesPass)
                // ListPatternLowering: desugar list patterns to if/else before any other pass
                .add(ListPatternLoweringPass)
                // LambdaTypeResolve runs FIRST (before ResolveCalls /
                // IntrinsicLowering) so that `CallTarget::Module { list, fold }`
                // is still present. Both `ResolveCalls` (bundled stdlib →
                // `Named { almide_rt_... }`) and `IntrinsicLowering` (→
                // `RuntimeCall`) rewrite the target; after either, the
                // `resolve_call_lambdas` helper can't recognise the
                // stdlib method any more, which leaves closure params
                // as `TypeVar` and breaks `MatchSubject` on
                // string-folding lambdas. (#559: this is the SOLE
                // LambdaTypeResolvePass in the Rust pipeline — the stale
                // "a second invocation runs later" note was removed; the
                // Wgsl/Wasm arms have their own single invocation.)
                .add(LambdaTypeResolvePass)
                .add(ConcretizeTypesPass)
                // #3669: a metered region becomes a delegate into the
                // v1-rendered region module the CLI links in.
                .add(MeteredRegionDelegatePass)
                // #3673: or, when the CLI asks for it, this codegen meters
                // the regions itself (the delegate pass then stands aside).
                .add(MeterChargePass)
                // Hoist payload-nested string literals (`ok("x")`, `Word("hi")`)
                // into Bind + `==` guards BEFORE MatchSubject so the as_deref /
                // &* subject deref only ever sees top-level / already-handled
                // literals — one reconciliation path per literal. Runs after
                // ConcretizeTypes so the literal/payload type is resolved.
                .add(PatternLiteralGuardPass)
                // Verify all user-module calls resolve to known IrFunctions.
                .add(ResolveCallsPass)
                // RegionWindow (#1991): `consume(produce(scalars))` sites run
                // over `__rgn_` twins in a bump arena. After ResolveCalls
                // (reads its call spelling), before BoxDeref (the twin enums
                // must be in the recursive-enum set it computes).
                .add(RegionWindowPass)
                // BoxDeref: insert Deref IR nodes for Box'd pattern vars (before CloneInsertion)
                .add(BoxDerefPass)
                // LICM: hoist loop-invariant expressions before loops
                .add(LICMPass)
                // Equality-saturation fusion: matrix + list combinators.
                // Single driver, lifted from `stdlib/matrix.almd` + list rules.
                .add(EggSaturationPass)
                // MatrixShapeSpec: unroll small-shape matmuls inline before
                // the stdlib lowering pass turns them into `InlineRust`
                // blobs that no longer carry structural info.
                .add(MatrixShapeSpecPass)
                // Clean up arithmetic on numeric literals (e.g. (kb * -1.0) → -kb)
                .add(ConstFoldPass)
                // @intrinsic(symbol) → RuntimeCall must run BEFORE
                // BorrowInsertion so the subsequent pass can look up the
                // borrow signature by the mangled runtime symbol
                // (`almide_rt_<m>_<f>`) and wrap args with the right
                // Borrow IR node. BorrowInsertion's signature table is
                // seeded from bundled `@intrinsic` declarations at
                // `infer_borrow_signatures` entry.
                .add(IntrinsicLoweringPass)
                // StreamFusion: `RuntimeCall { almide_rt_list_* }` with a
                // lambda literal → `IterChain`, BEFORE BorrowInsertion. A
                // callback the chain inlines is a closure that will not
                // exist; erased here, the borrow / capture-clone / clone
                // passes see a chain step as the scope it renders as, and
                // a `&T` param the step only reads stays `&T` (#2278).
                .add(StreamFusionPass)
        .add(BorrowInsertionPass)
        // OwnedSourceHoist (#3519): `list.slice(xs, 1, list.len(xs))` binds
        // its scalar later arguments first, so the source can be the call's
        // last read — before the two passes that decide its move.
        .add(OwnedSourceHoistPass)
        // TCO: convert self-recursive tail calls to loops AFTER BorrowInsertion
        // (so that param types are already finalized — avoids String/&str mismatch)
        .add(TailCallOptPass)
        .add(CaptureClonePass)
        .add(CloneInsertionPass)
        // The dead `Clone` on an enumerate-adapted chain source → a borrow.
        .add(ChainSourceBorrowPass)
        // Match subject transforms: String → .as_str(), Option<String> → .as_deref()
        .add(MatchSubjectPass)
        // Analysis passes (before lowering, while Module calls still visible)
        .add(EffectInferencePass)
        // Semantic lowering (order matters!)
        // 1. Stdlib first: Module calls → Named calls with arg decoration
        .add(StdlibLoweringPass)
        // 2. ResultPropagation: insert Try (?) for effect fn calls
        .add(ResultPropagationPass)
        // 3. Builtin last: Named calls (assert_eq, println, etc.) → RustMacro
        .add(BuiltinLoweringPass)
        // DecodeSlotHint (#1679): a derived `T.decode`'s borrowed field
        // lookups carry their declaration index. After BuiltinLowering
        // (the codec reroutes are final), before NormalizeRuntimeCalls.
        .add(DecodeSlotHintPass)
        // DecodeErrFrame (#2050): a derived decode's per-field error frame
        // becomes `.map_err(..)` on the field's own result — the success
        // path is a plain `?`. After BuiltinLowering (so after
        // BorrowInsertion: the lookups inside the frame keep their
        // borrow decoration), before NormalizeRuntimeCalls.
        .add(DecodeErrFramePass)
        // Peephole: swap/reverse/rotate/copy → specialized IR nodes
                .add(PeepholePass)
                // Rust-specific: push optimization, borrow index lift
                .add(RustLoweringPass)
                // Shared passes
                .add(FanLoweringPass)
                // Final normalization: collapse legacy `Named { "almide_rt_*" }`
                // into `RuntimeCall { symbol }`. Establishes the walker
                // invariant `Named.name does NOT start with "almide_rt_"`.
                .add(NormalizeRuntimeCallsPass)
                // Final: flatten modules into root (after UnifyVarTables)
                .add(IrLinkFlattenPass)
                // Borrow captured cells in place for statement-proven-safe
                // reads (#1143). Runs after flatten (all fns in root) and
                // after every Borrow-shaping pass, so it sees final call
                // and borrow forms.
                .add(SharedCellBorrowPass)
                // VarStorage (#2186): which non-Copy `var` locals a closure
                // captures and so live in an `AlmideRcCow`. After every pass
                // that adds or renames a capture (CaptureClone's `__cap_*`
                // binds, the flatten) — the walker only reads the verdict.
                .add(VarStoragePass)
                // #1857: `let`-bound ranges read ONLY as for-in heads stay a
                // bare `Range<i64>` (the wasm leg's #1400 counting loop, for
                // the v3 fallback). Last, so the set names the final IR.
                .add(RangeCountingVarsPass)
                // §4 Stage 1: compute the unified top-let storage attribute
                // at pipeline end (VarIds final, modules flattened); the
                // walker asserts every legacy predicate agrees with it.
                .add(TopLetStoragePass)
                // BorrowLowering (#2186): every borrow / clone / owning read
                // of a by-reference param takes its final IR spelling, and
                // `param_borrows` is published. Last of all — after every
                // pass that shapes or reads a `Borrow`, and after the top-let
                // storage attribute it consults; the walker renders what it
                // sees.
                .add(BorrowLoweringPass)
                // Substring binders that are only read become `&str` slices
                // of the subject (`split_once` / `strip_prefix` /
                // `strip_suffix`'s `_ref` twins) — reads the final spellings.
                .add(SliceBindersPass)
                // A String-keyed `map.set` / `map.upsert` whose key is
                // `k.to_string()` takes `k` borrowed (copied on insert only).
                .add(StrMapKeyPass)
                // ADR-0013: every variable a fan arm or a thread-crossing
                // runtime call reaches is marked shared before the threads
                // start — spelled as an `InlineRust` block on the final IR,
                // after every pass that reads a variable occurrence.
                .add(ThreadShareMarksPass)
                // ADR-0020 §5.5: a served app's expression is written a
                // second time as the factory a worker thread builds its own
                // instance from — a copy of the final spelling, so after
                // every pass that settles one and before the passes keyed
                // on a node of the final IR.
                .add(InstanceFactoryPass)
                // #4251/#4252: a recursive type's boxed field is an
                // `AlmideBox`; each read of one becomes a place or a move —
                // last, on the final ownership spelling.
                .add(BoxTakeLoweringPass)
                // #4296: which binding arms of a str-view match own their
                // binder — read off the final arm bodies, so last of all.
                .add(StrViewRebindPass)
                // A package fn's host face: how each param crosses it, from
                // the final param modes — the walker spells the copy.
                .add(HostFacePass)
                // #4906: which lists each loop only appends to, keyed by the
                // loop head's address in the final IR — so last of all.
                .add(LoopAppendersPass)
        }

        Target::Wgsl => Pipeline::new()
            .add(UnifyVarTablesPass)
            .add(LambdaTypeResolvePass)
            .add(ConcretizeTypesPass)
            .add(FanLoweringPass),
    }
}

fn build_templates(target: Target) -> TemplateSet {
    match target {
        Target::Rust => super::template::rust_templates(),
        Target::Wgsl => TemplateSet::new("wgsl"),
    }
}
