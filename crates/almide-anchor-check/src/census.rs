use std::collections::HashSet;

use wasmparser::Operator as Op;

use crate::decode::{is_load, store_width, Body};
use crate::{parse_anchors_held, parse_at, At};

/// One class's counts.
#[derive(Default, Debug, Clone, Copy)]
pub struct Tally {
    pub accesses: usize,
    pub located: usize,
    pub header: usize,
    pub bulk: usize,
    /// Of `located`, the accesses only a linear certificate locates.
    pub linear: usize,
}

/// The census of one artifact: certified frames, runtime routines.
#[derive(Default, Debug, Clone, Copy)]
pub struct Census {
    pub frames: Tally,
    pub routines: Tally,
}

fn offset(op: &Op<'_>) -> Option<u64> {
    if let Some((_, off)) = store_width(op) {
        return Some(off);
    }
    if !is_load(op) {
        return None;
    }
    Some(match op {
        Op::I32Load { memarg }
        | Op::I64Load { memarg }
        | Op::F32Load { memarg }
        | Op::F64Load { memarg }
        | Op::I32Load8S { memarg }
        | Op::I32Load8U { memarg }
        | Op::I32Load16S { memarg }
        | Op::I32Load16U { memarg }
        | Op::I64Load8S { memarg }
        | Op::I64Load8U { memarg }
        | Op::I64Load16S { memarg }
        | Op::I64Load16U { memarg }
        | Op::I64Load32S { memarg }
        | Op::I64Load32U { memarg }
        | Op::V128Load { memarg } => memarg.offset,
        _ => return None,
    })
}

fn located(anchors: &str) -> Result<HashSet<At>, String> {
    let (_, init, bounds, _, _, _) = parse_anchors_held(anchors)?;
    let fields = crate::fields_anchors(anchors);
    let mut out = HashSet::new();
    for t in [init.as_str(), bounds.as_str(), fields.as_str()]
        .into_iter()
        .flat_map(|l| l.split(|c: char| c.is_whitespace() || c == ';' || c == '|'))
        .filter(|t| !t.is_empty())
    {
        if let Ok(Some(at)) = parse_at(t) {
            out.insert(at);
        }
    }
    Ok(out)
}

/// The census of `bodies` against `anchors`.
pub fn census(bodies: &[Body<'_>], anchors: &str) -> Result<Census, String> {
    census_with(bodies, anchors, &HashSet::new())
}

/// [`census`] with the accesses a verified linear certificate covers.
pub fn census_with(bodies: &[Body<'_>], anchors: &str, linear: &HashSet<At>) -> Result<Census, String> {
    let mut at = located(anchors)?;
    at.extend(crate::runs::located(bodies, anchors, &mut crate::Report::default())?);
    let (_, _, _, _, _, rc) = parse_anchors_held(anchors)?;
    let frames: HashSet<usize> = rc.map(|(_, _, f, _, _, _)| f.into_iter().map(|(p, _)| p).collect()).unwrap_or_default();
    let mut c = Census::default();
    for (func, b) in bodies.iter().enumerate() {
        let t = if frames.contains(&func) { &mut c.frames } else { &mut c.routines };
        for (k, op) in b.ops.iter().enumerate() {
            let bulk = matches!(op, Op::MemoryCopy { .. } | Op::MemoryFill { .. });
            let Some(off) = offset(op).or(bulk.then_some(0)) else { continue };
            t.accesses += 1;
            let here = at.contains(&At { func, op: k });
            let before_call = b.ops.get(k + 1).is_some_and(|o| matches!(o, Op::Call { .. })) && at.contains(&At { func, op: k + 1 });
            if here || before_call {
                t.located += 1;
            } else if linear.contains(&At { func, op: k }) {
                t.located += 1;
                t.linear += 1;
            } else if bulk {
                t.bulk += 1;
            } else if off < 12 && b.args[k].first().copied().flatten().is_some_and(|p| matches!(b.ops[p], Op::LocalGet { .. })) {
                t.header += 1;
            }
        }
    }
    Ok(c)
}
