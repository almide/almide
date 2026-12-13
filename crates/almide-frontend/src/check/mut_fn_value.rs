use super::{Checker, err};
use crate::types::{FnSig, Ty};

impl Checker {
    pub(super) fn reject_mut_param_fn_value(&mut self, shown: &str, sig: &FnSig, user_fn: bool) {
        let Some(&first) = sig.mut_params.first() else { return };
        let slot = self.fn_value_slot.take();
        let param = sig.params.get(first).map(|(n, _)| n.to_string()).unwrap_or_default();
        let (fix, own_fix) = match slot {
            Some(Ty::Fn { params, ret, .. }) if params.len() == sig.params.len() => (
                format!("Pass a lambda that copies into a local `var`: `{}`.", slot_lambda(shown, sig, !matches!(*ret, Ty::Unit))),
                "return the new value",
            ),
            _ => (direct_call_fix(shown, sig), "rebind it with `var` inside the body"),
        };
        let own_copy = if user_fn {
            format!(" If '{shown}' only changes its own copy, drop `mut` from '{param}' and {own_fix}")
        } else {
            String::new()
        };
        self.emit(err(
            format!("fn '{shown}' has a `mut` parameter '{param}' and cannot be used as a function value"),
            format!("A `mut` parameter writes back to the caller's `var`, and a function value cannot carry that. {fix}{own_copy}"),
            format!("{shown} used as a value"),
        ).with_code("E096"));
    }
}

fn direct_call_fix(shown: &str, sig: &FnSig) -> String {
    let name = |i: usize| sig.params.get(i).map(|(n, _)| n.to_string()).unwrap_or_default();
    let is_mut = |i: &usize| sig.mut_params.contains(i);
    let all: Vec<usize> = (0..sig.params.len()).collect();
    let args = all.iter().map(|&i| name(i)).collect::<Vec<_>>().join(", ");
    let vars = all.iter().filter(|i| is_mut(i)).map(|&i| format!("`var {}`", name(i))).collect::<Vec<_>>().join(", ");
    let lambda = all.iter().filter(|i| !is_mut(i)).map(|&i| name(i)).collect::<Vec<_>>().join(", ");
    format!("Call it directly (`{shown}({args})` with {vars}), or pass a lambda that names the `var` (`({lambda}) => {shown}({args})`).")
}

fn slot_lambda(shown: &str, sig: &FnSig, slot_wants_value: bool) -> String {
    let arity = sig.params.len();
    let lp = |i: usize| if arity == 1 { "item".to_string() } else { format!("a{}", i + 1) };
    let copy = |i: usize| if sig.mut_params.len() == 1 { "copy".to_string() } else { format!("{}_copy", lp(i)) };
    let is_mut = |i: usize| sig.mut_params.contains(&i);
    let params = (0..arity).map(lp).collect::<Vec<_>>().join(", ");
    let vars = sig.mut_params.iter().map(|&i| format!("var {} = {}; ", copy(i), lp(i))).collect::<String>();
    let args = (0..arity).map(|i| if is_mut(i) { copy(i) } else { lp(i) }).collect::<Vec<_>>().join(", ");
    let call = format!("{shown}({args})");
    let body = match (sig.ret == Ty::Unit && slot_wants_value, sig.mut_params.as_slice()) {
        (true, [only]) => format!("{call}; {}", copy(*only)),
        _ => call,
    };
    format!("({params}) => {{ {vars}{body} }}")
}
