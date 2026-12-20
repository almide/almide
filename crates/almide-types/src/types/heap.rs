use super::Ty;

/// Heap-managed types (need refcount: `Alloc`/`Dup`/`Drop`) vs `Copy` scalars.
///
/// The match is exhaustive WITHOUT a wildcard, deliberately: a new `Ty` variant
/// must be classified here before the workspace compiles, so it can never be
/// classified by omission — in either direction. (The previous form was a
/// scalar blacklist, which silently called every new variant "heap"; safe, but
/// silent, and the silence is how the copies drifted.)
pub fn is_heap_ty(ty: &Ty) -> bool {
    match ty {
        Ty::Int
        | Ty::Int8
        | Ty::Int16
        | Ty::Int32
        | Ty::Int64
        | Ty::UInt8
        | Ty::UInt16
        | Ty::UInt32
        | Ty::UInt64
        | Ty::Float
        | Ty::Float32
        | Ty::Float64
        | Ty::Bool
        | Ty::Unit
        | Ty::Never
        | Ty::RawPtr
        | Ty::ConstParam { .. }
        | Ty::ConstValue { .. } => false,
        Ty::String
        | Ty::Bytes
        | Ty::Buf
        | Ty::Span
        | Ty::Mem
        | Ty::Matrix
        | Ty::Applied(..)
        | Ty::Record { .. }
        | Ty::OpenRecord { .. }
        | Ty::Variant { .. }
        | Ty::Fn { .. }
        | Ty::Tuple(..)
        | Ty::Named(..)
        | Ty::Union(..)
        | Ty::TypeVar(..)
        | Ty::Unknown => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::intern::sym;

    #[test]
    fn the_scalar_and_heap_classification_is_pinned() {
        use super::super::constructor::TypeConstructorId as TC;
        let scalars = [
            Ty::Int,
            Ty::Int8,
            Ty::Int16,
            Ty::Int32,
            Ty::Int64,
            Ty::UInt8,
            Ty::UInt16,
            Ty::UInt32,
            Ty::UInt64,
            Ty::Float,
            Ty::Float32,
            Ty::Float64,
            Ty::Bool,
            Ty::Unit,
            Ty::Never,
            Ty::RawPtr,
            Ty::ConstParam { name: sym("N"), ty: Box::new(Ty::Int) },
            Ty::ConstValue { ty: Box::new(Ty::Int), value: 3 },
        ];
        for t in &scalars {
            assert!(!is_heap_ty(t), "{t:?} is a Copy scalar");
        }
        let heaps = [
            Ty::String,
            Ty::Bytes,
            Ty::Matrix,
            Ty::Applied(TC::List, vec![Ty::Int].into()),
            Ty::Record { fields: vec![(sym("x"), Ty::Int)] },
            Ty::OpenRecord { fields: vec![(sym("x"), Ty::Int)] },
            Ty::Variant { name: sym("V"), cases: vec![] },
            Ty::Fn { is_effect: false, params: vec![], ret: Box::new(Ty::Unit) },
            Ty::Tuple(vec![Ty::Int, Ty::Bool].into()),
            Ty::Named(sym("P"), Default::default()),
            Ty::Union(vec![Ty::Int, Ty::String].into()),
            Ty::TypeVar(sym("T")),
            Ty::Unknown,
        ];
        for t in &heaps {
            assert!(is_heap_ty(t), "{t:?} is a refcounted heap block");
        }
    }
}
