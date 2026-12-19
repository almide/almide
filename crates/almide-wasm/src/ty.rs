use almide_types::types::{Ty, TypeConstructorId};

use crate::types_table::TypeTable;
use crate::*;

pub(crate) fn scalar_of(ty: &Ty) -> Option<Scalar> {
    match ty {
        Ty::Int
        | Ty::Int64
        | Ty::Int8
        | Ty::Int16
        | Ty::Int32
        | Ty::UInt8
        | Ty::UInt16
        | Ty::UInt32
        | Ty::UInt64 => Some(Scalar::Int),
        Ty::RawPtr => Some(Scalar::Int),
        Ty::Float | Ty::Float64 | Ty::Float32 => Some(Scalar::Float),
        Ty::Bool => Some(Scalar::Bool),
        Ty::String => Some(Scalar::Str),
        Ty::Bytes => Some(Scalar::Bytes),
        _ => None,
    }
}

pub(crate) const HTTP_CALL_FIELD: &str = "#http_call";

fn bare_named_of(name: &str, types: &TypeTable) -> Option<SliceTy> {
    types
        .by_name
        .get(name)
        .map(|&i| SliceTy::Named(i))
        .or_else(|| (name == "Value").then_some(SliceTy::Value))
        .or_else(|| {
            almide_types::time_units::TIME_MODULES.iter().any(|(_, t)| *t == name).then_some(SliceTy::Scalar(Scalar::Int))
        })
        .or_else(|| match name {
            "HttpResponse" | "HttpRequest" => {
                Some(SliceTy::List(types.intern(SliceTy::Scalar(Scalar::Str))))
            }
            "HttpCall" => types.anon_record(&[(almide_base::intern::sym(HTTP_CALL_FIELD), Ty::Int)]).map(SliceTy::Named),
            _ => None,
        })
        .or_else(|| {
            if almide_types::stdlib_info::stdlib_owned_type_owner(name).is_some() {
                return None;
            }
            named_suffix_unique(types, name)
        })
}

pub(crate) fn slice_ty_of(ty: &Ty, types: &TypeTable) -> Option<SliceTy> {
    if let Some(s) = scalar_of(ty) {
        return Some(SliceTy::Scalar(s));
    }
    if let Ty::Applied(ctor, args) = ty
        && !matches!(ctor, TypeConstructorId::UserDefined(_))
    {
        return applied_builtin_of(ctor, args, types);
    }
    match ty {
        Ty::Tuple(args) => {
            let mut elems = Vec::new();
            for a in args {
                elems.push(slice_ty_of(a, types)?);
            }
            Some(SliceTy::Tuple(types.tuple(elems)))
        }
        Ty::Record { fields } => types.anon_record(fields).map(SliceTy::Named),
        Ty::Unit => Some(SliceTy::Unit),
        Ty::Matrix => Some(SliceTy::Matrix),
        Ty::Fn { params, ret, is_effect } => fn_slice_ty_of(params, ret, *is_effect, types),
        Ty::Named(name, args) if args.is_empty() => bare_named_of(name.as_str(), types),
        Ty::Named(name, args) => types.instance(name.as_str(), args).map(SliceTy::Named),
        Ty::Applied(TypeConstructorId::UserDefined(name), args) => {
            if args.is_empty() {
                types.by_name.get(name.as_str()).map(|&i| SliceTy::Named(i)).or_else(|| {
                    (name.as_str() == "Value").then_some(SliceTy::Value)
                })
            } else {
                types.instance(name.as_str(), args).map(SliceTy::Named)
            }
        }
        Ty::TypeVar(_) | Ty::Unknown => Some(SliceTy::Unit),
        _ => None,
    }
}

fn fn_slice_ty_of(params: &[Ty], ret: &Ty, is_effect: bool, types: &TypeTable) -> Option<SliceTy> {
    let mut ps = Vec::new();
    for p in params {
        ps.push(slice_ty_of(p, types)?);
    }
    let r = match (ret, is_effect) {
        (Ty::Unit, false) => None,
        (Ty::Unit, true) => return None,
        (t, eff) => {
            let sty = slice_ty_of(t, types)?;
            Some(match (sty, eff) {
                (rs @ SliceTy::Result(..), _) => rs,
                (sty, true) => {
                    SliceTy::Result(types.intern(sty), types.intern(STR))
                }
                (sty, false) => sty,
            })
        }
    };
    Some(SliceTy::Fn(types.fn_sig(crate::types_table::FnSig {
        params: ps,
        ret: r,
        effect: is_effect,
    })))
}

fn applied_builtin_of(
    ctor: &TypeConstructorId,
    args: &[Ty],
    types: &TypeTable,
) -> Option<SliceTy> {
    match (ctor, args) {
        (TypeConstructorId::Option, [a]) => {
            let e = slice_ty_of(a, types)?;
            Some(SliceTy::Option(types.intern(e)))
        }
        (TypeConstructorId::Result, [a, b]) => {
            let o = if *a == Ty::Never { SliceTy::Unit } else { slice_ty_of(a, types)? };
            let e = slice_ty_of(b, types)?;
            Some(SliceTy::Result(types.intern(o), types.intern(e)))
        }
        (TypeConstructorId::List, [a]) => {
            let e = slice_ty_of(a, types)?;
            Some(SliceTy::List(types.intern(e)))
        }
        (TypeConstructorId::Map, [a, b]) => {
            let k = slice_ty_of(a, types)?;
            if !crate::equality::has_structural_eq(k) && !matches!(k, SliceTy::Fn(_)) {
                return None;
            }
            let v = slice_ty_of(b, types)?;
            Some(SliceTy::Map(types.intern(k), types.intern(v)))
        }
        (TypeConstructorId::Set, [a]) => {
            let e = slice_ty_of(a, types)?;
            if !crate::equality::has_structural_eq(e) && !matches!(e, SliceTy::Fn(_)) {
                return None;
            }
            Some(SliceTy::Set(types.intern(e)))
        }
        (TypeConstructorId::Matrix, [Ty::Float | Ty::Float32 | Ty::Float64]) => Some(SliceTy::Matrix),
        _ => None,
    }
}

pub(crate) fn expr_kind_name(k: &IrExprKind) -> String {
    let dbg = format!("{k:?}");
    dbg.split(&[' ', '(', '{'][..]).next().unwrap_or("?").to_string()
}

pub(crate) fn stmt_kind_name(k: &IrStmtKind) -> String {
    let dbg = format!("{k:?}");
    dbg.split(&[' ', '(', '{'][..]).next().unwrap_or("?").to_string()
}

pub(crate) fn pattern_name(p: &IrPattern) -> String {
    let dbg = format!("{p:?}");
    dbg.split(&[' ', '(', '{'][..]).next().unwrap_or("?").to_string()
}

pub(crate) fn ty_name(t: &Ty) -> String {
    let dbg = format!("{t:?}");
    dbg.split(&[' ', '(', '{'][..]).next().unwrap_or("?").to_string()
}

fn named_suffix_unique(types: &TypeTable, name: &str) -> Option<SliceTy> {
    if name.contains('.') {
        return None;
    }
    let suffix = format!(".{name}");
    let mut hits = types.by_name.iter().filter(|(k, _)| k.ends_with(&suffix));
    let first = hits.next()?;
    if hits.next().is_some() {
        return None;
    }
    Some(SliceTy::Named(*first.1))
}
