use super::{WitnessRecorder, push_decline, push_recorded};
use crate::emitter::Emitter;

pub(crate) struct HelperWitness {
    name: String,
    kind: &'static str,
    lent: &'static [u32],
}

impl HelperWitness {
    pub(crate) fn new(name: String, kind: &'static str, lent: &'static [u32]) -> Option<Self> {
        super::collecting().then_some(Self { name, kind, lent })
    }

    pub(crate) fn arm(&self) -> WitnessRecorder {
        let mut w = WitnessRecorder::new();
        for &l in self.lent {
            w.param_lent(l);
        }
        w
    }
}

pub(crate) struct Footprint {
    dec: Vec<u32>,
    owned: Vec<u32>,
}

pub(crate) fn footprint(em: &Emitter<'_>) -> Footprint {
    use crate::work::Helper as H;
    let base = em.work.helper_base.get();
    let mut dec: Vec<u32> = em
        .work
        .helpers
        .borrow()
        .iter()
        .enumerate()
        .filter(|(_, h)| {
            matches!(
                h,
                H::DropList { .. }
                    | H::DropShape { .. }
                    | H::DropMapSpine { .. }
                    | H::DropEntries { .. }
                    | H::DropFn { .. }
                    | H::DropCell { .. }
                    | H::DropHttpCall
            )
        })
        .map(|(p, _)| base + p as u32)
        .collect();
    dec.push(crate::F_DEC_FLAT);
    let owned = em
        .calls
        .iter()
        .map(|&i| &em.table.infos[i])
        .filter(|info| info.ret.is_some_and(|t| em.rc_droppable(t)))
        .map(|info| info.wasm_index)
        .collect();
    Footprint { dec, owned }
}

fn rc_calls(f: &wasm_encoder::Function, fp: &Footprint) -> Option<(usize, usize, usize)> {
    use wasm_encoder::Encode;
    let mut encoded = Vec::new();
    f.encode(&mut encoded);
    let pos = encoded.iter().position(|b| b & 0x80 == 0)? + 1;
    let body = wasmparser::FunctionBody::new(wasmparser::BinaryReader::new(&encoded[pos..], 0));
    let mut reader = body.get_operators_reader().ok()?;
    let mut n = (0, 0, 0);
    while !reader.eof() {
        if let wasmparser::Operator::Call { function_index: k } = reader.read().ok()? {
            if k == crate::F_INC {
                n.0 += 1;
            } else if fp.dec.contains(&k) {
                n.1 += 1;
            } else if fp.owned.contains(&k) {
                n.2 += 1;
            }
        }
    }
    Some(n)
}

fn audited(w: &WitnessRecorder, fp: &Footprint, f: &wasm_encoder::Function) -> bool {
    rc_calls(f, fp) == Some(w.event_totals())
}

pub(crate) fn finish(hw: Option<HelperWitness>, w: Option<WitnessRecorder>, fp: Option<Footprint>, f: &wasm_encoder::Function, anchor_serial: u64) {
    let (Some(hw), Some(w), Some(fp)) = (hw, w, fp) else { return };
    crate::witness::anchor::name(anchor_serial, &hw.name);
    if audited(&w, &fp, f) {
        push_recorded(&hw.name, w);
        crate::witness::rc::frame(anchor_serial, &hw.name);
    } else {
        push_decline(&hw.name, &format!("{}:rc-unrecorded", hw.kind));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(calls: &[u32]) -> wasm_encoder::Function {
        let mut f = wasm_encoder::Function::new([]);
        for &k in calls {
            f.instructions().i32_const(0).call(k);
        }
        f.instructions().end();
        f
    }

    fn verdict(calls: &[u32], w: &WitnessRecorder) -> bool {
        let fp = Footprint { dec: vec![crate::F_DEC_FLAT], owned: vec![900] };
        audited(w, &fp, &body(calls))
    }

    #[test]
    fn the_certificate_stands_only_when_the_bytes_hold_exactly_the_recorded_rc_calls() {
        let hw = HelperWitness { name: String::new(), kind: "display", lent: &[0] };
        let mut w = hw.arm();
        w.temp_discarded();
        assert_eq!(w.certificate(), "\nid\n");
        assert!(verdict(&[900, crate::F_DEC_FLAT], &w));
        for extra in [crate::F_DEC_FLAT, crate::F_INC, 900] {
            assert!(!verdict(&[900, crate::F_DEC_FLAT, extra], &w), "an unrecorded call {extra}");
        }
        assert!(!verdict(&[900], &w));
        assert!(verdict(&[7, 900, 8, crate::F_DEC_FLAT], &w));
    }
}
