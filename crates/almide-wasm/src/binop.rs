use almide_ir::{BinOp, IrExpr, IrExprKind};
use almide_types::types::Ty;
use wasm_encoder::BlockType;

use crate::emitter::Emitter;
use crate::*;

pub(crate) fn narrow_width(t: &Ty) -> Option<(u32, bool)> {
    match t {
        Ty::Int8 => Some((8, true)),
        Ty::Int16 => Some((16, true)),
        Ty::Int32 => Some((32, true)),
        Ty::UInt8 => Some((8, false)),
        Ty::UInt16 => Some((16, false)),
        Ty::UInt32 => Some((32, false)),
        _ => None,
    }
}

pub(crate) fn is_uint64(t: &Ty) -> bool {
    matches!(t, Ty::UInt64)
}

impl Emitter<'_> {
    pub(crate) fn emit_narrow_wrap(&mut self, lt: &Ty, rt: &Ty) {
        let Some((bits, signed)) = narrow_width(lt).or_else(|| narrow_width(rt)) else {
            return;
        };
        let mut i = self.f.instructions();
        if signed {
            match bits {
                8 => i.i64_extend8_s(),
                16 => i.i64_extend16_s(),
                _ => i.i64_extend32_s(),
            };
        } else {
            i.i64_const(((1u64 << bits) - 1) as i64).i64_and();
        }
    }

    pub(crate) fn lower_binop(
        &mut self,
        op: BinOp,
        left: &IrExpr,
        right: &IrExpr,
    ) -> Result<SliceTy, EmitError> {
        use BinOp::*;
        match op {
            AddFloat | SubFloat | MulFloat | DivFloat => {
                let t = self.lower_float_arith(op, left, right)?;
                self.emit_f32_round(left, right);
                Ok(t)
            }
            ModFloat => {
                let t = self.lower_float_call("float.fmod", "ModFloat", left, right)?;
                self.emit_f32_round(left, right);
                Ok(t)
            }
            AddInt | SubInt | MulInt => self.lower_int_arith(op, left, right),
            DivInt | ModInt => self.lower_div_mod(op, left, right),
            PowInt => {
                let t = self.lower_pow_int(left, right)?;
                self.emit_narrow_wrap(&left.ty, &right.ty);
                Ok(t)
            }
            PowFloat => {
                let t = self.lower_pow_float(left, right)?;
                self.emit_f32_round(left, right);
                Ok(t)
            }
            Lt | Gt | Lte | Gte | Eq | Neq => self.lower_cmp(op, left, right),
            And => {
                self.lower(left, Some(BOOL))?;
                self.f.instructions().if_(BlockType::Result(ValType::I32));
                let then_at = self.arm_anchor_here();
                self.witness_branch_open();
                self.witness_branch_arm();
                self.witness_branch_anchor(then_at);
                self.lower(right, Some(BOOL))?;
                self.f.instructions().else_();
                let else_at = self.arm_anchor_here();
                self.witness_branch_arm();
                self.witness_branch_anchor(else_at);
                self.witness_branch_close();
                self.f.instructions().i32_const(0).end();
                Ok(BOOL)
            }
            Or => {
                self.lower(left, Some(BOOL))?;
                self.f.instructions().if_(BlockType::Result(ValType::I32));
                let then_at = self.arm_anchor_here();
                self.f.instructions().i32_const(1).else_();
                let else_at = self.arm_anchor_here();
                self.witness_branch_open();
                self.witness_branch_arm();
                self.witness_branch_anchor(else_at);
                self.lower(right, Some(BOOL))?;
                self.witness_branch_arm();
                self.witness_branch_anchor(then_at);
                self.witness_branch_close();
                self.f.instructions().end();
                Ok(BOOL)
            }
            ConcatStr => {
                self.lower(left, Some(STR))?;
                self.lower(right, Some(STR))?;
                self.f.instructions().call(F_CONCAT);
                if self.metered && self.charges {
                    let t = self.tmp_i32_local;
                    let mut i = self.f.instructions();
                    i.local_set(t);
                    i.global_get(G_DET_FUEL);
                    i.i64_const(1);
                    i.local_get(t).i32_load(len_memarg()).i32_const(4).i32_shr_u().i64_extend_i32_u();
                    i.i64_add().i64_sub().global_set(G_DET_FUEL);
                    let _ = i;
                    self.emit_det_cut_check_holding(Some((t, STR)));
                    self.f.instructions().local_get(t);
                }
                Ok(STR)
            }
            ConcatList => {
                let lt = self.lower(left, None)?;
                let SliceTy::List(_) = lt else {
                    return unsup(&format!("concat-list-of:{lt:?}"));
                };
                self.lower(right, Some(lt))?;
                crate::copy_sites::note(self.var_space, crate::copy_sites::Reason::Concat);
                self.f.instructions().call(F_CONCAT);
                if let SliceTy::List(h) = lt
                    && let Some(inc) = self.inc_elems_fn(self.types.el(h))
                {
                    let tmp = self.tmp_i32_local;
                    self.f.instructions().local_tee(tmp).call(inc).local_get(tmp);
                }
                Ok(lt)
            }
            other => unsup(&format!("binop:{other:?}")),
        }
    }
}

impl Emitter<'_> {
    pub(crate) fn emit_const_div(&mut self, c: i64, is_div: bool) -> Result<(), EmitError> {
        let hx = self.hold_i64()?;
        let scr = self.scr_i64_local;
        {
            let mut i = self.f.instructions();
            i.local_set(hx);
        }
        if c > 0 && (c as u64).is_power_of_two() {
            let k = c.trailing_zeros();
            let mut i = self.f.instructions();
            i.local_get(hx);
            if k == 1 {
                i.local_get(hx).i64_const(63).i64_shr_u();
            } else {
                i.local_get(hx).i64_const(63).i64_shr_s().i64_const(64 - i64::from(k)).i64_shr_u();
            }
            i.i64_add().i64_const(i64::from(k)).i64_shr_s();
            if !is_div {
                i.local_set(scr);
                i.local_get(hx);
                i.local_get(scr).i64_const(i64::from(k)).i64_shl();
                i.i64_sub();
            }
            let _ = i;
            self.release_i64();
            return Ok(());
        }
        let mut i = self.f.instructions();
        i.local_get(hx).i64_const(c);
        if is_div {
            i.i64_div_s();
        } else {
            i.i64_rem_s();
        }
        let _ = i;
        self.release_i64();
        Ok(())
    }

    pub(crate) fn lower_pow_int(&mut self, left: &IrExpr, right: &IrExpr) -> Result<SliceTy, EmitError> {
                self.lower(left, Some(INT))?;
                self.lower(right, Some(INT))?;
                let neg = self.pool.intern("Error: negative exponent");
                let e = self.hold_i64()?;
                let b = self.hold_i64()?;
                let acc = self.hold_i64()?;
                let mut i = self.f.instructions();
                i.local_set(e).local_set(b);
                i.local_get(e).i64_const(0).i64_lt_s().if_(BlockType::Empty);
                i.i32_const(neg as i32).call(F_EPRINTLN_BLOCK).unreachable().end();
                i.i64_const(1).local_set(acc);
                i.block(BlockType::Empty).loop_(BlockType::Empty);
                i.local_get(e).i64_eqz().br_if(1);
                i.local_get(e).i64_const(1).i64_and().i64_const(0).i64_ne().if_(BlockType::Empty);
                i.local_get(acc).local_get(b).i64_mul().local_set(acc);
                i.end();
                i.local_get(e).i64_const(1).i64_shr_u().local_set(e);
                i.local_get(e).i64_eqz().i32_eqz().if_(BlockType::Empty);
                i.local_get(b).local_get(b).i64_mul().local_set(b);
                i.end();
                i.br(0).end().end();
                i.local_get(acc);
                let _ = i;
                self.release_i64();
                self.release_i64();
                self.release_i64();
                Ok(INT)
    }

    fn lower_div_mod(
        &mut self,
        op: BinOp,
        left: &IrExpr,
        right: &IrExpr,
    ) -> Result<SliceTy, EmitError> {
        use BinOp::*;
                let unsigned = is_uint64(&left.ty) || is_uint64(&right.ty);
                let global_divisor = match &right.kind {
                    IrExprKind::Var { id } if matches!(left.ty, Ty::Int) && matches!(right.ty, Ty::Int)
                        && !self.locals.contains_key(id) => self.global_constants.get(&(self.var_space, *id)).copied(),
                    _ => None,
                };
                let literal = match &right.kind {
                    IrExprKind::LitInt { value } => Some(*value),
                    _ => global_divisor,
                };
                if !unsigned
                    && narrow_width(&left.ty).is_none()
                    && narrow_width(&right.ty).is_none()
                    && let Some(c) = literal
                {
                    if !matches!(c, 0 | -1 | i64::MIN) {
                        let nonneg_pow2 = c > 1 && (c as u64).is_power_of_two() && self.int_nonneg(left);
                        self.lower(left, Some(INT))?;
                        if global_divisor.is_some() {
                            self.lower(right, Some(INT))?;
                            let div0 = self.pool.intern("Error: division by zero");
                            let mut i = self.f.instructions();
                            i.i64_eqz().if_(BlockType::Empty);
                            i.i32_const(div0 as i32).call(F_EPRINTLN_BLOCK).unreachable().end();
                        }
                        if nonneg_pow2 {
                            let mut i = self.f.instructions();
                            if matches!(op, DivInt) {
                                i.i64_const(i64::from(c.trailing_zeros())).i64_shr_u();
                            } else {
                                i.i64_const(c - 1).i64_and();
                            }
                            return Ok(INT);
                        }
                        if c == 1 {
                            if matches!(op, ModInt) {
                                self.f.instructions().i64_const(0).i64_and();
                            }
                            return Ok(INT);
                        }
                        self.emit_const_div(c, matches!(op, DivInt))?;
                        return Ok(INT);
                    }
                }
                self.lower(left, Some(INT))?;
                self.lower(right, Some(INT))?;
                let div0 = self.pool.intern("Error: division by zero");
                let ovf = self.pool.intern("Error: integer overflow");
                let r = self.hold_i64()?;
                let l = self.hold_i64()?;
                self.f.instructions().local_set(r).local_set(l);
                let mut i = self.f.instructions();
                i.local_get(r).i64_eqz().if_(BlockType::Empty);
                i.i32_const(div0 as i32).call(F_EPRINTLN_BLOCK).unreachable().end();
                if unsigned {
                    i.local_get(l).local_get(r);
                    match op {
                        DivInt => i.i64_div_u(),
                        _ => i.i64_rem_u(),
                    };
                } else {
                    let min = match narrow_width(&left.ty)
                        .or_else(|| narrow_width(&right.ty))
                    {
                        Some((bits, true)) => -(1i64 << (bits - 1)),
                        _ => i64::MIN,
                    };
                    i.local_get(l).i64_const(min).i64_eq();
                    i.local_get(r).i64_const(-1).i64_eq();
                    i.i32_and().if_(BlockType::Empty);
                    i.i32_const(ovf as i32).call(F_EPRINTLN_BLOCK).unreachable().end();
                    i.local_get(l).local_get(r);
                    match op {
                        DivInt => i.i64_div_s(),
                        _ => i.i64_rem_s(),
                    };
                }
                self.release_i64();
                self.release_i64();
                Ok(INT)
    }

    fn lower_pow_float(&mut self, left: &IrExpr, right: &IrExpr) -> Result<SliceTy, EmitError> {
        self.lower_float_call("math.__fpow", "PowFloat", left, right)
    }

    fn lower_float_call(&mut self, key: &str, op: &str, left: &IrExpr, right: &IrExpr) -> Result<SliceTy, EmitError> {
        let Some(fi) = self.resolve_qualified(key) else {
            return unsup(&format!("binop:{op}-unlinked"));
        };
        let info = &self.table.infos[fi];
        if info.refuse.is_some() || info.ret != Some(FLOAT) {
            return unsup(&format!("binop:{op}-impl"));
        }
        let idx = info.wasm_index;
        self.calls.insert(fi);
        self.lower(left, Some(FLOAT))?;
        self.lower(right, Some(FLOAT))?;
        self.f.instructions().call(idx);
        Ok(FLOAT)
    }

    fn emit_f32_round(&mut self, left: &IrExpr, right: &IrExpr) {
        if matches!(left.ty, Ty::Float32) || matches!(right.ty, Ty::Float32) {
            self.f.instructions().f32_demote_f64().f64_promote_f32();
        }
    }
}

fn doubled<'e>(op: BinOp, left: &'e IrExpr, right: &'e IrExpr) -> Option<&'e IrExpr> {
    let two = |e: &IrExpr| matches!(e.kind, IrExprKind::LitFloat { value } if value == 2.0);
    match op {
        BinOp::MulFloat if two(left) => Some(right),
        BinOp::MulFloat if two(right) => Some(left),
        _ => None,
    }
}

impl Emitter<'_> {
    fn lower_float_arith(&mut self, op: BinOp, left: &IrExpr, right: &IrExpr) -> Result<SliceTy, EmitError> {
        use BinOp::*;
        if let Some(once) = doubled(op, left, right) {
            self.lower(once, Some(FLOAT))?;
            let held = self.hold_f64()?;
            self.f.instructions().local_tee(held).local_get(held).f64_add();
            self.release_f64();
            return Ok(FLOAT);
        }
        self.lower(left, Some(FLOAT))?;
        self.lower(right, Some(FLOAT))?;
        let mut i = self.f.instructions();
        match op {
            AddFloat => i.f64_add(),
            SubFloat => i.f64_sub(),
            MulFloat => i.f64_mul(),
            _ => i.f64_div(),
        };
        Ok(FLOAT)
    }

    fn lower_int_arith(&mut self, op: BinOp, left: &IrExpr, right: &IrExpr) -> Result<SliceTy, EmitError> {
        use BinOp::*;
        self.lower(left, Some(INT))?;
        self.lower(right, Some(INT))?;
        let mut i = self.f.instructions();
        match op {
            AddInt => i.i64_add(),
            SubInt => i.i64_sub(),
            _ => i.i64_mul(),
        };
        let _ = i;
        self.emit_narrow_wrap(&left.ty, &right.ty);
        Ok(INT)
    }
}
