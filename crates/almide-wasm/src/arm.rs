use crate::SliceTy;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Own {
    Owned,
    View,
    Scalar,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Lowered {
    pub(crate) ty: SliceTy,
    pub(crate) own: Own,
}

impl Lowered {
    pub(crate) const fn owned(ty: SliceTy) -> Self {
        Lowered { ty, own: Own::Owned }
    }
    pub(crate) const fn view(ty: SliceTy) -> Self {
        Lowered { ty, own: Own::View }
    }
    pub(crate) fn scalar(ty: SliceTy) -> Self {
        debug_assert!(
            !matches!(ty, SliceTy::List(_) | SliceTy::Scalar(crate::Scalar::Str | crate::Scalar::Bytes)),
            "a droppable block declared scalar: {ty:?}"
        );
        Lowered { ty, own: Own::Scalar }
    }
}

pub(crate) type ArmResult = Result<Option<Lowered>, crate::EmitError>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ArgMode {
    Borrow,
    Retain,
    Raw,
}

impl crate::emitter::Emitter<'_> {
    pub(crate) fn lower_arg(
        &mut self,
        a: &almide_ir::IrExpr,
        want: Option<SliceTy>,
        mode: ArgMode,
    ) -> Result<SliceTy, crate::EmitError> {
        let got = self.lower(a, want)?;
        if mode == ArgMode::Retain {
            self.rc_share_guard(a, got);
        }
        let is_static = matches!(a.kind, almide_ir::IrExprKind::LitStr { .. });
        let park = mode == ArgMode::Borrow && !is_static && self.rc_droppable(got) && self.rc_owned_result(a);
        if park {
            if self.borrowed_temps.len() as u32 >= self.borrow_pool {
                return Err(crate::EmitError::Unsupported("borrow-depth".into()));
            }
            let h = self.borrow_base + self.borrowed_temps.len() as u32;
            self.f.instructions().local_tee(h);
            self.borrowed_temps.push((h, got));
        }
        let settled = match mode {
            ArgMode::Retain => self.settle_taken(a, 'm'),
            ArgMode::Borrow if park => self.settle_taken(a, 'd'),
            _ => false,
        };
        if self.witness.is_some() && !settled {
            self.witness_module_arg(a, got, mode, park);
        }
        Ok(got)
    }

    pub(crate) fn arm_scope<T>(
        &mut self,
        body: impl FnOnce(&mut Self) -> Result<T, crate::EmitError>,
    ) -> Result<T, crate::EmitError> {
        let depth = self.borrowed_temps.len();
        let out = body(self)?;
        self.release_borrowed_temps(depth);
        Ok(out)
    }

    pub(crate) fn promote_escaping_view(&mut self, l: Lowered) -> Lowered {
        let ty = l.ty;
        if self.rc_droppable(ty) {
            self.rc_inc_top();
            self.arm_share_stored();
            return Lowered::owned(ty);
        }
        let tmp = self.scr_i32_local;
        match ty {
            SliceTy::Option(h) => self.share_option_payload_top(self.types.el(h)),
            SliceTy::Tuple(ti) => {
                let slots: Vec<u32> = self
                    .types
                    .tuple_def(ti)
                    .fields
                    .iter()
                    .filter(|&&(t, _)| self.elem_is_handle(t))
                    .map(|&(_, off)| off)
                    .collect();
                if slots.is_empty() {
                    return l;
                }
                let mut i = self.f.instructions();
                i.local_set(tmp);
                for &off in &slots {
                    i.local_get(tmp).i32_load(crate::slot_memarg(off)).call(crate::F_INC);
                }
                i.local_get(tmp);
                for _ in slots {
                    self.arm_share_stored();
                }
            }
            _ => {}
        }
        l
    }

    pub(crate) fn share_option_payload_top(&mut self, elem: SliceTy) {
        if !self.elem_is_handle(elem) {
            return;
        }
        let tmp = self.scr_i32_local;
        let mut i = self.f.instructions();
        i.local_tee(tmp).if_(wasm_encoder::BlockType::Empty);
        i.local_get(tmp).i32_load(crate::slot_memarg(almide_layout::OPTION_FIELD)).call(crate::F_INC);
        i.end();
        i.local_get(tmp);
        self.arm_share_stored();
    }

    pub(crate) fn release_borrowed_temps(&mut self, depth: usize) {
        while self.borrowed_temps.len() > depth {
            let (h, ty) = self.borrowed_temps.pop().expect("the loop guard keeps a temp above depth");
            let dec = self.dec_fn_of(ty);
            self.f.instructions().local_get(h).call(dec);
        }
    }
}
