use crate::{MirFunction, Op, ValueId};

/// Where a function's `Dup`s come from — the reason it is not affine-shaped.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AffineShape {
    /// `Dup`s of a borrowed heap PARAM. The v1 calling convention lends params,
    /// so a body that returns, stores or consumes one must acquire its own
    /// reference — a boundary cost, not sharing the body chose.
    pub param_dups: Vec<ValueId>,
    /// `Dup`s of a value the body itself owns: a heap value used again while
    /// still live (the sharing an affine type system would reject).
    pub local_dups: Vec<ValueId>,
    /// Whether the body holds any heap object at all: a heap param, or a +1
    /// source the ownership certificate counts (an allocation, a list literal,
    /// a heap-returning call). A heap-free body is affine-shaped trivially —
    /// it has nothing to `Dup` — so a census reports it apart.
    pub touches_heap: bool,
}

impl AffineShape {
    /// No `Dup` at all: every heap object has one owner at every point.
    pub fn is_affine(&self) -> bool {
        self.param_dups.is_empty() && self.local_dups.is_empty()
    }
}

/// Classify one lowered function. Each `Dup` is attributed to its SOURCE value:
/// a param's value id is a param dup, anything else a local dup.
pub fn affine_shape(func: &MirFunction) -> AffineShape {
    let mut shape = AffineShape {
        touches_heap: func.params.iter().any(|p| p.repr.is_heap()),
        ..AffineShape::default()
    };
    for op in &func.ops {
        if let Op::Dup { src, .. } = op {
            if func.params.iter().any(|p| p.value == *src) {
                shape.param_dups.push(*src);
            } else {
                shape.local_dups.push(*src);
            }
        }
        shape.touches_heap |= mints_heap_object(op);
    }
    shape
}

fn mints_heap_object(op: &Op) -> bool {
    match op {
        Op::Alloc { .. } | Op::ListLit { .. } => true,
        Op::Call { dst: Some(_), result: Some(r), .. }
        | Op::CallFn { dst: Some(_), result: Some(r), .. }
        | Op::CallIndirect { dst: Some(_), result: Some(r), .. }
        | Op::CallImport { dst: Some(_), result: Some(r), .. } => r.is_heap(),
        _ => false,
    }
}
