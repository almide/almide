use std::ops::Range;

use almide_ir::IrFunction;

use crate::*;

pub(super) struct Creators<'a> {
    pub(super) fns: &'a [Range<usize>],
    pub(super) main: Range<usize>,
    pub(super) lambdas: &'a [Range<usize>],
    pub(super) entry_fn_indices: &'a [u32],
    pub(super) types: &'a types_table::TypeTable,
}

impl Creators<'_> {
    fn creations(&self, work: &FnWork, main_index: u32) -> Vec<(u32, u32)> {
        let lambda_at: std::collections::HashMap<usize, u32> = work
            .entries
            .borrow()
            .iter()
            .zip(self.entry_fn_indices)
            .filter_map(|(e, &idx)| match e {
                TableEntry::Lambda(j) => Some((*j as usize, idx)),
                _ => None,
            })
            .collect();
        let owners = self
            .fns
            .iter()
            .enumerate()
            .map(|(i, r)| (Some(F_FN_BASE + i as u32), r.clone()))
            .chain(std::iter::once((Some(main_index), self.main.clone())))
            .chain(self.lambdas.iter().enumerate().map(|(k, r)| (lambda_at.get(&k).copied(), r.clone())));
        let mut out = Vec::new();
        for (owner, made) in owners {
            let Some(owner) = owner else { continue };
            out.extend(made.filter_map(|j| lambda_at.get(&j)).map(|&idx| (owner, idx)));
        }
        out
    }
}

pub(super) fn record_decls(
    program_fns: &[(&IrFunction, Option<String>, u32)],
    (main, main_index): (Option<&IrFunction>, u32),
    work: &FnWork,
    stubs: &[imports::Declared],
    creators: &Creators<'_>,
    (pre_declare, bytes): (&[u8], &[u8]),
) {
    use crate::witness::decls::{DeclFn, Declared, PassDecls};
    if !crate::witness::decls::collecting() {
        return;
    }
    let stub_declared = stubs.iter().map(|d| if d.effect { Declared::Effect } else { Declared::Pure }).collect();
    let pre_declare = if stubs.is_empty() { Vec::new() } else { pre_declare.to_vec() };
    let stubs = stubs.iter().map(|d| d.index).collect();
    let class = |f: &IrFunction| Some(if f.declares_effect() { Declared::Effect } else { Declared::Pure });
    let meter = work.meter_reads.borrow();
    let reads = |name: &str| meter.get(name).copied().unwrap_or(0);
    let mut fns: Vec<DeclFn> = program_fns
        .iter()
        .enumerate()
        .map(|(i, (f, qual, _))| DeclFn {
            index: F_FN_BASE + i as u32,
            name: qual.clone().unwrap_or_else(|| f.name.as_str().to_string()),
            declared: if qual.as_deref().is_some_and(|q| q.starts_with("__selfhost_")) { None } else { class(f) },
            meter_clock_reads: reads(&qual.clone().unwrap_or_else(|| f.name.as_str().to_string())),
        })
        .collect();
    fns.push(DeclFn {
        index: main_index,
        name: "main".into(),
        declared: main.map_or(Some(Declared::Pure), class),
        meter_clock_reads: reads("main"),
    });
    for (pos, e) in work.entries.borrow().iter().enumerate() {
        if let (TableEntry::Lambda(j), Some(&index)) = (e, creators.entry_fn_indices.get(pos)) {
            let name = format!("<lambda#{j}>");
            let meter_clock_reads = reads(&name);
            fns.push(DeclFn { index, name, declared: None, meter_clock_reads });
        }
    }
    let creations = creators.creations(work, main_index);
    let lifted = work.lifted.borrow();
    let is_carrier = |ret: Option<SliceTy>| matches!(ret, Some(SliceTy::Result(_, e)) if creators.types.el(e) == STR);
    let carrier_closures = (work.entries.borrow().iter())
        .zip(creators.entry_fn_indices)
        .filter(|(e, _)| matches!(e, TableEntry::Lambda(j) if lifted.get(*j as usize).is_some_and(|l| is_carrier(l.ret))))
        .map(|(_, &index)| index)
        .collect();
    crate::witness::decls::record(PassDecls { fns, stubs, stub_declared, creations, carrier_closures, bytes: bytes.to_vec(), pre_declare });
}

