use super::REBOUND;
use crate::{MirFunction, Op, ValueId};

thread_local! {
    static STATIC_STRS: std::cell::RefCell<std::collections::BTreeMap<ValueId, String>> =
        const { std::cell::RefCell::new(std::collections::BTreeMap::new()) };
}

pub(crate) fn set_static_strs(func: &MirFunction) {
    let lits = func
        .ops
        .iter()
        .filter_map(|op| match op {
            Op::Alloc { dst, init: crate::Init::Str(s), .. } => Some((*dst, s.clone())),
            _ => None,
        })
        .collect();
    STATIC_STRS.with(|m| *m.borrow_mut() = lits);
}

pub(crate) fn is_static_str(v: ValueId) -> bool {
    !REBOUND.with(|m| m.borrow().contains(&v)) && STATIC_STRS.with(|m| m.borrow().contains_key(&v))
}

pub(crate) fn static_str_operand(v: ValueId) -> Option<String> {
    if REBOUND.with(|m| m.borrow().contains(&v)) {
        return None;
    }
    STATIC_STRS.with(|m| m.borrow().get(&v).map(|s| format!("\"{}\"", almide_base::rust_lit::escape_rust_str(s))))
}
