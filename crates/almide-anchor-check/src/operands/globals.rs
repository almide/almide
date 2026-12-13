use std::collections::HashSet;
use std::rc::Rc;

use wasmparser::Operator as Op;

use crate::decode::Body;

#[derive(Clone)]
pub(crate) struct GlobalSets {
    imports: u32,
    sets: Rc<Vec<Option<HashSet<u32>>>>,
}

impl GlobalSets {
    pub(crate) fn call_may_set(&self, op: &Op<'_>, g: u32) -> bool {
        match op {
            Op::Call { function_index } | Op::ReturnCall { function_index } => match function_index.checked_sub(self.imports) {
                None => false,
                Some(d) => self.sets.get(d as usize).is_none_or(|s| s.as_ref().is_none_or(|s| s.contains(&g))),
            },
            Op::CallIndirect { .. } | Op::ReturnCallIndirect { .. } => true,
            _ => false,
        }
    }
}

pub(crate) fn global_sets(bodies: &[Body<'_>], imports: u32) -> GlobalSets {
    let mut sets: Vec<Option<HashSet<u32>>> = bodies
        .iter()
        .map(|b| {
            Some(
                b.ops
                    .iter()
                    .filter_map(|op| match op {
                        Op::GlobalSet { global_index } => Some(*global_index),
                        _ => None,
                    })
                    .collect(),
            )
        })
        .collect();
    loop {
        let mut changed = false;
        for i in 0..bodies.len() {
            if sets[i].is_none() {
                continue;
            }
            let mut any = false;
            let mut add: HashSet<u32> = HashSet::new();
            for op in &bodies[i].ops {
                match op {
                    Op::Call { function_index } | Op::ReturnCall { function_index } => {
                        if let Some(d) = function_index.checked_sub(imports) {
                            match sets.get(d as usize) {
                                Some(Some(s)) => add.extend(s.iter().copied()),
                                _ => any = true,
                            }
                        }
                    }
                    Op::CallIndirect { .. } | Op::ReturnCallIndirect { .. } => any = true,
                    _ => {}
                }
            }
            if any {
                sets[i] = None;
                changed = true;
            } else if let Some(own) = sets[i].as_mut() {
                let before = own.len();
                own.extend(add);
                changed |= own.len() != before;
            }
        }
        if !changed {
            break;
        }
    }
    GlobalSets { imports, sets: Rc::new(sets) }
}
