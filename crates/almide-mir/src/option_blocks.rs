use crate::ValueId;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

thread_local! {
    static BLOCKS: RefCell<BTreeMap<String, BTreeSet<ValueId>>> = const { RefCell::new(BTreeMap::new()) };
}

pub(crate) fn record(fn_name: &str, block: ValueId) {
    BLOCKS.with(|b| b.borrow_mut().entry(fn_name.to_string()).or_default().insert(block));
}

pub(crate) fn of(fn_name: &str) -> BTreeSet<ValueId> {
    BLOCKS.with(|b| b.borrow().get(fn_name).cloned().unwrap_or_default())
}

pub(crate) fn clear() {
    BLOCKS.with(|b| b.borrow_mut().clear());
}

pub(crate) fn snapshot() -> BTreeMap<String, BTreeSet<ValueId>> {
    BLOCKS.with(|b| b.borrow().clone())
}

pub(crate) fn restore(saved: BTreeMap<String, BTreeSet<ValueId>>) {
    BLOCKS.with(|b| *b.borrow_mut() = saved);
}
