use super::*;

fn put(out: &mut String, indent: usize, line: &str) {
    for _ in 0..indent {
        out.push_str("    ");
    }
    out.push_str(line);
    out.push('\n');
}

pub(super) fn elem_local(out: &mut String, indent: usize, (b, k): (&str, usize), ty: &str, rhs: &str, pair: bool) {
    let ann = if pair { String::new() } else { format!(": {ty}") };
    put(out, indent, &format!("let {b}_e{k}{ann} = {rhs};"));
}

pub(super) fn complete(base: ValueId, (n, k): (usize, usize)) -> bool {
    k + 1 == n && !crate::native_map_entries::unbuilt(base)
}

fn built_whole(out: &mut String, indent: usize, base: ValueId, (n, k): (usize, usize), ty: &str) {
    if k + 1 == n && !crate::native_map_entries::is_deferred(base) {
        let b = var(base);
        let es: Vec<String> = (0..n).map(|j| format!("{b}_e{j}")).collect();
        put(out, indent, &format!("let mut {b}: {ty} = almide_list![{}];", es.join(", ")));
    }
}

pub(super) fn pushed_str(st: &mut AddrState, out: &mut String, indent: usize, base: ValueId, rhs: &str) {
    let Some((n, k)) = st.literal.get(&base).copied() else {
        return put(out, indent, &format!("{}.push({rhs});", var(base)));
    };
    elem_local(out, indent, (&var(base), k), "AlmideString", rhs, false);
    st.literal.insert(base, (n, k + 1));
    built_whole(out, indent, base, (n, k), "AlmideList<AlmideString>");
}

pub(super) fn copies(st: &AddrState, base: ValueId, (src, v): (ValueId, ValueId), t: NTy) -> bool {
    st.borrowed_list_slots.contains(&(base, v)) && !crate::render_native_keyed::dies_at_store(src, v, t)
}
