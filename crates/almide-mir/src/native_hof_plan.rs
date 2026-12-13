fn bind_shape(env: &mut Env, d: &DTy, t: NTy) -> Option<()> {
    if has_value_conversion(d) {
        bind_callback_shape(env, d, t)?;
    } else {
        bind_param(env, d, t)?;
    }
    Some(())
}

fn plan_env(hof: &Hof, got: &[(String, NTy)], declared_return: Option<NTy>) -> Option<Env> {
    let mut env = Env::new();
    for vars in [false, true] {
        for ((d, _), (_, t)) in hof.params.iter().zip(got) {
            let this_pass = !matches!(d, DTy::Fn(..)) && matches!(d, DTy::Var(_)) == vars;
            if this_pass && generic_scalar_lane(&env, d, *t, &hof.bounds).is_none() {
                bind_shape(&mut env, d, *t)?;
            }
        }
    }
    if let Some(want) = declared_return {
        bind_shape(&mut env, &hof.ret, want)?;
    }
    plan_bounds_hold(hof, &env).then_some(env)
}

fn plan_bounds_hold(hof: &Hof, env: &Env) -> bool {
    let tuple_input = hof.params.iter().any(|(d, _)| !matches!(d, DTy::Fn(..)) && has_runtime_tuple(d));
    if tuple_input && hof.bounds.iter().any(|(v, _)| env.get(v) != Some(&NTy::Str)) {
        return false;
    }
    !hof.bounds.iter().any(|(v, cap)| {
        *cap == almide_lang::capability_bounds::Cap::Ord
            && env.get(v).and_then(|k| k.rec()).is_some_and(|i| !rec::native_order_safe(i))
    })
}

fn declared_arg(
    cx: &FnArgCx<'_>,
    env: &mut Env,
    side: &mut FnArgOut,
    (hof, k): (&Hof, usize),
    (d, by_ref): (&DTy, bool),
    (a, code, t): (&CallArg, &str, NTy),
) -> Option<String> {
    Some(match d {
        DTy::Fn(dps, dret) => {
            let closure = fn_arg(cx, env, (dps, dret), (a, t), side)?;
            if let Some((_, stem)) = hof.factory.as_ref().filter(|f| f.0 == k) {
                side.prelude.push(app_factory(cx, stem, a, &closure)?);
            }
            closure
        }
        DTy::Unit => "()".to_string(),
        DTy::Bool => format!("({code} != 0)"),
        d if has_value_conversion(d) => {
            let owned = runtime_arg(code, t, false, false);
            let value = convert_callback_value(env, d, crate::render_native::owned_nty(t), &owned, false)?;
            if !by_ref {
                return Some(value);
            }
            let snapshot = format!("__tuple_arg_{}_{}", cx.at, k);
            side.prelude.push(format!("let {snapshot} = {value};"));
            format!("&{snapshot}")
        }
        _ => value_arg(hof, (cx.at, k), (a, code, t), side),
    })
}
