use almide_mir::lower::WallShape;

const KNOWN_SHAPES: &[WallShape] = &[
    WallShape::WhileHeapAccumulator,
    WallShape::HeapResultBind,
    WallShape::VariantValueMatch,
    WallShape::CallArgument,
    WallShape::TailExtraction,
];

#[test]
fn every_known_shape_carries_headline_and_rewrite_hint() {
    for shape in KNOWN_SHAPES {
        assert!(
            shape.headline().is_some(),
            "{shape:?} has no headline — the CLI would fall back to the raw reason"
        );
        assert!(
            shape.rewrite_hint().is_some(),
            "{shape:?} has no rewrite hint — the wall would offer no way forward"
        );
    }
}

#[test]
fn other_carries_neither_text() {
    assert_eq!(WallShape::Other.headline(), None);
    assert_eq!(WallShape::Other.rewrite_hint(), None);
}

#[test]
fn shape_survives_construction_and_nesting() {
    let span = almide_ir::Span {
        line: 3,
        col: 5,
        end_col: 8,
    };
    let inner = almide_mir::lower::LowerError::shaped(
        Some(span),
        WallShape::WhileHeapAccumulator,
        "while body with a heap-accumulator reassignment",
    );
    let wrapped = almide_mir::lower::LowerError::shaped(
        inner.span(),
        inner.shape(),
        format!("main is outside the MIR-lowering subset: {inner}"),
    );
    assert_eq!(wrapped.span(), Some(span));
    assert_eq!(wrapped.shape(), WallShape::WhileHeapAccumulator);
    let at = almide_mir::lower::LowerError::at(Some(span), "reason");
    assert_eq!(at.shape(), WallShape::Other);
    assert_eq!(at.span(), Some(span));
    let spanless = almide_mir::lower::LowerError::at(None, "reason");
    assert_eq!(spanless.shape(), WallShape::Other);
    assert_eq!(spanless.span(), None);
}
