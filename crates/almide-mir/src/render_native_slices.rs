use crate::lower::layout::{BLOCK_HEADER, BLOCK_LEN_OFFSET, SLOT_SIZE};
use crate::lower::LowerError;
use crate::render_native::{var, wall, NTy};
use crate::{CallArg, IntOp, MirFunction, Op, PrimKind, ValueId};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq)]
enum Step {
    Call { twin: String, pair: bool, items: Vec<&'static str>, body: &'static str },
    Nothing,
    Tag(ValueId),
    Payload { of: ValueId, pair: bool },
    Field { of: ValueId, k: u32 },
    View { twin: String, items: Vec<&'static str>, body: &'static str },
}

thread_local! {
    static PLAN: std::cell::RefCell<(BTreeMap<usize, Step>, BTreeSet<ValueId>, String)> =
        const { std::cell::RefCell::new((BTreeMap::new(), BTreeSet::new(), String::new())) };
}

pub(crate) fn begin(func: &MirFunction, param_tys: &BTreeMap<ValueId, NTy>) {
    let steps = plan(func, param_tys);
    let reads = if steps.is_empty() { BTreeSet::new() } else { crate::render_native_borrow_read::borrow_reads(func) };
    PLAN.with(|p| *p.borrow_mut() = (steps, reads, func.name.clone()));
}

fn plan(func: &MirFunction, param_tys: &BTreeMap<ValueId, NTy>) -> BTreeMap<usize, Step> {
    let mut steps = BTreeMap::new();
    let mut defs: BTreeMap<ValueId, usize> = BTreeMap::new();
    for op in &func.ops {
        if let Some(d) = crate::mir_ops::defined_value(op) {
            *defs.entry(d).or_default() += 1;
        }
    }
    let rebound: BTreeSet<ValueId> = func.ops.iter().filter_map(|op| if let Op::SetLocal { local, .. } = op { Some(*local) } else { None }).collect();
    let fixed = |v: &ValueId| defs.get(v) == Some(&1) && !rebound.contains(v);
    let lent = |v: ValueId| {
        func.params.iter().any(|p| p.value == v)
            && !func.owned_params.contains(&v)
            && !rebound.contains(&v)
            && !defs.contains_key(&v)
            && param_tys.get(&v) == Some(&NTy::StrRef)
    };
    let consts: BTreeMap<ValueId, i64> = func
        .ops
        .iter()
        .filter_map(|op| match op {
            Op::ConstInt { dst, value } if fixed(dst) => Some((*dst, *value)),
            _ => None,
        })
        .collect();
    for (i, op) in func.ops.iter().enumerate() {
        let Op::CallFn { dst: Some(o), name, args, .. } = op else { continue };
        let Some(symbol) = crate::native_floor::declared(name)
            .map(|f| f.symbol.as_str())
            .or_else(|| crate::native_hof::of(name).map(|h| h.symbol.as_str()))
        else {
            continue;
        };
        if let Some((twin, from, items)) = crate::native_floor::view_twin(symbol) {
            if let Some(releases) = read_while_sources_live(func, i, *o, args, &from, &fixed) {
                steps.insert(i, Step::View { twin, items, body: symbol });
                steps.extend(releases.into_iter().map(|j| (j, Step::Nothing)));
            }
            continue;
        }
        let Some((twin, pair, from, items)) = crate::native_floor::slice_twin(symbol) else { continue };
        let sources_lent = args.len() == from.len()
            && args.iter().zip(&from).all(|(a, borrowed_from)| matches!(a, CallArg::Handle(v) if !*borrowed_from || lent(*v)));
        if !sources_lent || !fixed(o) || func.ret == Some(*o) {
            continue;
        }
        if let Some(view) = view_steps(func, i, *o, pair, &consts, &fixed) {
            steps.insert(i, Step::Call { twin, pair, items, body: symbol });
            steps.extend(view);
        }
    }
    steps
}

fn read_while_sources_live(func: &MirFunction, at: usize, o: ValueId, args: &[CallArg], from: &[bool], fixed: &dyn Fn(&ValueId) -> bool) -> Option<Vec<usize>> {
    let sources_fixed = args.len() == from.len()
        && args.iter().zip(from).all(|(a, borrowed_from)| matches!(a, CallArg::Handle(v) if !*borrowed_from || fixed(v)));
    if !sources_fixed || !fixed(&o) || func.ret == Some(o) {
        return None;
    }
    let root = crate::render_native_borrow_read::roots(func);
    let last = crate::render_native_borrow_read::last_borrowing_use(func, at, o, &root).filter(|&l| l > at)?;
    let mut releases = Vec::new();
    let mut vs = Vec::new();
    for (j, op) in func.ops.iter().enumerate().take(last + 1).skip(at + 1) {
        vs.clear();
        crate::mir_ops::op_values(op, &mut vs);
        let ok = if vs.contains(&o) {
            if vs.len() == 1 && crate::native_move_params::is_release(op, o) {
                releases.push(j);
                true
            } else {
                matches!(op, Op::CallFn { .. })
            }
        } else {
            matches!(op, Op::ConstInt { .. } | Op::IntBinOp { .. } | Op::Consume { .. } | Op::Borrow { .. } | Op::MakeUnique { .. })
        };
        if !ok {
            return None;
        }
    }
    let later = func.ops[last + 1..].iter().any(|op| {
        vs.clear();
        crate::mir_ops::op_values(op, &mut vs);
        vs.contains(&o)
    });
    (!later).then_some(releases)
}

fn view_steps(
    func: &MirFunction,
    at: usize,
    o: ValueId,
    pair: bool,
    consts: &BTreeMap<ValueId, i64>,
    fixed: &dyn Fn(&ValueId) -> bool,
) -> Option<BTreeMap<usize, Step>> {
    let (tag, slot0, slot1) = (i64::from(BLOCK_LEN_OFFSET), i64::from(BLOCK_HEADER), i64::from(BLOCK_HEADER + SLOT_SIZE));
    let mut out = BTreeMap::new();
    let mut addr: BTreeMap<ValueId, (ValueId, i64)> = BTreeMap::new();
    let mut pairs: BTreeSet<ValueId> = BTreeSet::new();
    let mut vs = Vec::new();
    for (j, op) in func.ops.iter().enumerate() {
        vs.clear();
        crate::mir_ops::op_values(op, &mut vs);
        let block = |v: &ValueId| *v == o || pairs.contains(v);
        if j == at || !vs.iter().any(|v| block(v) || addr.contains_key(v)) {
            continue;
        }
        let step = match op {
            _ if vs.len() == 1 && block(&vs[0]) && crate::native_move_params::is_release(op, vs[0]) => Step::Nothing,
            Op::Prim { kind: PrimKind::Handle, dst: Some(d), args } if args.len() == 1 && block(&args[0]) && fixed(d) => {
                addr.insert(*d, (args[0], 0));
                Step::Nothing
            }
            Op::IntBinOp { dst, op: IntOp::Add, a, b } if fixed(dst) => {
                let (base, by) = match (addr.get(a), consts.get(b), addr.get(b), consts.get(a)) {
                    (Some(base), Some(by), _, _) | (_, _, Some(base), Some(by)) => (*base, *by),
                    _ => return None,
                };
                addr.insert(*dst, (base.0, base.1 + by));
                Step::Nothing
            }
            Op::Prim { kind: PrimKind::Load { width: 4 }, dst: Some(d), args } if args.len() == 1 && fixed(d) => match addr.get(&args[0]) {
                Some(&(b, off)) if b == o && off == tag => Step::Tag(o),
                _ => return None,
            },
            Op::Prim { kind: PrimKind::LoadHandle, dst: Some(d), args } if args.len() == 1 && fixed(d) => match addr.get(&args[0]) {
                Some(&(b, off)) if b == o && off == slot0 => {
                    if pair {
                        if func.ret == Some(*d) {
                            return None;
                        }
                        pairs.insert(*d);
                    }
                    Step::Payload { of: o, pair }
                }
                Some(&(b, off)) if pairs.contains(&b) && (off == slot0 || off == slot1) => Step::Field { of: b, k: u32::from(off == slot1) },
                _ => return None,
            },
            _ => return None,
        };
        out.insert(j, step);
    }
    Some(out)
}

fn served(i: usize, body: &str) {
    PLAN.with(|p| crate::native_hof::record_served(&p.borrow().2, i, body));
}

fn emit(out: &mut String, indent: usize, line: &str) {
    for _ in 0..indent {
        out.push_str("    ");
    }
    out.push_str(line);
    out.push('\n');
}

pub(crate) fn render(
    i: usize,
    op: &Op,
    tys: &mut BTreeMap<ValueId, NTy>,
    out: &mut String,
    indent: usize,
    used_shims: &mut Vec<&'static str>,
) -> Result<bool, LowerError> {
    let Some(step) = PLAN.with(|p| p.borrow().0.get(&i).cloned()) else { return Ok(false) };
    let dst = crate::mir_ops::defined_value(op);
    match (step, dst) {
        (Step::Nothing, _) => {}
        (Step::Call { twin, pair, items, body }, Some(o)) => {
            let Op::CallFn { args, .. } = op else { return Err(wall("native: a slice view's call is not a call")) };
            let mut codes = Vec::with_capacity(args.len());
            for a in args {
                let CallArg::Handle(v) = a else { return Err(wall("native: a slice view's argument is not a string")) };
                codes.push(match (crate::render_native_move::static_str_operand(*v), tys.get(v)) {
                    (Some(literal), _) => literal,
                    (None, Some(NTy::StrRef)) => var(*v),
                    (None, Some(NTy::Str)) => format!("&{}", var(*v)),
                    (None, other) => return Err(wall(format!("native: a {other:?} argument of a slice view"))),
                });
            }
            used_shims.push(crate::native_floor::floor_header());
            used_shims.extend(items);
            let ty = if pair { "Option<(&str, &str)>" } else { "Option<&str>" };
            emit(out, indent, &format!("let {}: {ty} = {twin}({});", var(o), codes.join(", ")));
            served(i, body);
        }
        (Step::View { twin, items, body }, Some(o)) => {
            let Op::CallFn { args, .. } = op else { return Err(wall("native: a string view's call is not a call")) };
            let mut codes = Vec::with_capacity(args.len());
            for a in args {
                let CallArg::Handle(v) = a else { return Err(wall("native: a string view's argument is not a string")) };
                codes.push(match (crate::render_native_move::static_str_operand(*v), tys.get(v)) {
                    (Some(literal), _) => literal,
                    (None, Some(NTy::StrRef)) => var(*v),
                    (None, Some(NTy::Str)) => format!("&{}", var(*v)),
                    (None, other) => return Err(wall(format!("native: a {other:?} argument of a string view"))),
                });
            }
            used_shims.push(crate::native_floor::floor_header());
            used_shims.extend(items);
            tys.insert(o, NTy::StrRef);
            emit(out, indent, &format!("let {}: &str = {twin}({});", var(o), codes.join(", ")));
            served(i, body);
        }
        (Step::Tag(o), Some(d)) => {
            tys.insert(d, NTy::I64);
            emit(out, indent, &format!("let mut {}: i64 = {}.is_some() as i64;", var(d), var(o)));
        }
        (Step::Payload { of, pair: true }, Some(d)) => {
            emit(out, indent, &format!("let {}: (&str, &str) = {}.unwrap_or((\"\", \"\"));", var(d), var(of)));
        }
        (Step::Payload { of, pair: false }, Some(d)) => slice(d, &format!("{}.unwrap_or(\"\")", var(of)), tys, out, indent),
        (Step::Field { of, k }, Some(d)) => slice(d, &format!("{}.{k}", var(of)), tys, out, indent),
        (step, None) => return Err(wall(format!("native: the slice view step {step:?} binds nothing"))),
    }
    Ok(true)
}

fn slice(d: ValueId, code: &str, tys: &mut BTreeMap<ValueId, NTy>, out: &mut String, indent: usize) {
    if PLAN.with(|p| p.borrow().1.contains(&d)) {
        tys.insert(d, NTy::StrRef);
        emit(out, indent, &format!("let mut {}: &str = {code};", var(d)));
    } else {
        tys.insert(d, NTy::Str);
        emit(out, indent, &format!("let mut {}: AlmideString = AlmideString::from({code});", var(d)));
    }
}
