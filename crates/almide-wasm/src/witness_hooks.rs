use crate::arm::ArgMode;
use crate::emitter::Emitter;
use crate::SliceTy;

#[path = "witness_mut.rs"]
pub(crate) mod witness_mut;
#[path = "witness_inline.rs"]
mod witness_inline;
#[path = "witness_guard.rs"]
mod witness_guard;

pub(crate) fn node(e: &almide_ir::IrExpr) -> usize {
    e as *const almide_ir::IrExpr as usize
}

impl Emitter<'_> {
    pub(crate) fn witness_src_local(&self, e: &almide_ir::IrExpr) -> Option<u32> {
        let tail = crate::rc_ownership::rc_tail(e);
        if self.owned_call_marks.is_taken(tail) {
            return None;
        }
        if let almide_ir::IrExprKind::Var { id } = &tail.kind {
            self.locals.get(id).map(|&(l, _)| l)
        } else {
            None
        }
    }

    pub(crate) fn witness_bind(&mut self, idx: u32, _declared: SliceTy, value: &almide_ir::IrExpr) {
        let src_local = self.witness_src_local(value);
        let owned = self.rc_owned_result(value);
        let view = crate::witness_unwrap::is_extraction_view(value) || self.witness_top_let_ty(value).is_some();
        if !owned && self.witness_bind_select(idx, value) {
            return;
        }
        let Some(w) = self.witness.as_mut() else { return };
        if owned {
            w.bind_fresh(idx);
            return;
        }
        match src_local {
            Some(src) if w.bind_alias(idx, src) => {}
            None if view => w.bind_view(idx),
            None => {
                w.decline("bind:view-result");
                w.param_borrowed(idx);
            }
            _ => w.poison(),
        }
    }

    pub(crate) fn witness_arg(&mut self, e: &almide_ir::IrExpr, ty: SliceTy) {
        let droppable = self.rc_droppable(ty);
        let Some(w) = self.witness.as_mut() else { return };
        w.note_arg(node(e));
        if !droppable {
            return;
        }
        w.convention('m');
        self.witness_share_or_move(e, "call-arg:borrowed-temp");
    }

    pub(crate) fn witness_share_or_move(&mut self, e: &almide_ir::IrExpr, reason: &str) {
        if self.witness.as_ref().is_some_and(|w| w.dead()) {
            return;
        }
        let src_local = self.witness_src_local(e);
        let fresh = self.rc_owned_result(e);
        let view = crate::witness_unwrap::is_extraction_view(e) || self.witness_top_let_ty(crate::rc_ownership::rc_tail(e)).is_some();
        if !fresh && src_local.is_none() && !view && self.witness_share_select(e) {
            return;
        }
        let Some(w) = self.witness.as_mut() else { return };
        if fresh {
            w.temp_move();
            return;
        }
        match src_local {
            Some(l) if w.arg_share_move(l) => {}
            None if view => w.view_share_move(),
            None => w.decline(reason),
            _ => w.poison(),
        }
    }

    pub(crate) fn witness_convention(&mut self, c: char) {
        if let Some(w) = self.witness.as_mut() {
            w.convention(c);
        }
    }

    pub(crate) fn witness_store(&mut self, e: &almide_ir::IrExpr, ty: SliceTy) {
        if self.witness.is_none() || ty.val_type() != wasm_encoder::ValType::I32 {
            return;
        }
        if let almide_ir::IrExprKind::Var { .. } = &e.kind {
            if self.rc_droppable(ty) {
                self.witness_retain_var(e, "store");
            }
            return;
        }
        if self.rc_droppable(ty) && !self.rc_owned_result(e) && self.is_pool_static_case(e, ty) {
            if let Some(w) = self.witness.as_mut() {
                w.view_share_move();
            }
        } else if self.rc_droppable(ty) {
            self.witness_share_or_move(e, "store:borrowed-temp");
        }
    }

    fn is_pool_static_case(&self, e: &almide_ir::IrExpr, ty: SliceTy) -> bool {
        use crate::types_table::NamedDef;
        let almide_ir::IrExprKind::Call { target: almide_ir::CallTarget::Named { name }, args, .. } = &e.kind else {
            return false;
        };
        let name = name.as_str();
        let nullary = |ti: u32, ci: usize| matches!(self.types.def(ti), NamedDef::Variant(v) if v.cases.get(ci).is_some_and(|c| c.fields.is_empty()));
        let by_type = match ty {
            SliceTy::Named(ti) => match self.types.def(ti) {
                NamedDef::Variant(v) => v.cases.iter().position(|c| c.name == name).map(|ci| (ti, ci)),
                _ => None,
            },
            _ => None,
        };
        let ctor = by_type.or_else(|| self.types.ctors.get(name).map(|&(ti, ci)| (ti, ci as usize)));
        args.is_empty() && ctor.is_some_and(|(ti, ci)| nullary(ti, ci))
    }

    pub(crate) fn witness_unwrap_or_arm(&mut self, e: &almide_ir::IrExpr, fallback: Option<&almide_ir::IrExpr>, et: SliceTy) {
        let almide_ir::IrExprKind::UnwrapOr { expr: carrier, fallback: fb } = &e.kind else { return };
        if fallback.is_none()
            && !crate::witness_unwrap::slot_read_of_var(carrier)
            && !matches!(carrier.kind, almide_ir::IrExprKind::OptionNone)
        {
            self.witness_decline("unwrap-or:unowned-carrier");
        }
        if self.witness.is_none() || !self.rc_droppable(et) {
            return;
        }
        let owned_join = self.unwrap_or_owns_join(e, fb, et);
        match (fallback, owned_join) {
            (Some(f), true) => self.witness_share_or_move(f, "unwrap-or:fallback"),
            (Some(f), false)
                if self.rc_owned_result(f)
                    && !matches!(
                        f.kind,
                        almide_ir::IrExprKind::LitStr { .. } | almide_ir::IrExprKind::OptionNone | almide_ir::IrExprKind::FnRef { .. }
                    ) =>
            {
                self.witness_decline("unwrap-or:unowned-fresh-fallback")
            }
            (None, true) => {
                if let Some(w) = self.witness.as_mut() {
                    w.view_share_move();
                }
            }
            _ => {}
        }
    }

    pub(crate) fn witness_record_default(&mut self, d: &almide_ir::IrExpr) {
        use almide_ir::IrExprKind as K;
        fn literal(d: &almide_ir::IrExpr) -> bool {
            match &d.kind {
                K::LitInt { .. } | K::LitFloat { .. } | K::LitBool { .. } | K::LitStr { .. } | K::Unit | K::OptionNone => true,
                K::List { elements } => elements.iter().all(literal),
                _ => false,
            }
        }
        if !literal(d) {
            self.witness_decline("record:default");
        }
    }

    pub(crate) fn witness_arg_borrowed(&mut self, e: &almide_ir::IrExpr, ty: SliceTy, fresh: bool) {
        let Some(w) = self.witness.as_mut() else { return };
        w.note_arg(node(e));
        if !self.rc_droppable(ty) {
            return;
        }
        let Some(w) = self.witness.as_mut() else { return };
        w.convention('b');
        if fresh {
            if self.region_site.is_some_and(|d| d + 1 == self.borrowed_temps.len()) {
                self.region_parked = Some(w.temp_region_parked());
            } else {
                w.temp_borrowed();
            }
        }
    }

    pub(crate) fn witness_module_arg(&mut self, e: &almide_ir::IrExpr, got: SliceTy, mode: ArgMode, parked: bool) {
        let Some(w) = self.witness.as_mut() else { return };
        w.note_arg(node(e));
        if !self.rc_droppable(got) {
            return;
        }
        let is_var = matches!(e.kind, almide_ir::IrExprKind::Var { .. });
        match mode {
            ArgMode::Raw => {}
            ArgMode::Borrow => {
                if parked && let Some(w) = self.witness.as_mut() {
                    w.temp_borrowed();
                }
            }
            ArgMode::Retain if is_var && self.owned_call_marks.is_moving(e) => {}
            ArgMode::Retain if is_var => self.witness_retain_var(e, "module-arg"),
            ArgMode::Retain => self.witness_share_or_move(e, "module-arg:retain-borrowed-temp"),
        }
    }

    pub(crate) fn witness_arm_share_out(&mut self, e: &almide_ir::IrExpr) {
        if self.witness.is_none() {
            return;
        }
        let src = self.witness_src_local(e);
        let Some(w) = self.witness.as_mut() else { return };
        if !w.arm_share_out(src) {
            w.poison();
        }
    }

    pub(crate) fn witness_top_let_ty(&self, e: &almide_ir::IrExpr) -> Option<SliceTy> {
        let almide_ir::IrExprKind::Var { id } = &e.kind else { return None };
        if self.locals.contains_key(id) {
            return None;
        }
        self.globals.get(&(self.var_space, *id)).map(|&(_, t)| t)
    }

    fn witness_retain_var(&mut self, e: &almide_ir::IrExpr, position: &str) {
        let almide_ir::IrExprKind::Var { id } = &e.kind else { return };
        let is_cell = self.cells.contains(id);
        let Some(&(l, vt)) = self.locals.get(id) else {
            match self.witness_top_let_ty(e) {
                Some(gt) if self.elem_is_handle(gt) => {
                    if let Some(w) = self.witness.as_mut() {
                        w.view_share_move();
                    }
                }
                _ => self.witness_decline(&format!("{position}:retain-unknown-local")),
            }
            return;
        };
        if !self.elem_is_handle(vt) {
            self.witness_decline(&format!("{position}:retain-flat"));
            return;
        }
        if let Some(w) = self.witness.as_mut()
            && !w.arg_share_move(l)
        {
            if is_cell {
                w.decline(&format!("{position}:retain-cell"));
            } else {
                w.poison();
            }
        }
    }

    pub(crate) fn witness_capture(&mut self, idx: u32, t: SliceTy, is_cell: bool) {
        if self.witness.is_none() {
            return;
        }
        if is_cell {
            self.witness_cell_capture(idx);
            return;
        }
        if !self.rc_droppable(t) {
            return;
        }
        if !self.elem_is_handle(t) {
            self.witness_decline("capture:flat");
            return;
        }
        if let Some(w) = self.witness.as_mut()
            && !w.arg_share_move(idx)
        {
            w.poison();
        }
    }

    pub(crate) fn witness_top_let(&mut self, declared: SliceTy, owned: bool, copied: bool) {
        if !self.rc_droppable(declared) {
            return;
        }
        let Some(w) = self.witness.as_mut() else { return };
        match (copied, owned) {
            (true, true) => {
                w.temp_discarded();
                w.temp_move();
            }
            (true, false) | (false, true) => w.temp_move(),
            (false, false) => w.view_share_move(),
        }
    }

    pub(crate) fn witness_module_result(&mut self, name: &str, args: &[almide_ir::IrExpr], hooks_before: usize) {
        let Some(w) = self.witness.as_ref() else { return };
        let scalar = |a: &almide_ir::IrExpr| {
            crate::ty::slice_ty_of(&a.ty, self.types).is_some_and(|t| !self.rc_droppable(t))
        };
        let rebound = |a: &almide_ir::IrExpr| {
            let root = match &a.kind {
                almide_ir::IrExprKind::Var { id } => Some(*id),
                _ => crate::list_mut::record_field_receiver(a).map(|(id, _)| id),
            };
            root.is_some_and(|id| w.hooked_since(hooks_before, witness_mut::var_key(id)))
        };
        if !args.iter().all(|a| scalar(a) || w.hooked_since(hooks_before, node(a)) || rebound(a)) {
            self.witness_decline(&format!("module-arm:unaudited:{name}"));
        }
    }

    pub(crate) fn witness_discard(&mut self) {
        if let Some(w) = self.witness.as_mut() {
            w.temp_discarded();
        }
    }

    pub(crate) fn witness_tail_owned(&mut self) {
        if let Some(w) = self.witness.as_mut() {
            w.tail_owned_move();
        }
    }

    pub(crate) fn witness_tail_var(&mut self, tail: &almide_ir::IrExpr) {
        if self.witness.as_ref().is_none_or(|w| w.dead()) {
            return;
        }
        let src = self.witness_tail_src(tail);
        let view = crate::witness_unwrap::is_extraction_view(tail) || self.witness_top_let_ty(crate::rc_ownership::rc_tail(tail)).is_some();
        if src.is_none() && !view && self.witness_share_select(tail) {
            return;
        }
        let Some(w) = self.witness.as_mut() else { return };
        match src {
            Some(l) if w.ret_move(l) => {}
            None if view => w.view_share_move(),
            None => w.decline("tail:view-result"),
            _ => w.poison(),
        }
    }

    pub(crate) fn witness_loop_back(&mut self, carried: &[u32]) {
        let Some(w) = self.witness.as_mut() else { return };
        for &idx in carried {
            if !w.loop_back_release(idx) {
                w.poison();
            }
        }
        w.frame_replaced();
    }

    pub(crate) fn witness_raw_loop_back(&mut self, loop_form_raw: bool, moved: &[u32]) {
        if loop_form_raw
            && self.witness.is_some()
            && self.rc_frame_params.iter().any(|p| {
                !moved.contains(p) && !self.tail_consumed.contains(p) && !self.loop_back_releasable.contains(p)
            })
        {
            self.witness_decline("loop-back:raw-param-kept");
        }
    }

    pub(crate) fn witness_arg_moved(&mut self, e: &almide_ir::IrExpr, ty: SliceTy) {
        let Some(w) = self.witness.as_mut() else { return };
        w.note_arg(node(e));
        if !self.rc_droppable(ty) {
            return;
        }
        let src = self.witness_src_local(e);
        let Some(w) = self.witness.as_mut() else { return };
        match src {
            Some(l) if w.move_local(l) => {}
            _ => w.poison(),
        }
    }

    pub(crate) fn witness_release_unbound(&mut self, unbound: &std::collections::BTreeSet<u32>) {
        if let Some(w) = self.witness.as_mut() {
            for &idx in unbound {
                w.release_unbound(idx);
            }
        }
    }

    pub(crate) fn witness_dec(&mut self, idx: u32) {
        if let Some(w) = self.witness.as_mut()
            && !w.dec_local(idx)
        {
            w.poison();
        }
    }

    pub(crate) fn witness_branch_open(&mut self) {
        if let Some(w) = self.witness.as_mut() {
            w.branch_open();
        }
    }

    pub(crate) fn witness_branch_arm(&mut self) {
        if let Some(w) = self.witness.as_mut() {
            w.branch_arm();
        }
    }

    pub(crate) fn witness_rc_hold_move(&mut self, local: u32) {
        if self.witness.as_ref().is_some_and(|w| !w.dead()) {
            crate::witness::rc::event('h', Some(local));
        }
    }

    pub(crate) fn witness_branch_open_at(&mut self, anchor: u64) {
        if let Some(w) = self.witness.as_mut() {
            w.branch_open_at(anchor);
        }
    }

    pub(crate) fn witness_branch_arm_at(&mut self, anchor: u64) {
        if let Some(w) = self.witness.as_mut() {
            w.branch_arm_at(anchor);
        }
    }

    pub(crate) fn arm_anchor_here(&self) -> Option<u64> {
        let id = self.arm_anchor();
        self.arm_anchor_bind(id);
        id
    }

    pub(crate) fn arm_anchor(&self) -> Option<u64> {
        self.witness.as_ref()?;
        Some(crate::witness::rc::site_id())
    }

    pub(crate) fn arm_anchor_bind(&self, id: Option<u64>) {
        if let Some(id) = id {
            let at = self.f.byte_len();
            crate::witness::rc::site_window(id, at - 1, at);
        }
    }

    pub(crate) fn witness_branch_anchor(&mut self, anchor: Option<u64>) {
        if let (Some(w), Some(a)) = (self.witness.as_mut(), anchor) {
            w.branch_anchor(a);
        }
    }

    pub(crate) fn witness_branch_close(&mut self) {
        if let Some(w) = self.witness.as_mut() {
            w.branch_close();
        }
    }

    pub(crate) fn witness_loop_open(&mut self) {
        if let Some(w) = self.witness.as_mut() {
            w.loop_open();
        }
    }

    pub(crate) fn witness_loop_close(&mut self) {
        if let Some(w) = self.witness.as_mut() {
            w.loop_close();
        }
    }

    pub(crate) fn witness_loop_jump(&mut self) {
        if let Some(w) = self.witness.as_mut() {
            w.loop_jump();
        }
    }

    pub(crate) fn witness_taking_callback_open(&mut self, cb: &almide_ir::IrExpr, param: u32) {
        let Some(w) = self.witness.as_mut() else { return };
        w.note_arg(node(cb));
        w.loop_open();
        w.held_nothing_yet(param);
    }

    pub(crate) fn witness_callback_open(&mut self, cb: &almide_ir::IrExpr, carried: Option<u32>) {
        let Some(w) = self.witness.as_mut() else { return };
        w.note_arg(node(cb));
        w.loop_open();
        let almide_ir::IrExprKind::Lambda { params, .. } = &cb.kind else { return };
        for (var, _) in params {
            let Some(&(idx, ty)) = self.locals.get(var) else { continue };
            if Some(idx) == carried {
                if self.rc_droppable(ty)
                    && let Some(w) = self.witness.as_mut()
                {
                    w.carried_owned(idx);
                }
            } else {
                self.witness_view_local(idx, ty);
            }
        }
    }
}

#[path = "witness_hooks_tail.rs"]
mod hooks_tail;
