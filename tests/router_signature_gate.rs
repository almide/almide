use std::collections::{BTreeMap, HashMap};

use almide_frontend::stdlib::{lookup_sig, module_functions};
use almide_lang::intern::sym;
use almide_lang::stdlib_info::STDLIB_MODULES;
use almide_lang::types::constructor::TypeConstructorId as TC;
use almide_lang::types::{substitute, FnSig, Ty};
use almide_mir::lower::registry_sig::{refuse_unless_fits, registry_signature, signature_fit, Fit};
use almide_mir::lower::{routers_call_name, RouterHints};

const ROUTER_HOLE_CEILING: usize = 0;

fn list(t: Ty) -> Ty {
    Ty::Applied(TC::List, vec![t].into())
}
fn option(t: Ty) -> Ty {
    Ty::Applied(TC::Option, vec![t].into())
}
fn record() -> Ty {
    Ty::Record { fields: vec![(sym("x"), Ty::Int), (sym("y"), Ty::String)] }
}

fn lattice() -> Vec<Ty> {
    vec![
        Ty::Int,
        Ty::Float,
        Ty::String,
        Ty::Bool,
        Ty::Tuple(vec![Ty::Int, Ty::String].into()),
        record(),
        list(Ty::Int),
        list(Ty::String),
        option(Ty::Int),
        option(Ty::String),
    ]
}

fn small_lattice() -> Vec<Ty> {
    vec![Ty::Int, Ty::String, Ty::Tuple(vec![Ty::Int, Ty::String].into()), list(Ty::Int), option(Ty::Int)]
}

fn instantiations(sig: &FnSig) -> Vec<(Vec<Ty>, Ty)> {
    let pool = if sig.generics.len() >= 3 { small_lattice() } else { lattice() };
    let mut bindings: Vec<HashMap<_, Ty>> = vec![HashMap::new()];
    for g in &sig.generics {
        bindings = bindings
            .iter()
            .flat_map(|b| {
                pool.iter().map(move |t| {
                    let mut b = b.clone();
                    b.insert(*g, t.clone());
                    b
                })
            })
            .collect();
    }
    bindings
        .iter()
        .map(|b| {
            let args = sig.params.iter().map(|(_, t)| substitute(t, b)).collect();
            (args, substitute(&sig.ret, b))
        })
        .collect()
}

struct Row {
    module: &'static str,
    func: &'static str,
    args: Vec<Ty>,
    raw: String,
    fin: String,
    raw_fit: Fit,
}

fn sweep() -> Vec<Row> {
    let mut rows = Vec::new();
    for module in STDLIB_MODULES {
        for func in module_functions(module) {
            let Some(mut sig) = lookup_sig(module, func) else { continue };
            for (_, t) in sig.params.iter_mut() {
                if let Ty::Named(n, a) = t
                    && a.is_empty()
                        && let Some(almide::ir::IrTypeDecl { kind: almide::ir::IrTypeDeclKind::Alias { target }, .. }) =
                            almide_frontend::lower::lower_bundled_type_decl(module, n.as_str())
                        {
                            *t = target;
                        }
            }
            for (args, ret) in instantiations(&sig) {
                let args = spread_entry_callbacks(module, func, args.iter().map(effect_carrier).collect());
                let raw = routers_call_name(module, func, &args, &ret, RouterHints::default());
                let raw_fit = signature_fit(&raw, &args);
                let fin = refuse_unless_fits(module, func, raw.clone(), &args);
                rows.push(Row { module, func, args, raw, fin, raw_fit });
            }
        }
    }
    rows
}

fn effect_carrier(ty: &Ty) -> Ty {
    match ty.map_children(&effect_carrier) {
        Ty::Fn { params, ret, is_effect: true } => {
            Ty::Fn { params, ret: Box::new(Ty::Applied(TC::Result, vec![*ret, Ty::String].into())), is_effect: false }
        }
        other => other,
    }
}

fn spread_entry_callbacks(module: &str, func: &str, mut args: Vec<Ty>) -> Vec<Ty> {
    let Some(decl) = registry_signature(&format!("{module}.{func}")) else { return args };
    for (i, arg) in args.iter_mut().enumerate() {
        let Ty::Fn { params, .. } = arg else { continue };
        let Some(Ty::Fn { params: dp, .. }) = decl.params.get(i) else { continue };
        let Some(mask) = almide::ir::entry_split::spread_mask(params, dp.len()) else { continue };
        *params = params
            .iter()
            .zip(&mask)
            .flat_map(|(p, &spread)| match p {
                Ty::Tuple(es) if spread => es.to_vec(),
                other => vec![other.clone()],
            })
            .collect();
    }
    args
}

fn short(t: &Ty) -> String {
    match t {
        Ty::Applied(c, a) => format!("{c:?}[{}]", a.iter().map(short).collect::<Vec<_>>().join(",")),
        Ty::Tuple(ts) => format!("({})", ts.iter().map(short).collect::<Vec<_>>().join(",")),
        Ty::Record { .. } => "Record".into(),
        Ty::Fn { params, ret, .. } => {
            format!("({}) -> {}", params.iter().map(short).collect::<Vec<_>>().join(","), short(ret))
        }
        other => format!("{other:?}"),
    }
}

#[test]
fn every_emitted_name_is_a_refusal_or_fits_its_registered_signature() {
    let rows = sweep();
    assert!(rows.len() > 1000, "the sweep went blind: {} instantiations", rows.len());
    let fits = rows.iter().filter(|r| r.raw_fit == Fit::Fits).count();
    let unregistered = rows.iter().filter(|r| r.raw_fit == Fit::Unregistered).count();
    eprintln!(
        "sweep: {} instantiations — routers' verdict fits {fits}, unregistered {unregistered}, mismatched {}",
        rows.len(),
        rows.len() - fits - unregistered
    );
    assert!(fits > 100, "the registry resolved only {fits} instantiation(s) — the signature table went blind");
    let escaped: Vec<_> = rows
        .iter()
        .filter(|r| matches!(signature_fit(&r.fin, &r.args), Fit::Mismatch(_)))
        .collect();
    for r in &escaped {
        eprintln!(
            "MISLINK {}.{} ({}) -> {}: {:?}",
            r.module,
            r.func,
            r.args.iter().map(short).collect::<Vec<_>>().join(", "),
            r.fin,
            signature_fit(&r.fin, &r.args)
        );
    }
    assert!(escaped.is_empty(), "{} instantiation(s) reach a registered impl whose signature cannot take them", escaped.len());
}

#[test]
fn every_refusal_twin_is_unlinked() {
    let mut linked = Vec::new();
    for module in STDLIB_MODULES {
        for func in module_functions(module) {
            let twin = format!("{module}.{func}_x");
            if registry_signature(&twin).is_some() {
                linked.push(twin);
            }
        }
    }
    assert!(linked.is_empty(), "registered `_x` names would link a refusal: {linked:?}");
}

#[test]
fn router_holes_are_ratcheted() {
    let rows = sweep();
    let holes: Vec<_> = rows.iter().filter(|r| matches!(r.raw_fit, Fit::Mismatch(_))).collect();
    let mut table: BTreeMap<String, usize> = BTreeMap::new();
    for r in &holes {
        let Fit::Mismatch(why) = &r.raw_fit else { unreachable!() };
        let key = format!(
            "{}.{} -> {} :: {}",
            r.module,
            r.func,
            r.raw,
            why.split(" (").next().unwrap_or(why)
        );
        *table.entry(key).or_default() += 1;
    }
    eprintln!("router holes (safety net fired): {} instantiations, {} distinct", holes.len(), table.len());
    for (k, n) in &table {
        eprintln!("  {n:4}  {k}");
    }
    assert_eq!(
        holes.len(),
        ROUTER_HOLE_CEILING,
        "router holes rose above the ceiling: a router emits a name its call's types cannot reach — choose the typed twin or the `_x` twin in the router"
    );
}

#[test]
fn the_2154_shape_is_refused_by_the_router_itself() {
    let elem = Ty::Tuple(vec![Ty::String, Ty::Int].into());
    let key = Ty::Tuple(vec![Ty::Int, Ty::String].into());
    let f = Ty::Fn { params: vec![elem.clone()], ret: Box::new(key), is_effect: false };
    let args = vec![list(elem.clone()), f];
    let raw = routers_call_name("list", "sort_by", &args, &list(elem), RouterHints::default());
    assert_eq!(raw, "list.sort_by_x");
}

#[test]
fn a_scalar_key_over_scalar_elements_keeps_the_plain_route() {
    let f = Ty::Fn { params: vec![Ty::Int], ret: Box::new(Ty::Int), is_effect: false };
    let args = vec![list(Ty::Int), f];
    let raw = routers_call_name("list", "sort_by", &args, &list(Ty::Int), RouterHints::default());
    assert_eq!(raw, "list.sort_by");
    assert_eq!(signature_fit(&raw, &args), Fit::Fits);
    assert_eq!(refuse_unless_fits("list", "sort_by", raw.clone(), &args), raw);
}
