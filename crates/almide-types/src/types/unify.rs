use super::Ty;
use crate::intern::Sym;

fn occurs_in(var: Sym, ty: &Ty) -> bool {
    ty.any_child_recursive(&|t| matches!(t, Ty::TypeVar(name) if *name == var))
}

/// Unify a signature type against a concrete type, collecting TypeVar bindings.
/// Returns true if the types are compatible. Unknown still accepts anything (error recovery).
pub fn unify(sig_ty: &Ty, actual_ty: &Ty, bindings: &mut std::collections::HashMap<Sym, Ty>) -> bool {
    if *sig_ty == Ty::Unknown && *actual_ty == Ty::Unknown {
        return true;
    }
    if *sig_ty == Ty::Unknown || *actual_ty == Ty::Unknown {
        return true;
    }
    if let Ty::TypeVar(name) = sig_ty {
        return unify_bind_typevar(*name, actual_ty, bindings);
    }
    if matches!(actual_ty, Ty::TypeVar(_)) {
        return true;
    }
    match (sig_ty, actual_ty) {
        (Ty::Applied(id1, args1), Ty::Applied(id2, args2)) if id1 == id2 && args1.len() == args2.len() => {
            args1.iter().zip(args2.iter()).all(|(a, b)| unify(a, b, bindings))
        }
        (Ty::Applied(crate::types::TypeConstructorId::Matrix, args), Ty::Matrix)
        | (Ty::Matrix, Ty::Applied(crate::types::TypeConstructorId::Matrix, args))
            if args.len() == 1 =>
        {
            unify(&args[0], &Ty::Float, bindings)
        }
        (
            Ty::Fn { params: p1, ret: r1, is_effect: _ },
            Ty::Fn { params: p2, ret: r2, is_effect: _ },
        ) => {
            unify_fn(p1, r1, p2, r2, bindings)
        }
        (Ty::Tuple(a), Ty::Tuple(b)) => {
            a.len() == b.len() && a.iter().zip(b.iter()).all(|(x, y)| unify(x, y, bindings))
        }
        (Ty::Named(a, a_args), Ty::Named(b, b_args))
            if super::names_match(*a, *b) && a_args.len() == b_args.len() =>
        {
            a_args.iter().zip(b_args.iter()).all(|(x, y)| unify(x, y, bindings))
        }
        (Ty::Union(members), _) => unify_union_sig(members, actual_ty, bindings),
        (_, Ty::Union(members)) => unify_union_actual(sig_ty, members, bindings),
        _ => sig_ty.compatible(actual_ty),
    }
}

fn unify_fn(p1: &[Ty], r1: &Ty, p2: &[Ty], r2: &Ty, bindings: &mut std::collections::HashMap<Sym, Ty>) -> bool {
    if p1.len() != p2.len() {
        return false;
    }
    p1.iter().zip(p2.iter()).all(|(a, b)| unify(a, b, bindings)) && unify(r1, r2, bindings)
}

fn unify_bind_typevar(name: Sym, actual_ty: &Ty, bindings: &mut std::collections::HashMap<Sym, Ty>) -> bool {
    if let Some(bound) = bindings.get(&name) {
        return bound.compatible(actual_ty);
    }
    if occurs_in(name, actual_ty) {
        return false;
    }
    bindings.insert(name, actual_ty.clone());
    true
}

fn unify_union_sig(members: &[Ty], actual_ty: &Ty, bindings: &mut std::collections::HashMap<Sym, Ty>) -> bool {
    for m in members {
        let mut snapshot = bindings.clone();
        if unify(m, actual_ty, &mut snapshot) {
            *bindings = snapshot;
            return true;
        }
    }
    false
}

fn unify_union_actual(sig_ty: &Ty, members: &[Ty], bindings: &mut std::collections::HashMap<Sym, Ty>) -> bool {
    for m in members {
        let mut snapshot = bindings.clone();
        if unify(sig_ty, m, &mut snapshot) {
            *bindings = snapshot;
            return true;
        }
    }
    false
}

/// Substitute TypeVars in a type using the collected bindings.
/// Uses Ty::map_children for uniform recursive traversal.
pub fn substitute(ty: &Ty, bindings: &std::collections::HashMap<Sym, Ty>) -> Ty {
    if bindings.is_empty() || !ty.has_typevar() {
        return ty.clone();
    }
    match ty {
        Ty::TypeVar(name) => bindings.get(name).cloned().unwrap_or_else(|| Ty::TypeVar(*name)),
        _ => ty.map_children(&|child| substitute(child, bindings)),
    }
}

/// Check if a type contains any unbound TypeVars.
/// Uses Ty::any_child_recursive for uniform traversal.
pub fn contains_typevar(ty: &Ty) -> bool {
    ty.any_child_recursive(&|t| matches!(t, Ty::TypeVar(_)))
}
