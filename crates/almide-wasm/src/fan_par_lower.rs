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
        let Ok(k) = func[crate::fan_par::PAR_PREFIX.len()..].parse::<u32>() else {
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
        let stride = |t: ETy| self.types.el(t).slot_size();
        let head: [u32; HEAD] = [MAGIC, k, stride(eh), stride(rh), u32::from(shape::indexed(&roots, self.types))];
        let fixed: Vec<u8> = head.iter().chain(&table).flat_map(|w| w.to_le_bytes()).collect();
        let fixed_at = self.pool.intern_block(&fixed);
        self.note_host_op(OP_FAN_PAR);
        let Some(site) = self.resolve_named_fn(&format!("{}{k}", crate::fan_par::SITE_PREFIX)) else {
            return unsup("fan-par-site");
        };
        self.calls.insert(site);
        let room = self.hold_i32()?;
        let room_len = 8 * (1 + caps.len()) as i32;
        {
            let mut i = self.f.instructions();
            i.i32_const(room_len).call(F_ALLOC).local_tee(room);
            i.local_get(hb).i64_extend_i32_u().i64_store(slot_memarg(0));
            for (j, &h) in cap_holds.iter().enumerate() {
                i.local_get(room).local_get(h).i64_store(slot_memarg(8 * (1 + j) as u32));
            }
        }
        let room_obj = self.witness_par_room();
        self.witness_par_served();
        {
            let mut i = self.f.instructions();
            i.i32_const(OP_FAN_PAR);
            i.i32_const((fixed_at + almide_layout::PAYLOAD) as i32).i32_const(fixed.len() as i32);
            i.local_get(room).i32_const(almide_layout::PAYLOAD as i32).i32_add().i32_const(room_len);
            i.call(F_FS_CALL).i32_wrap_i64().if_(BlockType::Result(ValType::I32));
            i.local_get(room).i32_load(slot_memarg(0));
            i.else_();
        }
        self.witness_par_fallback(fallback);
        self.lower(fallback, Some(out_ty))?;
        self.f.instructions().end().local_get(room).call(F_FREE);
        crate::witness::rc::release_fn(F_FREE);
        self.witness_par_close(room_obj);
        for _ in &cap_holds {
            self.release_i64();
        }
        for _ in 0..2 {
            self.release_i32();
        }
        Ok(Lowered::owned(out_ty))
    }
}
