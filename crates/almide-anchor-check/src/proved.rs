use std::collections::HashMap;

use wasmparser::{BinaryReader, Operator as Op, OperatorsReader, Parser, Payload, TypeRef};

use crate::decode::Body;

const PROOF: &str = include_str!("generated/StructuralDecode.v");

pub(crate) type ProvedLine = (Option<u32>, Option<u32>);

fn list(name: &str) -> Result<Vec<u8>, String> {
    let head = format!("Definition {name}_bytes : list Z :=");
    let rest = PROOF.split_once(head.as_str()).map(|(_, r)| r).ok_or_else(|| format!("proved: the proof script has no `{name}_bytes`"))?;
    let (Some(open), Some(close)) = (rest.find('['), rest.find(']')) else {
        return Err(format!("proved: `{name}_bytes` is not a bracketed list"));
    };
    rest[open + 1..close]
        .split(';')
        .map(|t| t.trim().parse::<u8>().map_err(|_| format!("proved: `{name}_bytes` holds `{}`, which is not a byte", t.trim())))
        .collect()
}

fn instructions(bytes: &[u8]) -> Result<Vec<Op<'_>>, String> {
    let mut r = OperatorsReader::new(BinaryReader::new(bytes, 0));
    let mut out = Vec::new();
    while !r.eof() {
        out.push(r.read().map_err(|e| format!("proved: the proof script's bytes do not decode: {e}"))?);
    }
    Ok(out)
}

#[derive(Default)]
struct Renames {
    funcs: HashMap<u32, u32>,
    globals: HashMap<u32, u32>,
    exit: Option<u32>,
}

fn renamed(map: &mut HashMap<u32, u32>, proved: u32, shipped: u32) -> bool {
    match map.get(&proved) {
        Some(&s) => s == shipped,
        None => {
            if map.values().any(|&s| s == shipped) {
                return false;
            }
            map.insert(proved, shipped);
            true
        }
    }
}

/// Where a held body is not byte for byte its list: the call and the global
/// sites that carry another index, the out-of-memory addresses other than the
/// probe's, and the exit calls in front of traps. All zero: the list's bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Differences {
    pub calls: usize,
    pub globals: usize,
    pub addresses: usize,
    pub exits: usize,
}

fn held(name: &str, shipped: &[Op<'_>], proved: &[Op<'_>], imports: u32, r: &mut Renames) -> Result<Differences, String> {
    let differs = |j: usize, i: usize, what: String| format!("proved: `${name}` is not the proof's `{name}_bytes` at instruction {j} of the list ({i} of the shipped body): {what}");
    let mut d = Differences::default();
    let mut i = 0;
    for (j, p) in proved.iter().enumerate() {
        if matches!(p, Op::Unreachable) {
            if let (Some(Op::I32Const { value: 1 }), Some(Op::Call { function_index })) = (shipped.get(i), shipped.get(i + 1)) {
                if *function_index >= imports {
                    return Err(differs(j, i, format!("the call in front of the trap names function {function_index}, which is not an import")));
                }
                if *r.exit.get_or_insert(*function_index) != *function_index {
                    return Err(differs(j, i, format!("the call in front of the trap names import {function_index}, another names {:?}", r.exit)));
                }
                i += 2;
                d.exits += 1;
            }
        }
        let Some(s) = shipped.get(i) else {
            return Err(differs(j, i, "the shipped body ends".to_string()));
        };
        let same = match (s, p) {
            (Op::Call { function_index: a }, Op::Call { function_index: b }) => {
                d.calls += usize::from(a != b);
                renamed(&mut r.funcs, *b, *a)
            }
            (Op::GlobalGet { global_index: a }, Op::GlobalGet { global_index: b }) | (Op::GlobalSet { global_index: a }, Op::GlobalSet { global_index: b }) => {
                d.globals += usize::from(a != b);
                renamed(&mut r.globals, *b, *a)
            }
            (Op::I32Const { value }, Op::I32Const { value: 0 }) if matches!(proved.get(j + 1), Some(Op::Call { .. })) => {
                d.addresses += usize::from(*value != 0);
                true
            }
            (a, b) => a == b,
        };
        if !same {
            return Err(differs(j, i, format!("{s:?} where the list has {p:?}")));
        }
        i += 1;
    }
    if i != shipped.len() {
        return Err(format!("proved: `${name}` has {} instruction(s) after the last of the proof's `{name}_bytes`", shipped.len() - i));
    }
    Ok(d)
}

fn import_names(wasm: &[u8]) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    for payload in Parser::new(0).parse_all(wasm) {
        if let Payload::ImportSection(r) = payload.map_err(|e| e.to_string())? {
            for i in r.into_imports() {
                let i = i.map_err(|e| e.to_string())?;
                if matches!(i.ty, TypeRef::Func(_)) {
                    out.push(i.name.to_string());
                }
            }
        }
    }
    Ok(out)
}

fn code_bytes(wasm: &[u8]) -> Result<Vec<&[u8]>, String> {
    let mut out = Vec::new();
    for payload in Parser::new(0).parse_all(wasm) {
        if let Payload::CodeSectionEntry(body) = payload.map_err(|e| e.to_string())? {
            let start = body.get_operators_reader().map_err(|e| e.to_string())?.original_position() as usize;
            out.push(&wasm[start..body.range().end as usize]);
        }
    }
    Ok(out)
}

/// A named routine as it ships: its role, its function index, and its
/// instruction bytes.
pub type Shipped = (&'static str, u32, Vec<u8>);

/// The routines the anchor file names, as they ship, and the index of the
/// import named `proc_exit` when the module has one. This is what the proof
/// script's shipped-form decoder is run on (proofs/StructuralShipped.v,
/// proofs/check-shipped-routines.sh): the bytes are the module's own, and
/// nothing here judges them.
pub fn shipped_routines(wasm: &[u8], anchors: &str) -> Result<(Vec<Shipped>, Option<u32>), String> {
    let (alloc, _, _, _, _, rc_lines) = crate::anchors::parse_anchors_held(anchors)?;
    let (dec, free) = crate::anchors::proved_anchors(anchors)?.unwrap_or((None, None));
    let inc = rc_lines.as_ref().and_then(|l| l.0);
    let imports = crate::decode::function_imports(wasm);
    let code = code_bytes(wasm)?;
    let mut out = Vec::new();
    for (name, f) in [("alloc", (alloc != u32::MAX).then_some(alloc)), ("inc", inc), ("dec", dec), ("free", free)] {
        let Some(f) = f else { continue };
        let b = f
            .checked_sub(imports)
            .and_then(|d| code.get(d as usize))
            .ok_or_else(|| format!("proved: `${name}` is named as function {f}, which the module does not define"))?;
        out.push((name, f, b.to_vec()));
    }
    let exit = import_names(wasm)?.iter().position(|n| n == "proc_exit").map(|i| i as u32);
    Ok((out, exit))
}

pub(crate) fn check_proved_routines(
    wasm: &[u8],
    bodies: &[Body<'_>],
    imports: u32,
    alloc: Option<u32>,
    inc: Option<u32>,
    line: ProvedLine,
) -> Result<Vec<(&'static str, Differences)>, String> {
    let (dec, free) = line;
    let mut r = Renames::default();
    let mut n = Vec::new();
    for (name, f) in [("alloc", alloc), ("inc", inc), ("dec", dec), ("free", free)] {
        let Some(f) = f else { continue };
        let b = f
            .checked_sub(imports)
            .and_then(|d| bodies.get(d as usize))
            .ok_or_else(|| format!("proved: `${name}` is named as function {f}, which the module does not define"))?;
        let bytes = list(name)?;
        n.push((name, held(name, &b.ops, &instructions(&bytes)?, imports, &mut r)?));
    }
    if dec.is_some() {
        let bytes = list("dec")?;
        let callee = instructions(&bytes)?.iter().find_map(|o| match o {
            Op::Call { function_index } => Some(*function_index),
            _ => None,
        });
        let through = callee.and_then(|c| r.funcs.get(&c).copied());
        if through.is_none() || through != free {
            return Err(format!("proved: the flat release frees through function {through:?}, and the anchor file names {free:?} as the free routine"));
        }
    }
    if let Some(x) = r.exit {
        let names = import_names(wasm)?;
        match names.get(x as usize).map(String::as_str) {
            Some("proc_exit") => {}
            other => return Err(format!("proved: the call in front of a proved routine's trap names import {x} ({other:?}), not `proc_exit`")),
        }
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn against(name: &str, imports: u32, edit: impl FnOnce(&mut Vec<Op<'_>>)) -> Result<(), String> {
        let bytes = list(name).unwrap();
        let proved = instructions(&bytes).unwrap();
        let mut shipped = proved.clone();
        edit(&mut shipped);
        held(name, &shipped, &proved, imports, &mut Renames::default()).map(|_| ())
    }

    #[test]
    fn the_differences_of_a_held_body_are_counted() {
        let bytes = list("dec").unwrap();
        let proved = instructions(&bytes).unwrap();
        let same = held("dec", &proved, &proved, 0, &mut Renames::default()).unwrap();
        assert_eq!(same, Differences::default());
        let mut shipped = reading_global(&proved, 1);
        exit_call(&mut shipped, 0);
        let d = held("dec", &shipped, &proved, 1, &mut Renames::default()).unwrap();
        assert_eq!(d, Differences { calls: 0, globals: 1, addresses: 0, exits: 1 });
    }

    #[test]
    fn a_body_s_bytes_start_after_its_locals() {
        let wasm = wat::parse_str("(module (func (param i32) (local i32 i64) local.get 0 drop) (func nop))").unwrap();
        let code = code_bytes(&wasm).unwrap();
        assert_eq!(code, vec![&[0x20, 0x00, 0x1a, 0x0b][..], &[0x01, 0x0b][..]]);
    }

    fn at(ops: &[Op<'_>], want: impl Fn(&Op<'_>) -> bool) -> usize {
        ops.iter().position(want).expect("the list holds the instruction")
    }

    #[test]
    fn the_lists_have_the_lengths_the_proof_states() {
        for (name, n) in [("inc", 13), ("dec", 27), ("free", 108), ("alloc", 349)] {
            assert_eq!(instructions(&list(name).unwrap()).unwrap().len(), n, "{name}");
        }
    }

    #[test]
    fn a_list_is_held_to_itself() {
        for name in ["inc", "dec", "free", "alloc"] {
            against(name, 0, |_| {}).unwrap();
        }
    }

    #[test]
    fn renumbered_calls_and_globals_are_held() {
        against("dec", 0, |s| {
            for op in s.iter_mut() {
                match op {
                    Op::Call { function_index } => *function_index = 12,
                    Op::GlobalGet { global_index } => *global_index = 1,
                    _ => {}
                }
            }
        })
        .unwrap();
    }

    fn exit_call(s: &mut Vec<Op<'_>>, f: u32) {
        let trap = at(s, |o| matches!(o, Op::Unreachable));
        s.insert(trap, Op::Call { function_index: f });
        s.insert(trap, Op::I32Const { value: 1 });
    }

    fn reading_global<'a>(ops: &[Op<'a>], g: u32) -> Vec<Op<'a>> {
        ops.iter()
            .cloned()
            .map(|o| match o {
                Op::GlobalGet { .. } => Op::GlobalGet { global_index: g },
                o => o,
            })
            .collect()
    }

    #[test]
    fn the_exit_call_in_front_of_a_trap_is_held_only_for_an_import() {
        against("dec", 2, |s| exit_call(s, 1)).unwrap();
        assert!(against("dec", 2, |s| exit_call(s, 7)).unwrap_err().contains("not an import"));
    }

    #[test]
    fn a_changed_constant_is_refused() {
        let e = against("dec", 0, |s| {
            let k = at(s, |o| matches!(o, Op::I32Const { value: 1 }));
            s[k] = Op::I32Const { value: 2 };
        })
        .unwrap_err();
        assert!(e.contains("is not the proof's `dec_bytes`"), "{e}");
    }

    #[test]
    fn a_dropped_instruction_is_refused() {
        assert!(against("inc", 0, |s| {
            let k = at(s, |o| matches!(o, Op::I32Add));
            s.remove(k);
        })
        .is_err());
        assert!(against("free", 0, |s| {
            s.pop();
        })
        .is_err());
    }

    #[test]
    fn an_instruction_after_the_last_is_refused() {
        assert!(against("inc", 0, |s| s.push(Op::Nop)).unwrap_err().contains("after the last"));
    }

    #[test]
    fn the_out_of_memory_address_may_differ_and_the_exit_code_may_not() {
        against("alloc", 0, |s| {
            for k in 0..s.len() - 1 {
                if matches!((&s[k], &s[k + 1]), (Op::I32Const { value: 0 }, Op::Call { .. })) {
                    s[k] = Op::I32Const { value: 4096 };
                }
            }
        })
        .unwrap();
        assert!(against("alloc", 0, |s| {
            let k = (0..s.len() - 1).find(|&k| matches!((&s[k], &s[k + 1]), (Op::I32Const { value: 1 }, Op::Call { .. }))).unwrap();
            s[k] = Op::I32Const { value: 0 };
        })
        .is_err());
    }

    #[test]
    fn one_renaming_serves_all_four_bodies() {
        let (ib, db) = (list("inc").unwrap(), list("dec").unwrap());
        let (inc, dec) = (instructions(&ib).unwrap(), instructions(&db).unwrap());
        let mut r = Renames::default();
        held("inc", &reading_global(&inc, 1), &inc, 0, &mut r).unwrap();
        held("dec", &reading_global(&dec, 1), &dec, 0, &mut r).unwrap();
        let mut r = Renames::default();
        held("inc", &reading_global(&inc, 1), &inc, 0, &mut r).unwrap();
        assert!(held("dec", &reading_global(&dec, 2), &dec, 0, &mut r).is_err());
    }
}
