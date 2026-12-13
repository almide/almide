use almide_ir::{IrExpr, IrExprKind};
use wasm_encoder::{BlockType, ValType};

use crate::emitter::Emitter;
use crate::*;

pub(crate) fn record_field_receiver(xs: &IrExpr) -> Option<(almide_ir::VarId, Vec<almide_base::intern::Sym>)> {
    let mut path = Vec::new();
    let mut cur = xs;
    loop {
        match &cur.kind {
            IrExprKind::Member { object, field } => {
                path.push(*field);
                cur = object;
            }
            IrExprKind::Var { id } if !path.is_empty() => {
                path.reverse();
                return Some((*id, path));
            }
            _ => return None,
        }
    }
}

impl Emitter<'_> {
    pub(crate) fn field_assign_with(
        &mut self,
        target: &almide_ir::VarId,
        path: &[almide_base::intern::Sym],
        spends_var: bool,
        emit: impl FnOnce(&mut Self, SliceTy) -> Result<(), EmitError>,
    ) -> Result<(), EmitError> {
        let in_cell = self.cells.contains(target);
        let (slot, declared) = match self.locals.get(target) {
            Some(&(idx, d)) => (Ok(idx), d),
            None => match self.globals.get(&(self.var_space, *target)) {
                Some(&(gidx, d)) => (Err(gidx), d),
                None => return unsup("field-assign:unmapped"),
            },
        };
        let Some((leaf, inner)) = path.split_last() else {
            return unsup("field-assign:empty-path");
        };
        let mut steps = Vec::with_capacity(path.len());
        let mut cur = declared;
        for field in inner.iter().chain(std::iter::once(leaf)) {
            let (fty, off) = self.record_field_slot(cur, field)?;
            steps.push((cur, fty, off));
            cur = fty;
        }
        let root = steps[0].0;
        let hb = self.hold_i32()?;
        match slot {
            Ok(idx) => self.f.instructions().local_get(idx),
            Err(gidx) => self.f.instructions().global_get(gidx),
        };
        if in_cell {
            self.load_ty_slot(declared, 0);
        }
        let copy = self.copy_fn_of(root);
        self.f.instructions().call(copy).local_set(hb);
        let mut holds = vec![hb];
        for &(_, fty, off) in &steps[..steps.len() - 1] {
            let parent = holds[holds.len() - 1];
            let h = self.hold_i32()?;
            let copy = self.copy_fn_of(fty);
            self.f.instructions().local_get(parent).i32_load(slot_memarg(off)).call(copy).local_set(h);
            if let Some(dec) = self.elem_is_handle(fty).then(|| self.dec_fn_of(fty)) {
                self.slot_release(|em| {
                    em.f.instructions().local_get(parent).i32_load(slot_memarg(off)).call(dec);
                    Ok(())
                })?;
            }
            holds.push(h);
        }
        let (_, fty, off) = steps[steps.len() - 1];
        let hl = holds[holds.len() - 1];
        self.f.instructions().local_get(hl);
        if let Some(dec) = self.elem_is_handle(fty).then(|| self.dec_fn_of(fty)) {
            self.slot_release(|em| {
                em.f.instructions().local_get(hl).i32_load(slot_memarg(off)).call(dec);
                Ok(())
            })?;
        }
        emit(self, fty)?;
        self.store_ty_slot(fty, off);
        for (k, &(_, _, off)) in steps[..steps.len() - 1].iter().enumerate().rev() {
            self.f.instructions().local_get(holds[k]).local_get(holds[k + 1]).i32_store(slot_memarg(off));
        }
        if !spends_var && self.rc_droppable(root) {
            let dec = self.dec_fn_of(root);
            match slot {
                Ok(idx) if in_cell => {
                    self.f.instructions().local_get(idx);
                    self.load_ty_slot(root, 0);
                    self.f.instructions().call(dec);
                }
                Ok(idx) => {
                    self.f.instructions().local_get(idx).call(dec);
                    self.rc_own(idx, root);
                }
                Err(gidx) => {
                    self.f.instructions().global_get(gidx).call(dec);
                }
            }
        }
        match slot {
            Ok(idx) if in_cell => {
                self.f.instructions().local_get(idx).local_get(hb);
                self.store_ty_slot(root, 0);
            }
            Ok(idx) => {
                self.f.instructions().local_get(hb).local_set(idx);
            }
            Err(gidx) => {
                self.f.instructions().local_get(hb).global_set(gidx);
            }
        }
        for _ in &holds {
            self.release_i32();
        }
        self.witness_field_rebind(*target, slot.is_err(), spends_var, root);
        Ok(())
    }

    pub(crate) fn record_field_slot(
        &self,
        rec: SliceTy,
        field: &almide_base::intern::Sym,
    ) -> Result<(SliceTy, u32), EmitError> {
        let SliceTy::Named(ti) = rec else {
            return unsup(&format!("field-assign-of:{rec:?}"));
        };
        let crate::types_table::NamedDef::Record(r) = self.types.def(ti) else {
            return unsup("field-assign-nonrecord");
        };
        let Some(fi) = r.fields.iter().find(|f| f.name == field.as_str()) else {
            return unsup(&format!("field-assign-unknown:{field}"));
        };
        Ok((fi.ty, fi.offset))
    }

    pub(crate) fn lower_field_clear(&mut self, v: &IrExpr) -> Result<bool, EmitError> {
        let Some((id, path)) = record_field_receiver(v) else {
            return Ok(false);
        };
        use almide_types::types::{constructor::TypeConstructorId as C, Ty};
        let kind = match &v.ty {
            Ty::Applied(C::List, _) => IrExprKind::List { elements: vec![] },
            Ty::Applied(C::Map, _) => IrExprKind::EmptyMap,
            Ty::String => IrExprKind::LitStr { value: String::new() },
            Ty::Bytes => IrExprKind::Call {
                target: almide_ir::CallTarget::Module {
                    module: almide_base::intern::sym("bytes"),
                    func: almide_base::intern::sym("zeros"),
                    def_id: None,
                },
                args: vec![IrExpr { kind: IrExprKind::LitInt { value: 0 }, ty: Ty::Int, span: None, def_id: None }],
                type_args: vec![],
            },
            _ => return Ok(false),
        };
        let empty = self.owned_call_marks.pin(IrExpr { kind, ty: v.ty.clone(), span: None, def_id: None });
        self.lower_field_assign(&id, &path, &empty)?;
        Ok(true)
    }

    fn lower_list_pop(&mut self, xs: &IrExpr) -> ArmResult {
        if let Some((id, path)) = record_field_receiver(xs) {
            return self.lower_field_list_pop(xs, id, &path);
        }
        let IrExprKind::Var { id } = &xs.kind else {
            return unsup("list-pop-nonvar");
        };
        let Some((var_idx, var_ty, vglob)) = self.mut_var(id) else {
            return unsup("var:unmapped");
        };
        let SliceTy::List(h) = var_ty else {
            return unsup(&format!("list-pop-of:{var_ty:?}"));
        };
        let elem = self.types.el(h);
        self.emit_read_mut_var_cow(id, var_idx, var_ty, vglob)?;
        let hb = self.hold_i32()?;
        let hlen = self.hold_i32()?;
        let hres = self.hold_i32()?;
        self.f.instructions().local_set(hb);
        self.emit_pop_last_into_option(hb, hlen, hres, elem);
        let stride = elem.slot_size() as i32;
        {
            let mut i = self.f.instructions();
            i.local_get(hb).local_get(hlen).i32_const(stride).i32_sub().i32_store(len_memarg());
            i.end();
            i.local_get(hres);
        }
        for _ in 0..3 {
            self.release_i32();
        }
        Ok(Some(Lowered::owned(SliceTy::Option(self.types.intern(elem)))))
    }

    fn emit_pop_last_into_option(&mut self, hb: u32, hlen: u32, hres: u32, elem: SliceTy) {
        let stride = elem.slot_size() as i32;
        {
            let mut i = self.f.instructions();
            i.local_get(hb).i32_load(len_memarg()).local_set(hlen);
            i.local_get(hlen).i32_eqz().if_(BlockType::Empty);
            i.i32_const(0).local_set(hres);
            i.else_();
            i.i32_const(stride).call(F_ALLOC).local_set(hres);
            i.local_get(hres);
            i.local_get(hb).local_get(hlen).i32_add().i32_const(stride).i32_sub();
        }
        self.load_ty_slot(elem, 0);
        self.store_ty_slot(elem, almide_layout::OPTION_FIELD);
    }

    fn lower_field_list_pop(
        &mut self,
        xs: &IrExpr,
        id: almide_ir::VarId,
        path: &[almide_base::intern::Sym],
    ) -> ArmResult {
        let list_ty = self.infer(xs)?;
        let SliceTy::List(h) = list_ty else {
            return unsup(&format!("list-pop-of:{list_ty:?}"));
        };
        let elem = self.types.el(h);
        let stride = elem.slot_size() as i32;
        let inc_elems = self.inc_elems_fn(elem);
        let hb = self.hold_i32()?;
        let hlen = self.hold_i32()?;
        let hres = self.hold_i32()?;
        let hnew = self.hold_i32()?;
        self.lower_arg(xs, Some(list_ty), ArgMode::Borrow)?;
        self.f.instructions().local_set(hb);
        self.emit_pop_last_into_option(hb, hlen, hres, elem);
        {
            let mut i = self.f.instructions();
            i.local_get(hlen).i32_const(stride).i32_sub().call(F_ALLOC).local_set(hnew);
            i.local_get(hnew).i32_const(almide_layout::PAYLOAD as i32).i32_add();
            i.local_get(hb).i32_const(almide_layout::PAYLOAD as i32).i32_add();
            i.local_get(hlen).i32_const(stride).i32_sub();
            i.memory_copy(0, 0);
            if let Some(inc) = inc_elems {
                i.local_get(hnew).call(inc);
                i.local_get(hres).i32_load(slot_memarg(almide_layout::OPTION_FIELD)).call(F_INC);
            }
        }
        if inc_elems.is_some() {
            self.arm_share_stored();
        }
        self.field_assign_with(&id, path, false, |s, _| {
            s.f.instructions().local_get(hnew);
            Ok(())
        })?;
        {
            let mut i = self.f.instructions();
            i.end();
            i.local_get(hres);
        }
        for _ in 0..4 {
            self.release_i32();
        }
        Ok(Some(Lowered::owned(SliceTy::Option(self.types.intern(elem)))))
    }

    pub(crate) fn lower_list_mut_call(
        &mut self,
        func: &str,
        args: &[IrExpr],
        ret_hint: Option<SliceTy>,
    ) -> Result<Option<Option<Lowered>>, EmitError> {
        let _ = &ret_hint;
        match (func, args) {
            ("pop", [xs]) => self.lower_list_pop(xs),
            ("clear", [xs]) => {
                if self.lower_field_clear(xs)? {
                    return Ok(Some(None));
                }
                let IrExprKind::Var { id } = &xs.kind else {
                    return unsup("list-clear-nonvar");
                };
                let Some((var_idx, var_ty, vglob)) = self.mut_var(id) else {
                    return unsup("var:unmapped");
                };
                let SliceTy::List(_) = var_ty else {
                    return unsup(&format!("list-clear-of:{var_ty:?}"));
                };
                self.f.instructions().i32_const(0).call(F_ALLOC);
                self.emit_rebind_mut_var_fresh(*id, var_idx, var_ty, vglob)?;
                Ok(None)
            }
            ("push", [xs, v]) => {
                if self.routine(|r: &bool| *r, |em| em.try_field_push_list(xs, v))? {
                    return Ok(Some(None));
                }
                if let Some((id, path)) = record_field_receiver(xs) {
                    self.field_assign_with(&id, &path, false, |s, fty| {
                        let SliceTy::List(h) = fty else {
                            return unsup(&format!("list-push-of:{fty:?}"));
                        };
                        let elem = s.types.el(h);
                        s.lower_arg(xs, Some(fty), ArgMode::Borrow)?;
                        let one = s.hold_i32()?;
                        s.f.instructions().i32_const(elem.slot_size() as i32).call(F_ALLOC).local_tee(one);
                        s.lower_arg(v, Some(elem), ArgMode::Retain)?;
                        s.store_ty_slot(elem, 0);
                        s.f.instructions().local_get(one).call(F_CONCAT);
                        if let Some(inc) = s.inc_elems_fn(elem) {
                            let tmp = s.tmp_i32_local;
                            s.f.instructions().local_tee(tmp).call(inc).local_get(tmp);
                        }
                        let drop_one = s.dec_fn_of(fty);
                        s.f.instructions().local_get(one).call(drop_one);
                        s.arm_temp_released();
                        s.release_i32();
                        Ok(())
                    })?;
                    return Ok(Some(None));
                }
                let IrExprKind::Var { id } = &xs.kind else {
                    return unsup("list-push-nonvar");
                };
                let Some((var_idx, var_ty, vglob)) = self.mut_var(id) else {
                    return unsup("var:unmapped");
                };
                let SliceTy::List(h) = var_ty else {
                    return unsup(&format!("list-push-of:{var_ty:?}"));
                };
                let elem = self.types.el(h);
                self.emit_read_mut_var_cow(id, var_idx, var_ty, vglob)?;
                self.lower_arg(v, Some(elem), ArgMode::Retain)?;
                if elem.val_type() == wasm_encoder::ValType::F64 {
                    self.f.instructions().i64_reinterpret_f64();
                }
                let helper = match elem.slot_size() {
                    8 => F_LIST_PUSH_8,
                    _ => F_LIST_PUSH_4,
                };
                self.f.instructions().call(helper);
                self.emit_store_mut_var(*id, var_idx, var_ty, vglob)?;
                self.witness_mut_rebind(*id, vglob);
                Ok(None)
            }
            ("repeat", [x, n]) => {
                let elem = self.infer(x)?;
                let stride = elem.slot_size();
                self.lower_arg(x, Some(elem), ArgMode::Borrow)?;
                enum Hx {
                    I64(u32),
                    F64(u32),
                    I32(u32),
                }
                let hx = match elem.val_type() {
                    ValType::I64 => {
                        let h = self.hold_i64()?;
                        self.f.instructions().local_set(h);
                        Hx::I64(h)
                    }
                    ValType::F64 => {
                        let h = self.hold_f64()?;
                        self.f.instructions().local_set(h);
                        Hx::F64(h)
                    }
                    _ => {
                        let h = self.hold_i32()?;
                        self.f.instructions().local_set(h);
                        Hx::I32(h)
                    }
                };
                self.lower_arg(n, Some(INT), ArgMode::Borrow)?;
                let hn = self.hold_i64()?;
                let hb = self.hold_i32()?;
                let hc = self.hold_i32()?;
                let he = self.hold_i32()?;
                let msg = self.pool.intern("repeat result too large");
                {
                    let mut i = self.f.instructions();
                    i.local_set(hn);
                    i.local_get(hn).i64_const(268435456).i64_gt_s();
                    i.if_(BlockType::Empty);
                    i.i32_const(msg as i32);
                }
                self.emit_error_frame_abort();
                {
                    let mut i = self.f.instructions();
                    i.end();
                    i.i64_const(0)
                        .local_get(hn)
                        .local_get(hn)
                        .i64_const(0)
                        .i64_lt_s()
                        .select()
                        .local_set(hn);
                    i.local_get(hn)
                        .i64_const(i64::from(stride))
                        .i64_mul()
                        .i32_wrap_i64()
                        .call(F_ALLOC)
                        .local_tee(hb)
                        .local_set(hc);
                    i.local_get(hb)
                        .local_get(hn)
                        .i32_wrap_i64()
                        .i32_const(stride as i32)
                        .i32_mul()
                        .i32_add()
                        .local_set(he);
                    i.block(BlockType::Empty).loop_(BlockType::Empty);
                    i.local_get(hc).local_get(he).i32_ge_u().br_if(1);
                    i.local_get(hc);
                    match hx {
                        Hx::I64(h) | Hx::F64(h) | Hx::I32(h) => i.local_get(h),
                    };
                }
                self.store_ty_slot(elem, 0);
                {
                    let mut i = self.f.instructions();
                    i.local_get(hc).i32_const(stride as i32).i32_add().local_set(hc);
                    i.br(0);
                    i.end();
                    i.end();
                    let _ = i;
                    self.emit_inc_elems(hb, elem);
                    let mut i = self.f.instructions();
                    i.local_get(hb);
                }
                self.release_i32();
                self.release_i32();
                self.release_i32();
                self.release_i64();
                match hx {
                    Hx::I64(_) => self.release_i64(),
                    Hx::F64(_) => self.release_f64(),
                    Hx::I32(_) => self.release_i32(),
                }
                Ok(Some(Lowered::owned(SliceTy::List(self.types.intern(elem)))))
            }
            ("with_capacity", [n]) => {
                let Some(SliceTy::List(h)) = ret_hint else {
                    return unsup("list-with-capacity-no-hint");
                };
                self.lower_arg(n, Some(INT), ArgMode::Borrow)?;
                self.f.instructions().drop().i32_const(0).call(F_ALLOC);
                Ok(Some(Lowered::owned(SliceTy::List(h))))
            }
            ("is_empty", [xs]) => {
                match self.lower_arg(xs, None, ArgMode::Borrow)? {
                    SliceTy::List(_) => {}
                    other => return unsup(&format!("list-is-empty-of:{other:?}")),
                }
                self.f.instructions().i32_load(len_memarg()).i32_eqz();
                Ok(Some(Lowered::scalar(BOOL)))
            }
            _ => return Ok(None),
        }
        .map(Some)
    }
}
