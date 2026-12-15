use crate::lower::LowerError;
use crate::{CallArg, MirFunction, ValueId};
use almide_lang::types::Ty;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

type FnSig = (Vec<Ty>, Ty);

#[derive(Default)]
struct Decls {
    spans: BTreeMap<String, almide_ir::Span>,
    fn_params: BTreeMap<String, BTreeMap<usize, FnSig>>,
    linked: BTreeSet<String>,
}

thread_local! {
    static DECLS: RefCell<Decls> = RefCell::new(Decls::default());
}

pub(crate) fn set<'a>(decls: impl Iterator<Item = &'a almide_ir::IrFunction>, linked: BTreeSet<String>) {
    let mut fn_params: BTreeMap<String, BTreeMap<usize, FnSig>> = BTreeMap::new();
    let mut spans = BTreeMap::new();
    for f in decls {
        if let Some(span) = f.body.span { spans.entry(f.name.to_string()).or_insert(span); }
        let by_pos: BTreeMap<usize, FnSig> = f
            .params
            .iter()
            .enumerate()
            .filter_map(|(i, p)| match &p.ty {
                Ty::Fn { params, ret, .. } => Some((i, (params.clone(), (**ret).clone()))),
                _ => None,
            })
            .collect();
        if !by_pos.is_empty() {
            fn_params.entry(f.name.as_str().to_string()).or_insert(by_pos);
        }
    }
    DECLS.with(|d| *d.borrow_mut() = Decls { spans, fn_params, linked });
}

pub(crate) fn source_span(name: &str) -> Option<almide_ir::Span> {
    DECLS.with(|d| d.borrow().spans.get(name).copied())
}

pub(crate) fn check(
    call: crate::render_native::NativeCall<'_>,
    user_fns: &BTreeMap<&str, &MirFunction>,
    (out, shims): (&mut String, &mut Vec<&'static str>),
    (out_mark, shims_mark): (usize, usize),
) -> Result<(), LowerError> {
    let Err(e) = mismatch(call.name, call.args, user_fns) else { return Ok(()) };
    out.truncate(out_mark);
    shims.truncate(shims_mark);
    Err(e)
}

fn mismatch(name: &str, args: &[CallArg], user_fns: &BTreeMap<&str, &MirFunction>) -> Result<(), LowerError> {
    DECLS.with(|d| {
        let d = d.borrow();
        let Some(params) = d.fn_params.get(name).filter(|_| d.linked.contains(name)) else { return Ok(()) };
        for (i, want) in params {
            let Some(CallArg::Handle(v)) = args.get(*i) else { continue };
            let Some(got) = closure_sig(&d, *v, user_fns) else { continue };
            if !sig_agrees(want, &got) {
                return Err(crate::render_native::wall(format!(
                    "native: the closure passed to `{name}` is not of the signature its param {i} declares (#4588)"
                )));
            }
        }
        Ok(())
    })
}

fn closure_sig(d: &Decls, v: ValueId, user_fns: &BTreeMap<&str, &MirFunction>) -> Option<FnSig> {
    if let Some(lambda) = crate::native_hof::lambda_of(v) {
        return crate::lambda_sigs::get(&lambda);
    }
    let caller = crate::native_hof::current_fn()?;
    let declared = d.fn_params.get(&caller)?;
    let pos = user_fns.get(caller.as_str())?.params.iter().position(|p| p.value == v)?;
    declared.get(&pos).cloned()
}

fn sig_agrees((wp, wr): &FnSig, (gp, gr): &FnSig) -> bool {
    wp.len() == gp.len() && wp.iter().zip(gp).all(|(w, g)| ty_agrees(w, g)) && ty_agrees(wr, gr)
}

fn ty_agrees(a: &Ty, b: &Ty) -> bool {
    let lane = crate::render_native_rec::is_lane_scalar;
    let open = |t: &Ty| t.contains_typevar() || t.contains_unknown();
    a == b || (lane(a) && lane(b)) || open(a) || open(b)
}
