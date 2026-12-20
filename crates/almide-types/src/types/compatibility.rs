use super::{names_match, Ty, TypeConstructorId};

impl Ty {
    /// Check if two types are compatible (Unknown and Never match everything)
    pub fn compatible(&self, other: &Ty) -> bool {
        if *self == Ty::Unknown || *other == Ty::Unknown
            || *self == Ty::Never || *other == Ty::Never {
            return true;
        }
        if matches!(self, Ty::TypeVar(_)) || matches!(other, Ty::TypeVar(_)) {
            return true;
        }
        if let Some(r) = Self::compatible_numeric(self, other) {
            return r;
        }
        match (self, other) {
            (Ty::String, Ty::String) => true,
            (Ty::Bool, Ty::Bool) => true,
            (Ty::Unit, Ty::Unit) => true,
            (Ty::Bytes, Ty::Bytes) => true,
            (Ty::Buf, Ty::Buf) => true,
            (Ty::Mem, Ty::Mem) => true,
            (Ty::Span, Ty::Span) => true,
            (Ty::RawPtr, Ty::RawPtr) => true,
            (Ty::Matrix, Ty::Matrix) => true,
            (Ty::Matrix, Ty::Applied(TypeConstructorId::Matrix, _))
            | (Ty::Applied(TypeConstructorId::Matrix, _), Ty::Matrix) => {
                Self::compatible_matrix_bridge(self, other)
            }
            (Ty::Applied(id1, args1), Ty::Applied(id2, args2)) if id1 == id2 && args1.len() == args2.len() => {
                args1.iter().zip(args2.iter()).all(|(a, b)| a.compatible(b))
            }
            _ => Self::compatible_structural(self, other),
        }
    }

    fn compatible_matrix_bridge(a: &Ty, b: &Ty) -> bool {
        match (a, b) {
            (Ty::Matrix, Ty::Applied(TypeConstructorId::Matrix, _)) => true,
            (Ty::Applied(TypeConstructorId::Matrix, args), Ty::Matrix) => {
                args.len() == 1 && matches!(args[0], Ty::Float | Ty::Float64)
            }
            _ => false,
        }
    }

    fn compatible_structural(a: &Ty, b: &Ty) -> bool {
        match (a, b) {
            (Ty::Named(a, _), Ty::Named(b, _)) => names_match(*a, *b),
            (Ty::Variant { name: a, .. }, Ty::Variant { name: b, .. }) => names_match(*a, *b),
            (Ty::Named(a, _), Ty::Variant { name: b, .. }) => names_match(*a, *b),
            (Ty::Variant { name: a, .. }, Ty::Named(b, _)) => names_match(*a, *b),
            (
                Ty::Fn { params: p1, ret: r1, is_effect: _ },
                Ty::Fn { params: p2, ret: r2, is_effect: _ },
            ) => {
                p1.len() == p2.len()
                    && p1.iter().zip(p2.iter()).all(|(a, b)| a.compatible(b))
                    && r1.compatible(r2)
            }
            (Ty::Record { fields: f1 }, Ty::Record { fields: f2 }) => {
                f1.len() == f2.len()
                    && f1.iter().all(|(n1, t1)| f2.iter().any(|(n2, t2)| n1 == n2 && t1.compatible(t2)))
            }
            (Ty::OpenRecord { fields: required }, Ty::Record { fields: actual })
            | (Ty::OpenRecord { fields: required }, Ty::OpenRecord { fields: actual }) => {
                required.iter().all(|(n1, t1)| actual.iter().any(|(n2, t2)| n1 == n2 && t1.compatible(t2)))
            }
            (Ty::Record { .. }, Ty::OpenRecord { .. }) => {
                false
            }
            (Ty::Tuple(a), Ty::Tuple(b)) => {
                a.len() == b.len() && a.iter().zip(b.iter()).all(|(x, y)| x.compatible(y))
            }
            (Ty::Named(_, _), Ty::Record { .. }) | (Ty::Record { .. }, Ty::Named(_, _)) => true,
            (Ty::Union(members), other) => members.iter().any(|m| m.compatible(other)),
            (other, Ty::Union(members)) => members.iter().any(|m| other.compatible(m)),
            _ => false,
        }
    }

    fn compatible_numeric(a: &Ty, b: &Ty) -> Option<bool> {
        Self::compatible_numeric_exact(a, b).or_else(|| Self::compatible_numeric_coerce(a, b))
    }

    fn compatible_numeric_exact(a: &Ty, b: &Ty) -> Option<bool> {
        Some(match (a, b) {
            (Ty::Int, Ty::Int) => true,
            (Ty::Float, Ty::Float) => true,
            (Ty::Int8, Ty::Int8) => true,
            (Ty::Int16, Ty::Int16) => true,
            (Ty::Int32, Ty::Int32) => true,
            (Ty::Int64, Ty::Int64) => true,
            (Ty::UInt8, Ty::UInt8) => true,
            (Ty::UInt16, Ty::UInt16) => true,
            (Ty::UInt32, Ty::UInt32) => true,
            (Ty::UInt64, Ty::UInt64) => true,
            (Ty::Float32, Ty::Float32) => true,
            (Ty::Float64, Ty::Float64) => true,
            _ => return None,
        })
    }

    fn compatible_numeric_coerce(expected: &Ty, actual: &Ty) -> Option<bool> {
        Some(match (expected, actual) {
            (Ty::Int, Ty::Int64) | (Ty::Int64, Ty::Int) => true,
            (Ty::Float, Ty::Float64) | (Ty::Float64, Ty::Float) => true,
            (Ty::Int8 | Ty::Int16 | Ty::Int32
                    | Ty::UInt8 | Ty::UInt16 | Ty::UInt32 | Ty::UInt64,
             Ty::Int | Ty::Int64) => true,
            (Ty::Float32, Ty::Float | Ty::Float64) => true,
            (Ty::Int | Ty::Int64,
             Ty::Int8 | Ty::Int16 | Ty::Int32
                    | Ty::UInt8 | Ty::UInt16 | Ty::UInt32 | Ty::UInt64) => false,
            (Ty::Float | Ty::Float64, Ty::Float32) => false,
            _ => return None,
        })
    }
}
