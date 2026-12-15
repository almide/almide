use std::collections::HashMap;

use wasm_encoder::reencode::{Reencode, RoundtripReencoder};
use wasm_encoder::{Function, Instruction, ValType};
use wasmparser::{BinaryReader, FunctionBody, Operator};

pub(crate) fn declare_used(f: Function, params: u32) -> Function {
    match rewrite(&f, params) {
        Some((new, renames, ops)) => {
            let origin: Vec<u32> = (0..ops).collect();
            crate::witness::anchor::retarget(&f, &new, &origin, Some(&renames));
            new
        }
        None => f,
    }
}

fn rewrite(f: &Function, params: u32) -> Option<(Function, HashMap<u32, u32>, u32)> {
    let raw = f.clone().into_raw_body();
    let body = FunctionBody::new(BinaryReader::new(&raw, 0));
    let mut declared: Vec<ValType> = Vec::new();
    for group in body.get_locals_reader().ok()? {
        let (n, t) = group.ok()?;
        let t = RoundtripReencoder.val_type(t).ok()?;
        declared.extend(std::iter::repeat_n(t, n as usize));
    }
    let ops: Vec<Operator<'_>> = body.get_operators_reader().ok()?.into_iter().collect::<Result<_, _>>().ok()?;
    let mut used = vec![false; declared.len()];
    for op in &ops {
        if let Some(at) = local_of(op).and_then(|l| l.checked_sub(params)) {
            *used.get_mut(at as usize)? = true;
        }
    }
    if used.iter().all(|&u| u) {
        return None;
    }

    let mut types: Vec<ValType> = Vec::new();
    for (t, _) in declared.iter().zip(&used).filter(|(_, u)| **u) {
        if !types.contains(t) {
            types.push(*t);
        }
    }
    let mut groups: Vec<(u32, ValType)> = Vec::new();
    let mut renames: HashMap<u32, u32> = HashMap::new();
    let mut next = params;
    for &t in &types {
        let from = next;
        for (i, _) in declared.iter().enumerate().filter(|&(i, d)| used[i] && *d == t) {
            renames.insert(params + i as u32, next);
            next += 1;
        }
        groups.push((next - from, t));
    }
    for (i, _) in used.iter().enumerate().filter(|(_, u)| !**u) {
        renames.insert(params + i as u32, next);
        next += 1;
    }

    let mut out = Function::new(groups);
    let name = |l: u32| renames.get(&l).copied().unwrap_or(l);
    let count = ops.len() as u32;
    for op in ops {
        let inst = match op {
            Operator::LocalGet { local_index } => Instruction::LocalGet(name(local_index)),
            Operator::LocalSet { local_index } => Instruction::LocalSet(name(local_index)),
            Operator::LocalTee { local_index } => Instruction::LocalTee(name(local_index)),
            other => RoundtripReencoder.instruction(other).ok()?,
        };
        out.instruction(&inst);
    }
    Some((out, renames, count))
}

fn local_of(op: &Operator<'_>) -> Option<u32> {
    match op {
        Operator::LocalGet { local_index }
        | Operator::LocalSet { local_index }
        | Operator::LocalTee { local_index } => Some(*local_index),
        _ => None,
    }
}

pub(crate) fn rename_init(sites: &str, anchors: &str, renames: &HashMap<u64, HashMap<u32, u32>>) -> String {
    let places: Vec<&str> = anchors.split(';').collect();
    sites
        .split(';')
        .enumerate()
        .map(|(n, site)| {
            let serial = places
                .get(n)
                .and_then(|a| a.split_whitespace().next())
                .and_then(|a| a.split_once('@'))
                .and_then(|(k, _)| k.parse::<u64>().ok());
            let Some(map) = serial.and_then(|k| renames.get(&k)) else { return site.to_string() };
            site.split(' ')
                .map(|t| match (t.chars().next(), t.get(1..).and_then(|v| v.parse::<u32>().ok())) {
                    (Some(c @ ('v' | 'f')), Some(l)) => format!("{c}{}", map.get(&l).copied().unwrap_or(l)),
                    _ => t.to_string(),
                })
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect::<Vec<_>>()
        .join(";")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn declared(f: &Function) -> Vec<(u32, wasmparser::ValType)> {
        let raw = f.clone().into_raw_body();
        FunctionBody::new(BinaryReader::new(&raw, 0)).get_locals_reader().unwrap().into_iter().map(Result::unwrap).collect()
    }

    fn named(f: &Function) -> Vec<u32> {
        let raw = f.clone().into_raw_body();
        let body = FunctionBody::new(BinaryReader::new(&raw, 0));
        body.get_operators_reader().unwrap().into_iter().filter_map(|op| local_of(&op.unwrap())).collect()
    }

    #[test]
    fn only_the_locals_the_body_names_stay_declared() {
        let mut f = Function::new([(24, ValType::I32), (16, ValType::I64), (8, ValType::F64), (8, ValType::I32)]);
        f.instructions().local_get(0).local_set(4).local_get(27).local_set(28).local_get(50).local_tee(4).drop().end();
        let new = declare_used(f, 2);
        assert_eq!(declared(&new), vec![(2, wasmparser::ValType::I32), (2, wasmparser::ValType::I64)]);
        assert_eq!(named(&new), vec![0, 2, 4, 5, 3, 2]);
    }

    #[test]
    fn a_body_that_names_every_local_is_left_alone() {
        let mut f = Function::new([(1, ValType::I32)]);
        f.instructions().i32_const(1).local_set(0).end();
        let before = f.clone().into_raw_body();
        assert_eq!(declare_used(f, 0).into_raw_body(), before);
    }

    #[test]
    fn a_fill_site_names_its_locals_by_their_new_numbers() {
        let renames = HashMap::from([(7, HashMap::from([(40, 3), (41, 4)]))]);
        let sites = "h12 w8 n2 r0 s0 s1;h12 w8 v40 r0 f40 t8;h12 w8 v41 r0 f41 t8";
        let anchors = "7@10 7@20 7@30;7@40 7@50;-";
        assert_eq!(rename_init(sites, anchors, &renames), "h12 w8 n2 r0 s0 s1;h12 w8 v3 r0 f3 t8;h12 w8 v41 r0 f41 t8");
    }

    #[test]
    fn a_dropped_local_never_shares_a_number_with_a_kept_one() {
        let mut f = Function::new([(4, ValType::I32), (3, ValType::I64)]);
        f.instructions().local_get(6).drop().local_get(2).drop().end();
        let (_, renames, _) = rewrite(&f, 0).unwrap();
        let mut to: Vec<u32> = renames.values().copied().collect();
        to.sort_unstable();
        assert_eq!(to, (0..7).collect::<Vec<_>>());
        assert_eq!((renames[&2], renames[&6]), (0, 1));
    }
}
