use almide_ir::IrExpr;
use wasm_encoder::{BlockType, ValType};

use crate::emitter::Emitter;
use crate::fan_shape::{self as shape, HEAD, MAGIC};
use crate::*;

pub(crate) const OP_FAN_PAR: i32 = 74;

impl Emitter<'_> {
    fn par_to_bits(&mut self, t: SliceTy) {
        let mut i = self.f.instructions();
        match t.val_type() {
            ValType::I64 => {}
            ValType::F64 => {
                i.i64_reinterpret_f64();
            }
            _ => {
                i.i64_extend_i32_u();
            }
        }
    }

    pub(crate) fn lower_fan_par(&mut self, func: &str, args: &[IrExpr]) -> Result<Lowered, EmitError> {
        let Ok(k) = func[crate::fan_par::PAR_PREFIX.len()..].parse::<i64>() else {
            return unsup(&format!("fan-par-name:{func}"));
        };
        let [xs, fallback, caps @ ..] = args else {
            return unsup("fan-par-arity");
        };
        let xs_ty @ SliceTy::List(eh) = self.lower_arg(xs, None, ArgMode::Borrow)? else {
            return unsup("fan-par-xs");
        };
        let hb = self.hold_i32()?;
        self.f.instructions().local_set(hb);
        let Some(out_ty) = slice_ty_of(&fallback.ty, self.types) else {
            return unsup("fan-par-ret");
        };
        let ok = if let SliceTy::Result(ok, _) = out_ty { self.types.el(ok) } else { out_ty };
        let SliceTy::List(rh) = ok else {
            return unsup("fan-par-ret");
        };
        let mut roots = vec![xs_ty, out_ty];
        let mut cap_holds = Vec::with_capacity(caps.len());
        for c in caps {
            let t = self.lower_arg(c, None, ArgMode::Borrow)?;
            self.par_to_bits(t);
            let h = self.hold_i64()?;
            self.f.instructions().local_set(h);
            cap_holds.push(h);
            roots.push(t);
        }
        let Some(table) = shape::table(&roots, self.types) else {
            return unsup("fan-par-shape");
        };
        let bytes: Vec<u8> = table.iter().flat_map(|w| w.to_le_bytes()).collect();
        let shape_at = self.pool.intern_block(&bytes);
        let stride = |t: ETy| i64::from(self.types.el(t).slot_size());
        let (estride, rstride) = (stride(eh), stride(rh));
        self.note_host_op(OP_FAN_PAR);
        let Some(site) = self.resolve_named_fn(&format!("{}{k}", crate::fan_par::SITE_PREFIX)) else {
            return unsup("fan-par-site");
        };
        self.calls.insert(site);
        let ha = self.hold_i32()?;
        let ho = self.hold_i32()?;
        self.f.instructions().i32_const(8 * (HEAD + caps.len()) as i32).call(F_ALLOC).local_set(ha);
        let request = self.witness_par_room();
        {
            let mut i = self.f.instructions();
            let head = [MAGIC, k, caps.len() as i64, i64::from(shape_at), 0, estride, rstride];
            for (j, v) in head.into_iter().enumerate() {
                i.local_get(ha);
                if j == 4 {
                    i.local_get(hb).i64_extend_i32_u();
                } else {
                    i.i64_const(v);
                }
                i.i64_store(slot_memarg(8 * j as u32));
            }
            for (j, &h) in cap_holds.iter().enumerate() {
                i.local_get(ha).local_get(h).i64_store(slot_memarg(8 * (HEAD + j) as u32));
            }
            i.i32_const(8).call(F_ALLOC).local_set(ho);
        }
        let answer = self.witness_par_room();
        self.witness_par_served();
        {
            let mut i = self.f.instructions();
            i.i32_const(OP_FAN_PAR);
            for h in [ha, ho] {
                i.local_get(h).i32_const(almide_layout::PAYLOAD as i32).i32_add();
                i.local_get(h).i32_load(len_memarg());
            }
            i.call(F_FS_CALL).i64_const(1).i64_eq();
            i.if_(BlockType::Result(ValType::I32));
            i.local_get(ho).i32_load(slot_memarg(0));
            i.else_();
        }
        self.witness_par_fallback(fallback);
        self.lower(fallback, Some(out_ty))?;
        self.f.instructions().end().local_get(ha).call(F_FREE).local_get(ho).call(F_FREE);
        crate::witness::rc::release_fn(F_FREE);
        self.witness_par_close([request, answer]);
        for _ in &cap_holds {
            self.release_i64();
        }
        for _ in 0..3 {
            self.release_i32();
        }
        Ok(Lowered::owned(out_ty))
    }
}
