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
use super::pass_as_binder_split::AsBinderSplitPass;
use super::pass_own_place_operands::OwnPlaceOperandsPass;
use super::pass_cell_place_operands::CellPlaceOperandsPass;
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
    match target {
        Target::Rust => {
            Pipeline::new()
                .add(OwnPlaceOperandsPass)
                .add(UnifyVarTablesPass)
                .add(ListPatternLoweringPass)
                .add(AsBinderSplitPass)
                .add(LambdaTypeResolvePass)
                .add(ConcretizeTypesPass)
                .add(MeteredRegionDelegatePass)
                .add(MeterChargePass)
                .add(PatternLiteralGuardPass)
                .add(ResolveCallsPass)
                .add(RegionWindowPass)
                .add(BoxDerefPass)
                .add(LICMPass)
                .add(EggSaturationPass)
                .add(MatrixShapeSpecPass)
                .add(ConstFoldPass)
                .add(IntrinsicLoweringPass)
                .add(StreamFusionPass)
        .add(BorrowInsertionPass)
        .add(OwnedSourceHoistPass)
        .add(TailCallOptPass)
        .add(CaptureClonePass)
        .add(CloneInsertionPass)
        .add(ChainSourceBorrowPass)
        .add(MatchSubjectPass)
        .add(EffectInferencePass)
        .add(StdlibLoweringPass)
        .add(ResultPropagationPass)
        .add(BuiltinLoweringPass)
        .add(DecodeSlotHintPass)
        .add(DecodeErrFramePass)
                .add(PeepholePass)
                .add(RustLoweringPass)
                .add(FanLoweringPass)
                .add(NormalizeRuntimeCallsPass)
                .add(IrLinkFlattenPass)
                .add(SharedCellBorrowPass)
                .add(VarStoragePass)
                .add(RangeCountingVarsPass)
                .add(TopLetStoragePass)
                .add(CellPlaceOperandsPass)
                .add(BorrowLoweringPass)
                .add(SliceBindersPass)
                .add(StrMapKeyPass)
                .add(ThreadShareMarksPass)
                .add(InstanceFactoryPass)
                .add(BoxTakeLoweringPass)
                .add(StrViewRebindPass)
                .add(HostFacePass)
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
