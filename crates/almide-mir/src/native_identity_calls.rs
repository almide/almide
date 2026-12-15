use crate::{CallArg, MirFunction, Op, ValueId};
use std::collections::BTreeMap;

pub(crate) fn inline(functions: &mut [MirFunction]) {
    let identities = identities(functions);
    if identities.is_empty() {
        return;
    }
    for f in functions.iter_mut() {
        let root = crate::render_native_borrow_read::roots(f);
        let copies: Vec<(usize, Op)> = (0..f.ops.len())
            .filter_map(|i| as_copy(&f.ops[i], &identities).filter(|_| only_lent(f, i, &root)).map(|c| (i, c)))
            .collect();
        for (i, c) in copies {
            f.ops[i] = c;
        }
    }
}

fn identities(functions: &[MirFunction]) -> BTreeMap<String, usize> {
    let mut out: BTreeMap<String, usize> = BTreeMap::new();
    loop {
        let before = out.len();
        for f in functions {
            if out.contains_key(&f.name) || crate::native_test_harness::raw_panic(&f.name) {
                continue;
            }
            if let Some(k) = returned_param(f, &out) {
                out.insert(f.name.clone(), k);
            }
        }
        if out.len() == before {
            return out;
        }
    }
}

fn returned_param(f: &MirFunction, known: &BTreeMap<String, usize>) -> Option<usize> {
    let [op] = f.ops.as_slice() else { return None };
    let Op::Dup { dst, src } = as_copy(op, known).unwrap_or_else(|| op.clone()) else { return None };
    if f.ret != Some(dst) || !f.owned_params.is_empty() {
        return None;
    }
    f.params.iter().position(|p| p.value == src)
}

fn only_lent(f: &MirFunction, i: usize, root: &BTreeMap<ValueId, ValueId>) -> bool {
    let Some(d) = crate::mir_ops::defined_value(&f.ops[i]) else { return false };
    f.ret != Some(d)
        && !f.ops.iter().any(|o| matches!(o, Op::SetLocal { local: x, .. } | Op::Consume { v: x } | Op::MakeUnique { v: x } if *x == d))
        && crate::render_native_borrow_read::last_borrowing_use(f, i, d, root).is_some()
}

fn as_copy(op: &Op, identities: &BTreeMap<String, usize>) -> Option<Op> {
    let Op::CallFn { dst: Some(dst), name, args, .. } = op else { return None };
    let k = *identities.get(name)?;
    let CallArg::Handle(src) = args.get(k)? else { return None };
    let src: ValueId = *src;
    Some(Op::Dup { dst: *dst, src })
}
