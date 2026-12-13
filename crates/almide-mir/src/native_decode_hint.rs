use crate::{CallArg, Init, MirFunction, Op, ValueId};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

thread_local! {
    static SLOTS: RefCell<BTreeMap<String, Vec<String>>> = const { RefCell::new(BTreeMap::new()) };
    static HINTS: RefCell<BTreeMap<ValueId, usize>> = const { RefCell::new(BTreeMap::new()) };
}

pub(crate) struct Scope(BTreeMap<String, Vec<String>>);

impl Scope {
    pub(crate) fn enter(ir: &almide_ir::IrProgram) -> Self {
        let slots = ir.functions.iter().filter_map(|f| Some((f.name.to_string(), codec_slots(f)?))).collect();
        Self(SLOTS.with(|s| s.replace(slots)))
    }
}

impl Drop for Scope {
    fn drop(&mut self) { SLOTS.with(|s| s.replace(std::mem::take(&mut self.0))); }
}

fn codec_slots(f: &almide_ir::IrFunction) -> Option<Vec<String>> {
    let attr = f.attrs.iter().find(|a| a.name.as_str() == "codec_slots")?;
    attr.args.iter().map(|a| match &a.value {
        almide_lang::ast::AttrValue::String { value } => Some(value.clone()),
        _ => None,
    }).collect()
}

pub(crate) fn set(func: &MirFunction, borrowed: &BTreeSet<ValueId>) {
    let hints = SLOTS.with(|s| s.borrow().get(&func.name).map(|slots| hints(func, borrowed, slots))).unwrap_or_default();
    HINTS.with(|h| *h.borrow_mut() = hints);
}

fn hints(func: &MirFunction, borrowed: &BTreeSet<ValueId>, slots: &[String]) -> BTreeMap<ValueId, usize> {
    let Some(doc) = func.params.first().map(|p| p.value) else { return BTreeMap::new() };
    let literals: BTreeMap<ValueId, &str> = func.ops.iter().filter_map(|op| match op {
        Op::Alloc { dst, init: Init::Str(s), .. } => Some((*dst, s.as_str())),
        _ => None,
    }).collect();
    func.ops.iter().filter_map(|op| {
        let Op::CallFn { dst: Some(d), args, .. } = op else { return None };
        let [CallArg::Handle(v), CallArg::Handle(k)] = args.as_slice() else { return None };
        let key = literals.get(k)?;
        (*v == doc && borrowed.contains(d)).then_some(())?;
        Some((*d, slots.iter().position(|s| s == key)?))
    }).collect()
}

pub(crate) fn slot(d: ValueId) -> Option<usize> {
    HINTS.with(|h| h.borrow().get(&d).copied())
}

pub(crate) fn with_slot(expr: &str, symbol: &str, slot: usize) -> Option<String> {
    let open = expr.find(&format!("{symbol}("))? + symbol.len() + 1;
    let (mut depth, mut quoted, mut escaped) = (1usize, false, false);
    for (i, c) in expr[open..].char_indices() {
        match (quoted, c) {
            (true, _) if escaped => escaped = false,
            (true, '\\') => escaped = true,
            (_, '"') => quoted = !quoted,
            (false, '(') => depth += 1,
            (false, ')') => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            let at = open + i;
            return Some(format!("{}, {slot}usize{}", &expr[..at], &expr[at..]));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_slot_lands_inside_the_call_it_names() {
        let e = r#"(f_ref(v0, "a)\"(b")).map_err(AlmideString::from)"#;
        assert_eq!(with_slot(e, "f_ref", 3).unwrap(), r#"(f_ref(v0, "a)\"(b", 3usize)).map_err(AlmideString::from)"#);
        assert_eq!(with_slot(e, "g_ref", 3), None);
    }

    #[test]
    fn only_a_literal_slot_key_read_of_the_document_is_hinted() {
        let v = ValueId;
        let ptr = || crate::Repr::Ptr { layout: crate::LayoutId::new(0) };
        let lit = |d: u32, s: &str| Op::Alloc { dst: v(d), repr: ptr(), init: Init::Str(s.into()) };
        let read = |d: u32, doc: u32, k: u32| Op::CallFn { dst: Some(v(d)), name: "value.__field".into(), args: vec![CallArg::Handle(v(doc)), CallArg::Handle(v(k))], result: None };
        let func = MirFunction {
            params: vec![crate::MirParam { value: v(0), repr: ptr() }],
            ops: vec![lit(1, "b"), read(2, 0, 1), lit(3, "zz"), read(4, 0, 3), read(5, 2, 1), read(6, 0, 1)],
            ..Default::default()
        };
        let borrowed = BTreeSet::from([v(2), v(4), v(5)]);
        let got = hints(&func, &borrowed, &["a".to_string(), "b".to_string()]);
        assert_eq!(got, BTreeMap::from([(v(2), 1)]));
    }
}
