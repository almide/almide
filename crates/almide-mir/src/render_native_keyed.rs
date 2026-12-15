use crate::{CallArg, MirFunction, Op, ValueId};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
struct Program {
    keyed: BTreeMap<String, Vec<ValueId>>,
    lambdas: BTreeMap<String, usize>,
    fns: BTreeSet<String>,
}

#[derive(Default)]
struct Current {
    reads: BTreeMap<ValueId, usize>,
    func: Option<MirFunction>,
    emptied: BTreeSet<ValueId>,
    guards: Vec<(usize, String)>,
    in_place: BTreeSet<ValueId>,
    arms: BTreeSet<ValueId>,
}

thread_local! {
    static PROGRAM: RefCell<Program> = RefCell::new(Program::default());
    static CURRENT: RefCell<Current> = RefCell::new(Current::default());
}

fn rebound(f: &MirFunction) -> BTreeSet<ValueId> {
    f.ops
        .iter()
        .filter_map(|op| match op {
            Op::SetLocal { local, .. } => Some(*local),
            _ => None,
        })
        .collect()
}

fn fixed_params(f: &MirFunction) -> BTreeSet<ValueId> {
    let rebound = rebound(f);
    f.params.iter().map(|p| p.value).filter(|v| !rebound.contains(v)).collect()
}

fn dispatch_reads(f: &MirFunction) -> BTreeMap<ValueId, ValueId> {
    let fixed = fixed_params(f);
    let mut defs: BTreeMap<ValueId, usize> = BTreeMap::new();
    for op in &f.ops {
        let set = match op {
            Op::SetLocal { local, .. } => Some(*local),
            op => crate::mir_ops::defined_value(op),
        };
        if let Some(v) = set {
            *defs.entry(v).or_default() += 1;
        }
    }
    let once = |v: &ValueId| defs.get(v) == Some(&1);
    let zero: BTreeSet<ValueId> = f
        .ops
        .iter()
        .filter_map(|op| match op {
            Op::ConstInt { dst, value: 0 } if once(dst) => Some(*dst),
            _ => None,
        })
        .collect();
    let reads: BTreeMap<ValueId, ValueId> = f
        .ops
        .iter()
        .filter_map(|op| match op {
            Op::ListGetScalar { dst, list, idx } if fixed.contains(list) && zero.contains(idx) && once(dst) => Some((*dst, *list)),
            _ => None,
        })
        .collect();
    reads
        .into_iter()
        .filter(|(dst, env)| {
            f.ops.iter().any(|op| {
                matches!(op, Op::CallIndirect { table_idx, args, .. }
                    if table_idx == dst && matches!(args.first(), Some(CallArg::Handle(e)) if e == env))
            })
        })
        .collect()
}

fn may_key(f: &MirFunction, sigs: &crate::render_native::NativeSigs) -> bool {
    let narrow = sigs
        .get(f.name.as_str())
        .is_some_and(|(ps, r)| ps.iter().chain(r.iter()).any(|k| k.narrow_rust().is_some()));
    !f.name.starts_with("__lambda_") && f.name != "main" && !narrow
}

pub(crate) fn set_program(user_fns: &BTreeMap<&str, &MirFunction>, sigs: &crate::render_native::NativeSigs) {
    let lambdas: BTreeMap<String, usize> = user_fns
        .keys()
        .filter(|n| n.starts_with("__lambda_"))
        .enumerate()
        .map(|(i, n)| (n.to_string(), i))
        .collect();
    let candidates: Vec<&MirFunction> = user_fns.values().copied().filter(|f| may_key(f, sigs)).collect();
    let keyed = candidates
        .iter()
        .map(|f| (f.name.clone(), dispatch_reads(f).into_values().collect::<BTreeSet<ValueId>>()))
        .filter(|(_, set)| !set.is_empty());
    let keyed = keyed
        .map(|(n, set)| {
            let order = user_fns[n.as_str()].params.iter().map(|p| p.value).filter(|v| set.contains(v)).collect();
            (n, order)
        })
        .collect();
    let fns = user_fns.keys().map(|n| n.to_string()).collect();
    PROGRAM.with(|p| *p.borrow_mut() = Program { keyed, lambdas, fns });
    CURRENT.with(|c| *c.borrow_mut() = Current::default());
}

pub(crate) fn begin_fn(func: &MirFunction, arms: &BTreeSet<ValueId>) {
    let params: BTreeMap<ValueId, usize> = PROGRAM.with(|p| {
        p.borrow().keyed.get(&func.name).map(|ks| ks.iter().enumerate().map(|(i, v)| (*v, i)).collect()).unwrap_or_default()
    });
    let reads = if params.is_empty() {
        BTreeMap::new()
    } else {
        dispatch_reads(func).into_iter().filter_map(|(r, p)| params.get(&p).map(|k| (r, *k))).collect()
    };
    CURRENT.with(|c| *c.borrow_mut() = Current { reads, func: Some(func.clone()), emptied: BTreeSet::new(), guards: Vec::new(), in_place: BTreeSet::new(), arms: arms.clone() });
}

pub(crate) fn cell_read_takes(d: ValueId, (cell, kind): (ValueId, crate::render_native::NTy), tys: &BTreeMap<ValueId, crate::render_native::NTy>) -> bool {
    let program_fn = |n: &str| PROGRAM.with(|p| p.borrow().fns.contains(n));
    CURRENT.with(|c| {
        let mut c = c.borrow_mut();
        let end = c.func.as_ref().and_then(|func| {
            let at = load_at(func, d)?;
            crate::native_cell_window::take_window(func, at, (d, cell, kind), tys, &program_fn)
        });
        end.is_some_and(|x| c.emptied.insert(x))
    })
}

pub(crate) fn cell_read_borrows(d: ValueId, (cell, kind): (ValueId, crate::render_native::NTy), tys: &BTreeMap<ValueId, crate::render_native::NTy>, guard: String) -> bool {
    let program_fn = |n: &str| PROGRAM.with(|p| p.borrow().fns.contains(n));
    CURRENT.with(|c| {
        let mut c = c.borrow_mut();
        let last = c.func.as_ref().and_then(|func| {
            let at = load_at(func, d)?;
            crate::native_cell_window::borrow_window(func, at, (d, cell, kind), tys, &program_fn)
        });
        last.map(|l| {
            c.guards.push((l, guard));
            c.in_place.insert(d);
        }).is_some()
    })
}

pub(crate) fn in_place(v: ValueId) -> bool {
    CURRENT.with(|c| c.borrow().in_place.contains(&v)) || crate::render_native_borrow_read::ref_dup(v)
}

pub(crate) fn guards_through(i: usize) -> Vec<String> {
    CURRENT.with(|c| {
        let mut c = c.borrow_mut();
        let (done, open): (Vec<_>, Vec<_>) = std::mem::take(&mut c.guards).into_iter().partition(|(l, _)| *l <= i);
        c.guards = open;
        done.into_iter().map(|(_, g)| g).collect()
    })
}

pub(crate) fn dies_at_store(src: ValueId, value: ValueId, t: crate::render_native::NTy) -> bool {
    CURRENT.with(|c| {
        let c = c.borrow();
        let dies = c.func.as_ref().and_then(|func| {
            let at = func.ops.iter().position(|op| matches!(op, Op::Prim { kind: crate::PrimKind::Store { .. }, args, .. } if args.get(1) == Some(&value)))?;
            Some(crate::render_native_move::last_use(func, at, src, t, &c.arms))
        });
        dies.unwrap_or(false)
    })
}

fn load_at(func: &MirFunction, d: ValueId) -> Option<usize> {
    func.ops.iter().position(|op| matches!(op, Op::Prim { kind: crate::PrimKind::LoadHandle, dst: Some(x), .. } if *x == d))
}

pub(crate) fn cell_emptied(x: ValueId) -> bool {
    CURRENT.with(|c| c.borrow().emptied.contains(&x))
}

pub(crate) fn read_key(d: ValueId) -> Option<usize> {
    CURRENT.with(|c| c.borrow().reads.get(&d).copied())
}

pub(crate) fn call_head(name: &str, args: &[CallArg], callee: &MirFunction) -> Option<String> {
    let ks = PROGRAM.with(|p| p.borrow().keyed.get(name).cloned())?;
    let mut known = false;
    let keys: Vec<String> = ks
        .iter()
        .map(|kp| {
            let pos = callee.params.iter().position(|p| p.value == *kp);
            let arg = pos.and_then(|i| match args.get(i) {
                Some(CallArg::Handle(v)) => Some(*v),
                _ => None,
            });
            let lambda = arg.and_then(crate::native_hof::lambda_of);
            let key = lambda.and_then(|l| PROGRAM.with(|p| p.borrow().lambdas.get(&l).map(|i| i.to_string())));
            known |= key.is_some();
            format!("{{ {} }}", key.unwrap_or_else(|| "-1".to_string()))
        })
        .collect();
    known.then(|| format!("{}__k::<{}>", crate::render_native::mangle(name), keys.join(", ")))
}

pub(crate) fn specialize(func: &MirFunction, rendered: String) -> Result<String, crate::lower::LowerError> {
    let Some(ks) = PROGRAM.with(|p| p.borrow().keyed.get(&func.name).cloned()) else { return Ok(rendered) };
    let m = crate::render_native::mangle(&func.name);
    let head = format!("fn {m}(");
    let (true, Some(sig_end)) = (rendered.starts_with(&head), rendered.find(" {\n")) else {
        return Err(crate::render_native::wall(format!("native: keyed dispatch of `{}`: the rendered signature is not found", func.name)));
    };
    let consts: Vec<String> = (0..ks.len()).map(|i| format!("const K{i}: i64")).collect();
    let body = rendered.replacen(&head, &format!("fn {m}__k<{}>(", consts.join(", ")), 1);
    let sig = rendered[..sig_end].replace("(mut ", "(").replace(", mut ", ", ");
    let args: Vec<String> = func.params.iter().map(|p| crate::render_native::var(p.value)).collect();
    let unknown: Vec<&str> = ks.iter().map(|_| "{ -1 }").collect();
    Ok(format!("{body}\n#[inline(always)]\n{sig} {{\n    {m}__k::<{}>({})\n}}\n", unknown.join(", "), args.join(", ")))
}
