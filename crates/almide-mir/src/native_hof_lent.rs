#[allow(clippy::type_complexity)]
fn lent_receivers<'h>(args: &[CallArg], hof: &'h Hof, env: &Env) -> (Option<(usize, ValueId, &'h str)>, Option<(&'h str, &'static str, &'static str)>) {
    let lent = args.iter().enumerate().find_map(|(k, a)| match a {
        CallArg::Handle(v) if crate::render_native_borrow_read::borrowed_option(*v) => Some((k, *v, lent_var(hof, k)?)),
        _ => None,
    });
    let elem = if lent.is_none() { elem_lent_twin(hof, env) } else { None };
    (lent, elem)
}

fn elem_twin_taken(twin: &'static str, hof: &Hof, elem: Option<&(&str, &'static str, &'static str)>, side: &mut FnArgOut) -> &'static str {
    match elem {
        Some((_, name, item)) if side.lent && twin == hof.twin => {
            side.shims.push(item);
            name
        }
        _ if side.str_lent && twin == hof.twin => match str_lent_route(hof) {
            Some((name, items)) => {
                side.shims.extend(items.iter().copied());
                name
            }
            None => twin,
        },
        _ => twin,
    }
}

thread_local! {
    static STR_LENT: std::cell::RefCell<BTreeMap<String, Option<(&'static str, &'static [&'static str])>>> = const { std::cell::RefCell::new(BTreeMap::new()) };
}

fn str_lent_route(h: &Hof) -> Option<(&'static str, &'static [&'static str])> {
    let callbacks = h.params.iter().filter(|(d, _)| matches!(d, DTy::Fn(..))).count();
    if callbacks != 1 || h.owned.is_some() || h.mutable.contains(&true) {
        return None;
    }
    STR_LENT.with(|m| {
        *m.borrow_mut().entry(h.twin.clone()).or_insert_with(|| {
            let (lent, text, mut items) = crate::native_floor::str_lent_twin(&h.symbol)?;
            let name = if h.twin == h.symbol {
                items.push(text);
                lent
            } else if h.twin == format!("{}_static", h.symbol) {
                let (name, root) = static_twin(&lent, text)?;
                items.push(Box::leak(root.into_boxed_str()));
                name
            } else {
                return None;
            };
            Some((&*Box::leak(name.into_boxed_str()), &*Box::leak(items.into_boxed_slice())))
        })
    })
}

thread_local! {
    static ELEM_LENT: std::cell::RefCell<BTreeMap<String, Option<(&'static str, &'static str)>>> = const { std::cell::RefCell::new(BTreeMap::new()) };
}

fn elem_lent_twin<'h>(h: &'h Hof, env: &Env) -> Option<(&'h str, &'static str, &'static str)> {
    let k = h.params.iter().position(|(d, by_ref)| *by_ref && matches!(d, DTy::List(e) if matches!(&**e, DTy::Var(_))))?;
    let DTy::List(e) = &h.params[k].0 else { return None };
    let DTy::Var(t) = &**e else { return None };
    let mut callbacks = h.params.iter().filter(|(d, _)| matches!(d, DTy::Fn(..)));
    let (Some((DTy::Fn(ps, r), _)), None) = (callbacks.next(), callbacks.next()) else { return None };
    let free = matches!(ps.as_slice(), [DTy::Var(v)] if v == t)
        && !mentions_var(r, t)
        && h.owned.is_none()
        && !h.mutable.contains(&true)
        && !mentions_var(&h.ret, t)
        && !h.bounds.iter().any(|(v, _)| v == t)
        && h.params.iter().enumerate().all(|(j, (d, _))| j == k || matches!(d, DTy::Fn(..)) || !mentions_var(d, t));
    let heap = matches!(kind_of(env, &**e).map(crate::render_native::owned_nty), Some(NTy::Str | NTy::Vec | NTy::VecStr | NTy::Rec(_)));
    if !free || !heap {
        return None;
    }
    let (name, item) = ELEM_LENT.with(|m| {
        m.borrow_mut().entry(h.twin.clone()).or_insert_with(|| {
            let head = format!("fn {}", h.twin);
            let text = h.items.iter().find(|i| i.matches("fn ").count() == 1 && i.contains(&format!("{head}<")))?;
            let (_, rest) = text.split_once("impl Fn(")?;
            let (param, _) = rest.split_once(") ->")?;
            let callback = format!("impl Fn({param}) ->");
            let single = !param.is_empty() && param.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
            if !single || text.matches("f(x.clone())").count() != 1 || text.matches("impl Fn(").count() != 1 || text.matches("f(").count() != 2 {
                return None;
            }
            let name = format!("{}_lent", h.twin);
            let lent = text.replacen(&head, &format!("fn {name}"), 1)
                .replacen(&callback, &format!("impl Fn(&{param}) ->"), 1)
                .replacen("f(x.clone())", "f(x)", 1);
            Some((&*Box::leak(name.into_boxed_str()), &*Box::leak(lent.into_boxed_str())))
        }).clone()
    })?;
    Some((t.as_str(), name, item))
}

fn key_only_var(h: &Hof) -> Option<&str> {
    let mut callbacks = h.params.iter().filter(|(d, _)| matches!(d, DTy::Fn(..)));
    let (Some((DTy::Fn(ps, r), _)), None) = (callbacks.next(), callbacks.next()) else { return None };
    let DTy::Var(b) = &**r else { return None };
    let ordered = h.bounds.iter().any(|(v, c)| v == b && *c == almide_lang::capability_bounds::Cap::Ord);
    let alone = !mentions_var(&h.ret, b)
        && !ps.iter().any(|p| mentions_var(p, b))
        && h.params.iter().all(|(d, _)| matches!(d, DTy::Fn(..)) || !mentions_var(d, b));
    (ordered && alone).then_some(b.as_str())
}

fn tuple_key(closure: &str, i: u16) -> Option<String> {
    let fields = rec::tuple_fields(i)?;
    let boxed = fields.iter().any(|f| rec::enum_field_boxed(i, *f));
    if boxed || !crate::render_native_rec::native_order_safe(i) || !(2..=12).contains(&fields.len()) {
        return None;
    }
    let ret = format!("-> {} {{ ", rec::struct_name(i));
    let at = closure.find(&ret)?;
    let body = closure[at + ret.len()..].strip_suffix(" }")?;
    let tys: Vec<String> = fields.iter().map(|f| rec::owned_ty(*f)).collect();
    let parts: Vec<String> = (0..fields.len()).map(|k| format!("__k.f{k}")).collect();
    Some(format!("{}-> ({},) {{ let __k = {{ {body} }}; ({},) }}", &closure[..at], tys.join(", "), parts.join(", ")))
}
