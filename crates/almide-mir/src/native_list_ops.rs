use crate::render_native::NTy;

pub(crate) fn is_list_concat(name: &str) -> bool {
    name == crate::lower::LIST_CONCAT || name == crate::lower::LIST_CONCAT_RC
}

pub(crate) fn as_slice(code: &str, t: NTy) -> Option<(String, String)> {
    let owned = match t {
        NTy::Vec | NTy::VecStr => true,
        NTy::VecRef | NTy::VecStrRef => false,
        NTy::Rec(i) if crate::render_native_rec::list_elem(i).is_some() => true,
        NTy::RecRef(i) if crate::render_native_rec::list_elem(i).is_some() => false,
        _ => return None,
    };
    let slice = if owned { format!("&{code}[..]") } else { code.to_string() };
    Some((slice, crate::render_native_rec::owned_ty(t)))
}

pub(crate) fn owned(t: NTy) -> NTy {
    match t {
        NTy::VecRef => NTy::Vec,
        NTy::VecStrRef => NTy::VecStr,
        NTy::RecRef(i) => NTy::Rec(i),
        other => other,
    }
}
