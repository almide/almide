use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use almide_lang::types::Ty;

use crate::lower::is_heap_ty;

/// The wasm value class of a type at a call boundary. Every scalar rides the
/// uniform i64 slot, every heap block an i32 handle; a closure argument is a
/// table index whose `call_indirect` type is fixed by its arity and RETURN
/// class only (the closure ABI widens every parameter to i64).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReprClass {
    Scalar,
    Heap,
    Unit,
    Fn { arity: usize, ret: Box<ReprClass> },
    /// A checker-internal type (`Unknown`, a free `TypeVar`) — no class to
    /// compare; the fit check abstains on it.
    Unknown,
}

pub fn repr_class(ty: &Ty) -> ReprClass {
    match ty {
        Ty::Fn { params, ret, .. } => ReprClass::Fn { arity: params.len(), ret: Box::new(repr_class(ret)) },
        Ty::Unit | Ty::Never => ReprClass::Unit,
        Ty::Unknown | Ty::TypeVar(_) => ReprClass::Unknown,
        t if is_heap_ty(t) => ReprClass::Heap,
        _ => ReprClass::Scalar,
    }
}

fn class_fits(declared: &ReprClass, actual: &ReprClass) -> bool {
    match (declared, actual) {
        (ReprClass::Unknown, _) | (_, ReprClass::Unknown) => true,
        (ReprClass::Fn { arity: da, ret: dr }, ReprClass::Fn { arity: aa, ret: ar }) => da == aa && class_fits(dr, ar),
        _ => declared == actual,
    }
}

/// The declared signature of a registered stdlib impl, as the linker sees it.
#[derive(Clone, Debug)]
pub struct RegistrySig {
    pub params: Vec<Ty>,
    pub ret: Ty,
}

/// The verdict of [`signature_fit`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fit {
    /// Every argument's class matches the registered impl's declared class.
    Fits,
    /// The registered impl declares a different class at the named position.
    Mismatch(String),
    /// No registry entry serves this call name (the render walls it as unlinked).
    Unregistered,
}

type SourceSigs = Arc<HashMap<String, RegistrySig>>;

fn source_cache() -> &'static Mutex<HashMap<usize, Option<SourceSigs>>> {
    static CACHE: OnceLock<Mutex<HashMap<usize, Option<SourceSigs>>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn registry_entry(call_name: &str) -> Option<(usize, &'static str)> {
    crate::mir_ops::self_host_runtime().iter().enumerate().find_map(|(idx, (_, entries))| {
        entries.iter().find(|(_, call)| *call == call_name).map(|(impl_fn, _)| (idx, *impl_fn))
    })
}

fn declared_source_sigs(idx: usize) -> Option<SourceSigs> {
    let (source, entries) = crate::mir_ops::self_host_runtime()[idx];
    let prog = almide_lang::parse_cached(source)?;
    let owner = crate::pipeline::self_host_owner(entries);
    let canon = almide_frontend::canonicalize::canonicalize_program_check_in(prog, std::iter::empty(), owner);
    let sigs = almide_frontend::lower::stdlib_fn_ir_signatures(prog, &canon.env)
        .into_iter()
        .map(|(name, (params, ret))| (name.as_str().to_string(), RegistrySig { params, ret }))
        .collect();
    Some(Arc::new(sigs))
}

#[cfg(test)]
fn lower_source_sigs(idx: usize) -> Option<SourceSigs> {
    let (source, entries) = crate::mir_ops::self_host_runtime()[idx];
    let _facts = crate::lower::AbiFactsScope::save();
    let ir = crate::pipeline::self_host_source_to_ir(source, entries).ok()?;
    let sigs = ir
        .functions
        .iter()
        .map(|f| {
            let params = f.params.iter().map(|p| p.ty.clone()).collect();
            (f.name.as_str().to_string(), RegistrySig { params, ret: f.ret_ty.clone() })
        })
        .collect();
    Some(Arc::new(sigs))
}

/// The declared signature of the impl registered under `call_name`, or `None`
/// when the registry does not serve that name (or its source does not parse).
pub fn registry_signature(call_name: &str) -> Option<RegistrySig> {
    let (idx, impl_fn) = registry_entry(call_name)?;
    let sigs = {
        let mut cache = source_cache().lock().unwrap_or_else(|e| e.into_inner());
        cache.entry(idx).or_insert_with(|| declared_source_sigs(idx)).clone()
    }?;
    sigs.get(impl_fn).cloned()
}

/// Every registered call name the registry serves (the gate's enumeration).
pub fn registered_call_names() -> Vec<&'static str> {
    crate::mir_ops::self_host_runtime().iter().flat_map(|(_, es)| es.iter().map(|(_, c)| *c)).collect()
}

/// Do the call's argument classes fit the registered impl's declared
/// parameter classes? The RESULT class is deliberately not compared here: a
/// direct call's result repr is the `CallFn`'s own `result` slot and the
/// validator pins it; the classes the validator cannot see are the argument
/// side — a closure's return class in particular, checked only at
/// `call_indirect` time.
pub fn signature_fit(call_name: &str, arg_tys: &[Ty]) -> Fit {
    let Some(sig) = registry_signature(call_name) else { return Fit::Unregistered };
    if sig.params.len() != arg_tys.len() {
        return Fit::Mismatch(format!(
            "{call_name} declares {} parameter(s), the call passes {}",
            sig.params.len(),
            arg_tys.len()
        ));
    }
    for (i, (declared, actual)) in sig.params.iter().zip(arg_tys).enumerate() {
        let (d, a) = (repr_class(declared), repr_class(actual));
        if !class_fits(&d, &a) {
            return Fit::Mismatch(format!("{call_name} parameter {i}: declared {d:?} ({declared:?}), call passes {a:?} ({actual:?})"));
        }
    }
    Fit::Fits
}

/// The module's refusal twin for a call the registered impl cannot take:
/// `list.sort_by` → `list.sort_by_x` (the C-147 spelling). A name already
/// spelled as a refusal is returned unchanged.
pub fn refusal_twin(module: &str, func: &str) -> String {
    if func.ends_with("_x") {
        format!("{module}.{func}")
    } else {
        format!("{module}.{func}_x")
    }
}

/// The inversion (#2184): keep `name` only when its registered signature
/// accepts the call's argument classes; otherwise route to the module's `_x`
/// refusal twin. An unregistered name passes through — the render walls it.
pub fn refuse_unless_fits(module: &str, func: &str, name: String, arg_tys: &[Ty]) -> String {
    match signature_fit(&name, arg_tys) {
        Fit::Fits | Fit::Unregistered => name,
        Fit::Mismatch(why) => {
            crate::trace::trace("ALMIDE_DBG_ROUTER", || format!("[router] {name} refused: {why}; args {arg_tys:?}"));
            refusal_twin(module, func)
        }
    }
}

type DeclaredRouteResolver = fn(&str) -> bool;
thread_local! {
    static DECLARED_ROUTE: std::cell::Cell<Option<DeclaredRouteResolver>> = const { std::cell::Cell::new(None) };
}
pub(crate) struct DeclaredRouteGuard(Option<DeclaredRouteResolver>);
impl DeclaredRouteGuard {
    pub(crate) fn set(resolve: DeclaredRouteResolver) -> Self {
        Self(DECLARED_ROUTE.with(|r| r.replace(Some(resolve))))
    }
}
impl Drop for DeclaredRouteGuard {
    fn drop(&mut self) { DECLARED_ROUTE.with(|r| r.set(self.0)); }
}
pub(super) fn declared_route_or(module: &str, func: &str, routed: String) -> String {
    if routed != refusal_twin(module, func) && registry_entry(&routed).is_some() { return routed; }
    declared_refusal_or(module, func, routed)
}
pub(super) fn declared_refusal_or(module: &str, func: &str, routed: String) -> String {
    let base = format!("{module}.{func}");
    if DECLARED_ROUTE.with(|r| r.get().is_some_and(|resolve| resolve(&base))) { base } else { routed }
}

pub(super) fn declared_collection_route(module: &str, func: &str, args: &[Ty], result: &Ty) -> Option<String> {
    if !crate::lower::owned_tco_slots() { return None; }
    let base = format!("{module}.{func}");
    let known = match module {
        "list" => crate::native_hof::declared_comparisons_agree(&base, args, result),
        "map" => args.first().into_iter().chain([result]).any(|ty| {
            crate::render_native_rec::rec_index(&crate::render_native_rec::block_key(ty))
                .is_some_and(|i| crate::render_native_rec::map_kinds(i).is_some())
        }),
        "set" => args.first().into_iter().chain([result]).any(|ty| {
            crate::render_native_rec::rec_index(&crate::render_native_rec::block_key(ty))
                .is_some_and(|i| crate::render_native_rec::set_elem(i).is_some())
        }),
        _ => false,
    };
    (known && DECLARED_ROUTE.with(|r| r.get().is_some_and(|resolve| resolve(&base)))).then_some(base)
}

#[cfg(test)]
mod declared_route_tests {
    use super::*;
    #[test]
    fn declaration_routes_are_scoped_and_preserve_other_registered_names() {
        let wall = "set.contains_x".to_string();
        assert_eq!(declared_route_or("set", "contains", wall.clone()), wall);
        {
            let _guard = DeclaredRouteGuard::set(|name| name == "set.contains");
            assert_eq!(declared_route_or("set", "contains", wall.clone()), "set.contains");
            assert_eq!(declared_route_or("set", "contains", "set.contains_str".into()), "set.contains_str");
            assert_eq!(declared_route_or("set", "contains", "set.contains_unregistered".into()), "set.contains");
            assert_eq!(declared_route_or("user", "contains", "user.contains_x".into()), "user.contains_x");
            { let _nested = DeclaredRouteGuard::set(|_| false);
              assert_eq!(declared_route_or("set", "contains", wall.clone()), wall); }
            assert_eq!(declared_route_or("set", "contains", wall.clone()), "set.contains");
        }
        assert_eq!(declared_route_or("set", "contains", wall.clone()), wall);
    }

    #[test]
    fn every_registry_entry_has_a_signature() {
        let missing: Vec<&str> = registered_call_names().into_iter().filter(|c| registry_signature(c).is_none()).collect();
        assert!(missing.is_empty(), "{} registry entr(ies) without a signature: {missing:?}", missing.len());
    }
}

#[cfg(test)]
mod declared_sigs_gate {
    use super::*;

    fn disagreement(what: &str, declared: Option<&RegistrySig>, lowered: Option<&RegistrySig>) -> Option<String> {
        match (declared, lowered) {
            (Some(d), Some(l)) if d.params == l.params && d.ret == l.ret => None,
            (None, None) => None,
            _ => Some(format!("{what}: declared {declared:?}, lowered {lowered:?}")),
        }
    }

    #[test]
    fn declared_signatures_equal_lowered_ones_for_every_registry_entry() {
        let mut compared = 0usize;
        let mut bad = Vec::new();
        for (idx, (_, entries)) in crate::mir_ops::self_host_runtime().iter().enumerate() {
            let declared = declared_source_sigs(idx);
            let lowered = lower_source_sigs(idx);
            for (impl_fn, call) in entries.iter() {
                compared += 1;
                let d = declared.as_ref().and_then(|s| s.get(*impl_fn));
                let l = lowered.as_ref().and_then(|s| s.get(*impl_fn));
                bad.extend(disagreement(&format!("{call} ({impl_fn})"), d, l));
            }
        }
        assert!(compared >= 200, "the sweep compared only {compared} entries; the registry enumeration broke");
        assert!(bad.is_empty(), "{} of {compared} entries disagree:\n{}", bad.len(), bad.join("\n"));
    }

    #[test]
    fn a_different_return_or_a_missing_side_is_a_disagreement() {
        let a = RegistrySig { params: vec![Ty::Int], ret: Ty::Int };
        let b = RegistrySig { params: vec![Ty::Int], ret: Ty::String };
        assert!(disagreement("x", Some(&a), Some(&a)).is_none());
        assert!(disagreement("x", Some(&a), Some(&b)).is_some());
        assert!(disagreement("x", Some(&a), None).is_some());
        assert!(disagreement("x", None, Some(&a)).is_some());
    }
}
