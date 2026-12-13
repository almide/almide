use crate::render_native::{var, NTy};
use crate::{CallArg, MirFunction, Op, ValueId};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Edited,
    Refilled,
}

type Site = (Kind, ValueId, ValueId, usize);

thread_local! {
    static SITES: std::cell::RefCell<BTreeMap<usize, Site>> = const { std::cell::RefCell::new(BTreeMap::new()) };
    static KEYS: std::cell::RefCell<BTreeMap<usize, ValueId>> = const { std::cell::RefCell::new(BTreeMap::new()) };
    static CALL_KEYS: std::cell::RefCell<BTreeMap<usize, ValueId>> = const { std::cell::RefCell::new(BTreeMap::new()) };
    static DONE: std::cell::RefCell<BTreeSet<usize>> = const { std::cell::RefCell::new(BTreeSet::new()) };
}

pub(crate) fn begin(func: &MirFunction) {
    let sites = if crate::render_native_move::drill_no_moves() { BTreeMap::new() } else { sites(func) };
    let key = |i: &usize| match &func.ops[*i] {
        Op::CallFn { args, .. } => match args.get(1) {
            Some(CallArg::Handle(k)) => Some((*i, *k)),
            _ => None,
        },
        _ => None,
    };
    KEYS.with(|k| *k.borrow_mut() = sites.keys().filter_map(key).collect());
    let calls = if crate::render_native_move::drill_no_moves() { BTreeMap::new() } else { (0..func.ops.len()).filter_map(|i| key(&i)).collect() };
    CALL_KEYS.with(|k| *k.borrow_mut() = calls);
    SITES.with(|s| *s.borrow_mut() = sites);
    DONE.with(|d| d.borrow_mut().clear());
}

fn site_at(func: &MirFunction, j: usize) -> Option<(usize, Site)> {
    let Op::SetLocal { local: s, src: d } = func.ops.get(j)? else { return None };
    let i = (0..j).rev().find(|&k| !crate::native_move_params::is_release(&func.ops[k], *s))?;
    let Op::CallFn { dst: Some(made), args, .. } = &func.ops[i] else { return None };
    let mut vs = Vec::new();
    crate::mir_ops::op_values(&func.ops[i], &mut vs);
    let kind = match (vs.iter().filter(|v| *v == s).count(), args.first()) {
        (0, _) if i + 1 < j => Kind::Refilled,
        (0, _) => return None,
        (1, Some(CallArg::Handle(first))) if first == s => Kind::Edited,
        _ => return None,
    };
    let reads = func.ops.iter().enumerate().filter(|(k, o)| {
        vs.clear();
        crate::mir_ops::op_values(o, &mut vs);
        *k != i && vs.contains(d)
    });
    (made == d && s != d && func.ret != Some(*d) && reads.count() == 1).then_some((i, (kind, *s, *d, j)))
}

fn sites(func: &MirFunction) -> BTreeMap<usize, Site> {
    (0..func.ops.len()).filter_map(|j| site_at(func, j)).collect()
}

fn symbol(name: &str) -> Option<&'static str> {
    crate::native_floor::declared(name)
        .map(|f| f.symbol.as_str())
        .or_else(|| crate::native_hof::of(name).map(|h| h.symbol.as_str()))
}

pub(crate) fn refills(func: &MirFunction, j: usize) -> bool {
    let Some((i, (Kind::Refilled, ..))) = site_at(func, j) else { return false };
    let Op::CallFn { name, .. } = &func.ops[i] else { return false };
    symbol(name).is_some_and(|s| crate::native_floor::refill_twin(s).is_some())
}

pub(crate) fn done(i: usize) -> bool {
    DONE.with(|d| d.borrow().contains(&i))
}

fn names(text: &str, name: &str) -> bool {
    let ident = |c: char| c.is_ascii_alphanumeric() || c == '_';
    text.match_indices(name).any(|(at, _)| {
        !text[..at].chars().next_back().is_some_and(ident) && !text[at + name.len()..].chars().next().is_some_and(ident)
    })
}

fn shared_key(i: usize, kind: Kind, twin: &str, rest: &str) -> Option<(String, Vec<&'static str>, String)> {
    if kind != Kind::Edited { return None; }
    let key = KEYS.with(|k| k.borrow().get(&i).copied())?;
    let place = crate::render_native_addr::str_field_of(key)?;
    let owned = [format!("{place}.clone()"), format!("AlmideString::from({})", var(key))];
    let after = owned.iter().find_map(|o| rest.strip_prefix(o.as_str())).filter(|a| a.is_empty() || a.starts_with(", "))?;
    let (keyed, items) = crate::native_floor::shared_key_twin(twin)?;
    Some((keyed, items, format!("&{place}{after}")))
}

pub(crate) fn rewrite(i: usize, tys: &BTreeMap<ValueId, NTy>, out: &mut String, start: usize, used_shims: &mut Vec<&'static str>) {
    let Some((kind, s, d, rebind)) = SITES.with(|m| m.borrow().get(&i).copied()) else {
        return str_key(i, tys, out, start, used_shims);
    };
    let Some(text) = out.get(start..) else { return };
    let (slot, head) = (var(s), format!("let mut {}: ", var(d)));
    let body = text.trim_end_matches('\n');
    let line_at = body.rfind('\n').map_or(0, |n| n + 1);
    let line = &body[line_at..];
    let indent = &line[..line.len() - line.trim_start().len()];
    let Some(stmt) = line.trim_start().strip_prefix(&head).and_then(|l| l.strip_suffix(");")) else { return };
    let Some((_, call)) = stmt.split_once(" = ") else { return };
    let Some((symbol, args)) = call.split_once('(') else { return };
    let base = symbol.strip_suffix("_static").unwrap_or(symbol);
    let (twin, rest) = match kind {
        Kind::Edited => {
            let moved = [format!("std::mem::take(&mut {slot}), "), format!("{slot}, ")];
            let Some(rest) = moved.iter().find_map(|m| args.strip_prefix(m.as_str())) else { return };
            (crate::native_floor::in_place_twin(base), rest)
        }
        Kind::Refilled if tys.get(&s).is_some() && tys.get(&s) == tys.get(&d) => (crate::native_floor::refill_twin(base), args),
        Kind::Refilled => return,
    };
    let Some((twin, items)) = twin.filter(|_| !names(rest, &slot)) else { return };
    let (twin, items, rest) = match shared_key(i, kind, &twin, rest) {
        Some((keyed, items, rest)) => (keyed, items, rest),
        None => (twin, items, rest.to_string()),
    };
    let sep = if rest.is_empty() { "" } else { ", " };
    let edited = format!("{}{indent}{twin}(&mut {slot}{sep}{rest});\n", &body[..line_at]);
    out.truncate(start);
    out.push_str(&edited);
    used_shims.extend(items);
    DONE.with(|m| m.borrow_mut().insert(rebind));
}

fn str_key(i: usize, tys: &BTreeMap<ValueId, NTy>, out: &mut String, start: usize, used_shims: &mut Vec<&'static str>) {
    let Some(key) = CALL_KEYS.with(|k| k.borrow().get(&i).copied()) else { return };
    if tys.get(&key) != Some(&NTy::StrRef) {
        return;
    }
    let Some(text) = out.get(start..) else { return };
    let body = text.trim_end_matches('\n');
    let line_at = body.rfind('\n').map_or(0, |n| n + 1);
    let line = &body[line_at..];
    let Some((head, call)) = line.split_once(" = ") else { return };
    if !head.trim_start().starts_with("let mut ") || !call.ends_with(");") {
        return;
    }
    let Some((symbol, args)) = call.split_once('(') else { return };
    let Some((first, rest)) = args.split_once(", ") else { return };
    if first.contains(['(', '<', '[', '{']) && !first.starts_with("std::mem::take(&mut ") {
        return;
    }
    let copied = format!("AlmideString::from({})", var(key));
    let Some(after) = rest.strip_prefix(copied.as_str()).filter(|a| a.starts_with(", ") || *a == ");") else { return };
    let Some((twin, items)) = crate::native_floor::str_key_twin(symbol)
        .or_else(|| crate::native_hof::static_str_key_twin(symbol)) else { return };
    let edited = format!("{}{head} = {twin}({first}, {}{after}\n", &body[..line_at], var(key));
    out.truncate(start);
    out.push_str(&edited);
    used_shims.extend(items);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_borrowed_string_key_twin_is_paired_from_the_signatures() {
        let twin = |s: &str| crate::native_floor::str_key_twin(s).map(|t| t.0);
        assert_eq!(twin("almide_rt_map_set").as_deref(), Some("almide_rt_map_set_str"));
        assert_eq!(twin("almide_rt_map_get"), None);
        assert_eq!(twin("almide_rt_map_set_str"), None);
    }

    #[test]
    fn an_identifier_is_matched_whole() {
        assert!(names("f(v1, &v12)", "v1"));
        assert!(!names("f(v12, v21)", "v1"));
        assert!(names("v1", "v1"));
        assert!(!names("__env_v1", "v1"));
    }

    fn v(n: u32) -> ValueId {
        ValueId(n)
    }

    fn call(dst: u32, args: Vec<CallArg>) -> Op {
        Op::CallFn { dst: Some(v(dst)), name: "m.f".into(), args, result: None }
    }

    #[test]
    fn a_site_is_a_call_released_and_rebound_into_one_slot() {
        let rebind = Op::SetLocal { local: v(1), src: v(2) };
        let f = |ops: Vec<Op>| MirFunction { name: "f".into(), ops, ..Default::default() };
        let edited = f(vec![call(2, vec![CallArg::Handle(v(1)), CallArg::Imm(3)]), Op::Drop { v: v(1) }, rebind.clone()]);
        assert_eq!(site_at(&edited, 2), Some((0, (Kind::Edited, v(1), v(2), 2))));
        let refilled = f(vec![call(2, vec![CallArg::Imm(0)]), Op::Drop { v: v(1) }, rebind.clone()]);
        assert_eq!(site_at(&refilled, 2), Some((0, (Kind::Refilled, v(1), v(2), 2))));
        let second = f(vec![call(2, vec![CallArg::Imm(0), CallArg::Handle(v(1))]), rebind.clone()]);
        assert_eq!(site_at(&second, 1), None);
        let twice = f(vec![call(2, vec![CallArg::Handle(v(1)), CallArg::Handle(v(1))]), rebind.clone()]);
        assert_eq!(site_at(&twice, 1), None);
        let handed_on = f(vec![call(2, vec![CallArg::Imm(0)]), rebind.clone()]);
        assert_eq!(site_at(&handed_on, 1), None);
        let read = f(vec![call(2, vec![CallArg::Imm(0)]), rebind.clone(), Op::Dup { dst: v(4), src: v(2) }]);
        assert_eq!(site_at(&read, 1), None);
        let between = f(vec![call(2, vec![CallArg::Imm(0)]), Op::ConstInt { dst: v(5), value: 1 }, rebind]);
        assert_eq!(site_at(&between, 2), None);
    }
}
