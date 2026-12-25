use std::collections::HashSet;

use wasmparser::{BlockType, MemArg, Operator as Op};

use crate::{At, Body, Ctx, Report};

const COUNT: u64 = 4;
const PAYLOAD: u64 = 12;

type Want<'w> = &'w dyn Fn(&Op<'_>) -> bool;

fn get(l: u32) -> impl Fn(&Op<'_>) -> bool {
    move |o| matches!(o, Op::LocalGet { local_index } if *local_index == l)
}

fn set(l: u32) -> impl Fn(&Op<'_>) -> bool {
    move |o| matches!(o, Op::LocalSet { local_index } if *local_index == l)
}

fn tee(l: u32) -> impl Fn(&Op<'_>) -> bool {
    move |o| matches!(o, Op::LocalTee { local_index } if *local_index == l)
}

fn int(n: i32) -> impl Fn(&Op<'_>) -> bool {
    move |o| matches!(o, Op::I32Const { value } if *value == n)
}

fn word(m: &MemArg, off: u64) -> bool {
    m.offset == off
}

fn read_local(b: &Body<'_>, k: usize) -> Result<u32, String> {
    match b.ops.get(k) {
        Some(Op::LocalGet { local_index }) => Ok(*local_index),
        other => Err(format!("run: instruction {k} is {other:?}, not a local's read")),
    }
}

fn set_local(b: &Body<'_>, k: usize) -> Result<u32, String> {
    match b.ops.get(k) {
        Some(Op::LocalSet { local_index }) => Ok(*local_index),
        other => Err(format!("run: instruction {k} is {other:?}, not a local's write")),
    }
}

fn distinct(locals: &[u32]) -> Result<(), String> {
    match locals.iter().collect::<HashSet<_>>().len() == locals.len() {
        true => Ok(()),
        false => Err(format!("run: its locals {locals:?} are not distinct")),
    }
}

impl Ctx<'_, '_> {
    fn swap_run(&self, at: At) -> Result<[usize; 4], String> {
        let b = self.body(at)?;
        let from_zero = matches!(b.ops[at.op], Op::I64GeU);
        let head = at.op.checked_sub(if from_zero { 6 } else { 10 }).ok_or("swap run: no room for the guard")?;
        let top = if from_zero { head } else { head + 3 };
        let (hi, block) = (read_local(b, top)?, read_local(b, top + 1)?);
        let lo = if from_zero { None } else { Some(read_local(b, head)?) };
        if let Some(lo) = lo {
            let ordered: [Want<'_>; 3] = [&get(lo), &get(hi), &|o| matches!(o, Op::I64GeU)];
            self.expect(b, head, &ordered, "swap run order")?;
            self.expect(b, at.op, &[&|o| matches!(o, Op::I32Or)], "swap run order")?;
        }
        let guard: [Want<'_>; 7] = [
            &get(hi),
            &get(block),
            &|o| matches!(o, Op::I32Load { memarg } if word(memarg, COUNT)),
            &int(3),
            &|o| matches!(o, Op::I32ShrU),
            &|o| matches!(o, Op::I64ExtendI32U),
            &|o| matches!(o, Op::I64GeU),
        ];
        self.expect(b, top, &guard, "swap run guard")?;
        self.expect(b, at.op + 1, &[&|o| matches!(o, Op::If { blockty: BlockType::Empty })], "swap run guard")?;
        let end = self.aborting_end(b, at.op + 2)?;
        let back = set_local(b, end + 7)?;
        let turn = end + if from_zero { 10 } else { 15 };
        let front = set_local(b, turn - 1)?;
        let held = set_local(b, turn + 3)?;
        let mut locals = vec![hi, block, front, back, held];
        locals.extend(lo);
        distinct(&locals)?;
        self.slot_pointer(b, end + 1, block, Some(hi), back)?;
        self.slot_pointer(b, end + 8, block, lo, front)?;
        self.exchange(b, turn, [front, back, held])?;
        Ok([turn + 2, turn + 6, turn + 7, turn + 10])
    }

    fn aborting_end(&self, b: &Body<'_>, from: usize) -> Result<usize, String> {
        let inside = *b.depth.get(from).ok_or("swap run: nothing follows the guard")?;
        let end = (from..b.ops.len())
            .find(|&k| b.depth[k] == inside && matches!(b.ops[k], Op::End | Op::Else))
            .ok_or("swap run: the guard's `if` has no end")?;
        if !matches!(b.ops[end], Op::End) {
            return Err("swap run: the guard's `if` has an `else`".into());
        }
        if !matches!(b.ops[end - 1], Op::Unreachable) || b.depth[end - 1] != inside {
            return Err("swap run: the guard's `if` does not end in `unreachable`".into());
        }
        Ok(end)
    }

    fn slot_pointer(&self, b: &Body<'_>, at: usize, block: u32, slot: Option<u32>, to: u32) -> Result<(), String> {
        self.expect(b, at, &[&get(block)], "swap run pointer")?;
        let Some(slot) = slot else {
            return self.expect(b, at + 1, &[&set(to)], "swap run pointer");
        };
        let scaled: [Want<'_>; 6] = [
            &get(slot),
            &|o| matches!(o, Op::I32WrapI64),
            &int(3),
            &|o| matches!(o, Op::I32Shl),
            &|o| matches!(o, Op::I32Add),
            &set(to),
        ];
        self.expect(b, at + 1, &scaled, "swap run pointer")
    }

    fn exchange(&self, b: &Body<'_>, turn: usize, [front, back, held]: [u32; 3]) -> Result<(), String> {
        let load = |o: &Op<'_>| matches!(o, Op::I64Load { memarg } if word(memarg, PAYLOAD));
        let store = |o: &Op<'_>| matches!(o, Op::I64Store { memarg } if word(memarg, PAYLOAD));
        let walk: [Want<'_>; 22] = [
            &|o| matches!(o, Op::Loop { blockty: BlockType::Empty }),
            &get(front),
            &load,
            &set(held),
            &get(front),
            &get(back),
            &load,
            &store,
            &get(back),
            &get(held),
            &store,
            &get(front),
            &int(8),
            &|o| matches!(o, Op::I32Add),
            &tee(front),
            &get(back),
            &int(8),
            &|o| matches!(o, Op::I32Sub),
            &tee(back),
            &|o| matches!(o, Op::I32LtU),
            &|o| matches!(o, Op::BrIf { relative_depth: 0 }),
            &|o| matches!(o, Op::End),
        ];
        self.expect(b, turn, &walk, "swap run")
    }

    fn copy_run(&self, at: At) -> Result<[usize; 2], String> {
        let b = self.body(at)?;
        let head = at.op.checked_sub(18).ok_or("copy run: no room for the guard")?;
        let (count, to, from) = (read_local(b, head)?, read_local(b, head + 4)?, read_local(b, head + 12)?);
        let (walk_to, walk_from, stop) = (set_local(b, at.op + 3)?, set_local(b, at.op + 5)?, set_local(b, at.op + 14)?);
        distinct(&[count, to, from, walk_to, walk_from, stop])?;
        let add = |o: &Op<'_>| matches!(o, Op::I32Add);
        let and = |o: &Op<'_>| matches!(o, Op::I32And);
        let len = |o: &Op<'_>| matches!(o, Op::I32Load { memarg } if word(memarg, COUNT));
        let shr = |o: &Op<'_>| matches!(o, Op::I32ShrU);
        let wide = |o: &Op<'_>| matches!(o, Op::I64ExtendI32U);
        let fits = |o: &Op<'_>| matches!(o, Op::I64LeU);
        let run: [Want<'_>; 47] = [
            &get(count),
            &|o| matches!(o, Op::I64Const { value: 2 }),
            &|o| matches!(o, Op::I64GeU),
            &get(count),
            &get(to),
            &len,
            &int(3),
            &shr,
            &wide,
            &fits,
            &and,
            &get(count),
            &get(from),
            &len,
            &int(3),
            &shr,
            &wide,
            &fits,
            &and,
            &|o| matches!(o, Op::If { blockty: BlockType::Empty }),
            &get(to),
            &set(walk_to),
            &get(from),
            &set(walk_from),
            &get(to),
            &get(count),
            &|o| matches!(o, Op::I32WrapI64),
            &int(-2),
            &and,
            &int(3),
            &|o| matches!(o, Op::I32Shl),
            &add,
            &set(stop),
            &|o| matches!(o, Op::Loop { blockty: BlockType::Empty }),
            &get(walk_to),
            &get(walk_from),
            &|o| matches!(o, Op::V128Load { memarg } if word(memarg, PAYLOAD)),
            &|o| matches!(o, Op::V128Store { memarg } if word(memarg, PAYLOAD)),
            &get(walk_from),
            &int(16),
            &add,
            &set(walk_from),
            &get(walk_to),
            &int(16),
            &add,
            &tee(walk_to),
            &get(stop),
        ];
        self.expect(b, head, &run, "copy run")?;
        let tail: [Want<'_>; 3] = [
            &|o| matches!(o, Op::I32LtU),
            &|o| matches!(o, Op::BrIf { relative_depth: 0 }),
            &|o| matches!(o, Op::End),
        ];
        self.expect(b, head + run.len(), &tail, "copy run tail")?;
        Ok([head + 36, head + 37])
    }

    fn shift_run(&self, at: At) -> Result<[usize; 2], String> {
        let b = self.body(at)?;
        let head = at.op.checked_sub(10).ok_or("shift run: no room for the guard")?;
        let (count, block) = (read_local(b, head)?, read_local(b, head + 4)?);
        let (walk, stop) = (set_local(b, at.op + 3)?, set_local(b, at.op + 10)?);
        distinct(&[count, block, walk, stop])?;
        let add = |o: &Op<'_>| matches!(o, Op::I32Add);
        let run: [Want<'_>; 34] = [
            &get(count),
            &|o| matches!(o, Op::I64Const { value: 1 }),
            &|o| matches!(o, Op::I64GeU),
            &get(count),
            &get(block),
            &|o| matches!(o, Op::I32Load { memarg } if word(memarg, COUNT)),
            &int(3),
            &|o| matches!(o, Op::I32ShrU),
            &|o| matches!(o, Op::I64ExtendI32U),
            &|o| matches!(o, Op::I64LtU),
            &|o| matches!(o, Op::I32And),
            &|o| matches!(o, Op::If { blockty: BlockType::Empty }),
            &get(block),
            &set(walk),
            &get(block),
            &get(count),
            &|o| matches!(o, Op::I32WrapI64),
            &int(3),
            &|o| matches!(o, Op::I32Shl),
            &add,
            &set(stop),
            &|o| matches!(o, Op::Loop { blockty: BlockType::Empty }),
            &get(walk),
            &get(walk),
            &|o| matches!(o, Op::I64Load { memarg } if word(memarg, PAYLOAD + 8)),
            &|o| matches!(o, Op::I64Store { memarg } if word(memarg, PAYLOAD)),
            &get(walk),
            &int(8),
            &add,
            &tee(walk),
            &get(stop),
            &|o| matches!(o, Op::I32LtU),
            &|o| matches!(o, Op::BrIf { relative_depth: 0 }),
            &|o| matches!(o, Op::End),
        ];
        self.expect(b, head, &run, "shift run")?;
        Ok([head + 24, head + 25])
    }
}

fn line<'t>(text: &'t str, name: &str) -> Result<&'t str, String> {
    let mut found = text.lines().filter_map(|l| if l == name { Some("") } else { l.strip_prefix(name)?.strip_prefix(' ') });
    let first = found.next().unwrap_or("");
    match found.next() {
        None => Ok(first),
        Some(_) => Err(format!("anchors: two `{name}` lines")),
    }
}

fn sites(text: &str, name: &str) -> Result<Vec<At>, String> {
    line(text, name)?
        .split_whitespace()
        .map(|t| crate::parse_at(t)?.ok_or_else(|| format!("anchors: an unlocated `{name}` site")))
        .collect()
}

pub(crate) fn located(bodies: &[Body<'_>], anchors: &str, rep: &mut Report) -> Result<Vec<At>, String> {
    let ctx = Ctx { bodies, alloc: u32::MAX };
    let mut out = Vec::new();
    for at in sites(anchors, "swaps")? {
        let ops = ctx.swap_run(at).map_err(|e| format!("swap run at {}:{}: {e}", at.func, at.op))?;
        out.extend(ops.map(|op| At { func: at.func, op }));
        rep.swap_runs += 1;
    }
    for at in sites(anchors, "copies")? {
        let ops = ctx.copy_run(at).map_err(|e| format!("copy run at {}:{}: {e}", at.func, at.op))?;
        out.extend(ops.map(|op| At { func: at.func, op }));
        rep.copy_runs += 1;
    }
    for at in sites(anchors, "shifts")? {
        let ops = ctx.shift_run(at).map_err(|e| format!("shift run at {}:{}: {e}", at.func, at.op))?;
        out.extend(ops.map(|op| At { func: at.func, op }));
        rep.shift_runs += 1;
    }
    Ok(out)
}

/// Check the anchor file's `swaps`, `copies` and `shifts` lines over `bodies`.
pub fn check_runs(bodies: &[Body<'_>], anchors: &str, rep: &mut Report) -> Result<(), String> {
    located(bodies, anchors, rep).map(|_| ())
}
