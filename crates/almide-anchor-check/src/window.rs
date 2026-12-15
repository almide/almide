use std::collections::HashMap;

use wasmparser::{BlockType, Operator as Op};

use crate::decode::{arm_branches_out, store_width, Body};

#[derive(Clone, Debug, PartialEq, Eq)]
enum Tm {
    L(u32),
    G(u32),
    K(i128),
    M(&'static str, u64, Box<Tm>),
    U(&'static str, Box<Tm>),
    B(&'static str, Box<Tm>, Box<Tm>),
}

fn modelled(op: &Op<'_>) -> Option<(usize, &'static str)> {
    Some(match op {
        Op::I64ExtendI32U => (1, "ext_u"),
        Op::I32WrapI64 => (1, "wrap"),
        Op::I32Add => (2, "add32"),
        Op::I32Mul => (2, "mul32"),
        Op::I32DivU => (2, "divu32"),
        Op::I32Shl => (2, "shl32"),
        Op::I32ShrU => (2, "shru32"),
        Op::I32GeU => (2, "geu32"),
        Op::I64GeU => (2, "geu64"),
        _ => return None,
    })
}

fn name(op: &Op<'_>) -> String {
    let s = format!("{op:?}");
    s.split([' ', '{', '(']).next().unwrap_or("?").to_string()
}

fn opaque(op: &Op<'_>) -> Option<(usize, &'static str)> {
    let n = name(op);
    let numeric = ["I32", "I64", "F32", "F64"].iter().any(|p| n.starts_with(p));
    let excluded = ["Load", "Store", "Const", "Atomic", "TruncSat"].iter().any(|p| n.contains(p));
    if !numeric || excluded {
        return None;
    }
    const UNARY: &[&str] = &[
        "Eqz", "Clz", "Ctz", "Popcnt", "Abs", "Neg", "Ceil", "Floor", "Trunc", "Nearest", "Sqrt", "WrapI64", "ExtendI32S", "ExtendI32U", "Extend8S",
        "Extend16S", "Extend32S", "TruncF32S", "TruncF32U", "TruncF64S", "TruncF64U", "ConvertI32S", "ConvertI32U", "ConvertI64S", "ConvertI64U",
        "DemoteF64", "PromoteF32", "ReinterpretF32", "ReinterpretF64", "ReinterpretI32", "ReinterpretI64",
    ];
    let arity = if UNARY.iter().any(|u| &n[3..] == *u) { 1 } else { 2 };
    Some((arity, Box::leak(n.into_boxed_str())))
}

fn load(op: &Op<'_>) -> Option<(&'static str, u32, u64)> {
    Some(match op {
        Op::I32Load { memarg } => ("i32", 4, memarg.offset),
        Op::I64Load { memarg } => ("i64", 8, memarg.offset),
        Op::F32Load { memarg } => ("f32", 4, memarg.offset),
        Op::F64Load { memarg } => ("f64", 8, memarg.offset),
        Op::I32Load8U { memarg } => ("i32_8u", 1, memarg.offset),
        Op::I32Load8S { memarg } => ("i32_8s", 1, memarg.offset),
        Op::I32Load16U { memarg } => ("i32_16u", 2, memarg.offset),
        Op::I32Load16S { memarg } => ("i32_16s", 2, memarg.offset),
        Op::I64Load8U { memarg } => ("i64_8u", 1, memarg.offset),
        Op::I64Load8S { memarg } => ("i64_8s", 1, memarg.offset),
        Op::I64Load16U { memarg } => ("i64_16u", 2, memarg.offset),
        Op::I64Load16S { memarg } => ("i64_16s", 2, memarg.offset),
        Op::I64Load32U { memarg } => ("i64_32u", 4, memarg.offset),
        Op::I64Load32S { memarg } => ("i64_32s", 4, memarg.offset),
        _ => return None,
    })
}

pub(crate) fn is_access(op: &Op<'_>) -> bool {
    load(op).is_some() || store_width(op).is_some_and(|(w, _)| w <= 8)
}

enum Stop {
    Underflow,
    Blocked,
}

struct Run {
    facts: Vec<Tm>,
    addr: Tm,
    off: u64,
    width: u32,
}

fn pop(stack: &mut Vec<Tm>) -> Result<Tm, Stop> {
    stack.pop().ok_or(Stop::Underflow)
}

fn run(b: &Body<'_>, s: usize, acc: usize, exits: bool) -> Result<Run, Stop> {
    let d = b.depth[acc];
    let mut stack: Vec<Tm> = Vec::new();
    let mut env: HashMap<u32, Tm> = HashMap::new();
    let mut facts: Vec<Tm> = Vec::new();
    let mut j = s;
    while j < acc {
        let op = &b.ops[j];
        if b.depth[j] != d {
            return Err(Stop::Blocked);
        }
        if let Op::If { blockty } = op {
            if !matches!(blockty, BlockType::Empty) {
                return Err(Stop::Blocked);
            }
            let end = (j + 1..b.ops.len()).find(|&k| b.depth[k] == d + 1 && matches!(b.ops[k], Op::End | Op::Else)).ok_or(Stop::Blocked)?;
            if !matches!(b.ops[end], Op::End) || end >= acc || !matches!(b.ops[end - 1], Op::Unreachable) || arm_branches_out(&b.ops, &b.depth, j, end).is_some() {
                return Err(Stop::Blocked);
            }
            let plain = |o: &Op<'_>| {
                matches!(
                    o,
                    Op::I32Const { .. }
                        | Op::I64Const { .. }
                        | Op::LocalGet { .. }
                        | Op::LocalSet { .. }
                        | Op::LocalTee { .. }
                        | Op::GlobalGet { .. }
                        | Op::GlobalSet { .. }
                        | Op::Call { .. }
                        | Op::Drop
                ) || is_access(o)
                    || modelled(o).is_some()
                    || opaque(o).is_some()
            };
            if !b.ops[j + 1..end - 1].iter().all(plain) {
                return Err(Stop::Blocked);
            }
            facts.push(pop(&mut stack)?);
            j = end + 1;
            continue;
        }
        match op {
            Op::LocalGet { local_index } => stack.push(env.get(local_index).cloned().unwrap_or(Tm::L(*local_index))),
            Op::LocalSet { local_index } => {
                let v = pop(&mut stack)?;
                env.insert(*local_index, v);
            }
            Op::LocalTee { local_index } => {
                let v = stack.last().cloned().ok_or(Stop::Underflow)?;
                env.insert(*local_index, v);
            }
            Op::GlobalGet { global_index } => stack.push(Tm::G(*global_index)),
            Op::I32Const { value } => stack.push(Tm::K(i128::from(*value as u32))),
            Op::I64Const { value } => stack.push(Tm::K(i128::from(*value as u64))),
            Op::Drop => {
                pop(&mut stack)?;
            }
            Op::BrIf { .. } if exits => facts.push(pop(&mut stack)?),
            _ => {
                if let Some((k, _, off)) = load(op) {
                    let a = pop(&mut stack)?;
                    stack.push(Tm::M(k, off, Box::new(a)));
                } else if let Some((arity, n)) = modelled(op).or_else(|| opaque(op)) {
                    if arity == 1 {
                        let a = pop(&mut stack)?;
                        stack.push(Tm::U(n, Box::new(a)));
                    } else {
                        let y = pop(&mut stack)?;
                        let x = pop(&mut stack)?;
                        stack.push(Tm::B(n, Box::new(x), Box::new(y)));
                    }
                } else {
                    return Err(Stop::Blocked);
                }
            }
        }
        j += 1;
    }
    if j != acc {
        return Err(Stop::Blocked);
    }
    let op = &b.ops[acc];
    if let Some((_, width, off)) = load(op) {
        let addr = pop(&mut stack)?;
        return Ok(Run { facts, addr, off, width });
    }
    if let Some((width, off)) = store_width(op) {
        pop(&mut stack)?;
        let addr = pop(&mut stack)?;
        return Ok(Run { facts, addr, off, width });
    }
    Err(Stop::Blocked)
}

fn flat(t: &Tm, atoms: &mut Vec<Tm>, c: &mut i128) {
    match t {
        Tm::B("add32", a, b) => {
            flat(a, atoms, c);
            flat(b, atoms, c);
        }
        Tm::K(k) => *c += k,
        other => atoms.push(other.clone()),
    }
}

fn is_len(t: &Tm, base: &Tm) -> bool {
    matches!(t, Tm::M("i32", 4, a) if **a == *base)
}

fn is_count(t: &Tm, base: &Tm, s: i128) -> bool {
    if s == 1 && is_len(t, base) {
        return true;
    }
    match t {
        Tm::B("divu32", l, k) => is_len(l, base) && **k == Tm::K(s),
        Tm::B("shru32", l, k) => is_len(l, base) && matches!(**k, Tm::K(n) if (0..32).contains(&n) && (1i128 << n) == s),
        _ => false,
    }
}

fn bounded(facts: &[Tm], ix: &Tm, base: &Tm, s: i128) -> bool {
    facts.iter().any(|f| match f {
        Tm::B("geu32", y, cnt) => **y == *ix && is_count(cnt, base, s),
        Tm::B("geu64", x, cnt) => {
            let Tm::U("ext_u", cnt) = &**cnt else { return false };
            let same = matches!(ix, Tm::U("wrap", x2) if **x2 == **x) || matches!(&**x, Tm::U("ext_u", y) if **y == *ix);
            same && is_count(cnt, base, s)
        }
        _ => false,
    })
}

fn scaled(t: &Tm) -> (Tm, i128) {
    if let Tm::B(op, a, k) = t {
        if let Tm::K(n) = **k {
            if *op == "mul32" {
                return ((**a).clone(), n);
            }
            if *op == "shl32" && (0..32).contains(&n) {
                return ((**a).clone(), 1i128 << n);
            }
        }
    }
    (t.clone(), 1)
}

pub(crate) fn reads(b: &Body<'_>, s: usize, acc: usize) -> bool {
    run(b, s, acc, false).is_ok()
}

pub(crate) fn reads_past_exits(b: &Body<'_>, s: usize, acc: usize) -> bool {
    run(b, s, acc, true).is_ok()
}

fn recognised(r: &Run) -> bool {
    let (mut atoms, mut c) = (Vec::new(), 0i128);
    flat(&r.addr, &mut atoms, &mut c);
    let [x, y] = atoms.as_slice() else { return false };
    let (off, w) = (i128::from(r.off), i128::from(r.width));
    let pair = |base: &Tm, sx: &Tm| {
        let (ix, s) = scaled(sx);
        s > 0 && s < (1i128 << 32) && c >= 0 && c + off >= 12 && c + off - 12 + w <= s && bounded(&r.facts, &ix, base, s)
    };
    pair(x, y) || pair(y, x)
}

fn propose(b: &Body<'_>, acc: usize) -> Option<usize> {
    let d = b.depth[acc];
    let lo = acc.saturating_sub(160);
    let mut s = acc;
    while s > lo {
        s -= 1;
        if b.depth[s] > d {
            continue;
        }
        if b.depth[s] < d {
            return None;
        }
        match run(b, s, acc, false) {
            Err(Stop::Underflow) => {}
            Err(Stop::Blocked) => return None,
            Ok(r) if recognised(&r) => return Some(s),
            Ok(_) => {}
        }
    }
    None
}

/// One proposed window: the function's position among the defined
/// functions, the access instruction's ordinal in it, and the window's bytes.
pub struct Window {
    pub func: usize,
    pub access: usize,
    pub bytes: Vec<u8>,
}

/// [`windows`] of the module `wasm`, decoded and validated here.
pub fn shipped(wasm: &[u8]) -> Result<(usize, Vec<Window>), String> {
    let bodies = crate::decode(wasm)?;
    Ok(windows(wasm, &bodies))
}

/// Every load and store of `bodies`, and the windows proposed for them:
/// `(accesses seen, windows)`. `wasm` is the module the bodies were decoded
/// from.
pub fn windows(wasm: &[u8], bodies: &[Body<'_>]) -> (usize, Vec<Window>) {
    let (mut seen, mut out) = (0, Vec::new());
    for (func, b) in bodies.iter().enumerate() {
        for (acc, op) in b.ops.iter().enumerate() {
            if !is_access(op) {
                continue;
            }
            seen += 1;
            if let Some(start) = propose(b, acc) {
                let hi = b.at.get(acc + 1).copied().unwrap_or(b.end);
                out.push(Window { func, access: acc, bytes: wasm[b.at[start]..hi].to_vec() });
            }
        }
    }
    (seen, out)
}
