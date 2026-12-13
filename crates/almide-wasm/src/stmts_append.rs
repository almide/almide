use almide_ir::IrExprKind;
use wasm_encoder::ValType;

use crate::emitter::Emitter;
use crate::*;

impl Emitter<'_> {
    pub(crate) fn try_str_append_assign(
        &mut self,
        var: &almide_ir::VarId,
        value: &IrExpr,
    ) -> Result<bool, EmitError> {
        if self.metered || self.cells.contains(var) {
            return Ok(false);
        }
        let Some(&(idx, SliceTy::Scalar(Scalar::Str))) = self.locals.get(var) else {
            return Ok(false);
        };
        let is_var = |e: &IrExpr| matches!(&e.kind, IrExprKind::Var { id } if id == var);
        let tail;
        let right = match concat_operands(value, almide_ir::BinOp::ConcatStr) {
            Some((left, right)) if is_var(left) => right,
            _ => match interp_tail(value, *var, is_var) {
                Some((_, t)) => {
                    tail = self.owned_call_marks.pin(t);
                    &*tail
                }
                None => return Ok(false),
            },
        };
        self.f.instructions().local_get(idx);
        self.lower(right, Some(STR))?;
        let release = self.hold_owned_operand(right)?;
        self.f.instructions().call(F_STR_APPEND).local_set(idx);
        self.release_owned_operand(release);
        self.rc_own(idx, STR);
        Ok(true)
    }

    pub(crate) fn hold_owned_operand(&mut self, e: &IrExpr) -> Result<Option<u32>, EmitError> {
        if matches!(e.kind, IrExprKind::LitStr { .. }) || !self.rc_owned_result(e) {
            return Ok(None);
        }
        let h = self.hold_i32()?;
        self.f.instructions().local_tee(h);
        self.witness_discard();
        Ok(Some(h))
    }

    pub(crate) fn release_owned_operand(&mut self, held: Option<u32>) {
        if let Some(h) = held {
            let dec = self.dec_fn_of(STR);
            self.f.instructions().local_get(h).call(dec);
            self.release_i32();
        }
    }

    pub(crate) fn try_list_append_assign(
        &mut self,
        var: &almide_ir::VarId,
        value: &IrExpr,
    ) -> Result<bool, EmitError> {
        if self.metered || self.cells.contains(var) {
            return Ok(false);
        }
        let Some(&(idx, SliceTy::List(h))) = self.locals.get(var) else {
            return Ok(false);
        };
        let is_var = |e: &IrExpr| matches!(&e.kind, IrExprKind::Var { id } if id == var);
        let (lit, front) = match concat_operands(value, almide_ir::BinOp::ConcatList) {
            Some((left, right)) if is_var(left) => (right, false),
            _ => match crate::tail_append::prepend_operands(value) {
                Some((left, right)) if is_var(right) => (left, true),
                _ => return Ok(false),
            },
        };
        let IrExprKind::List { elements } = &lit.kind else {
            return Ok(false);
        };
        let [elem] = &elements[..] else {
            return Ok(false);
        };
        let el = self.types.el(h);
        let cow = self.cow_fn_of(SliceTy::List(h));
        self.f.instructions().local_get(idx).call(cow);
        self.lower(elem, Some(el))?;
        if el.val_type() == ValType::F64 {
            self.f.instructions().i64_reinterpret_f64();
        }
        self.rc_share_guard(elem, el);
        self.witness_store(elem, el);
        let push = if el.slot_size() == 8 { F_LIST_PUSH_8 } else { F_LIST_PUSH_4 };
        self.f.instructions().call(push);
        if front {
            self.shift_pushed_to_front(el.slot_size())?;
        }
        self.f.instructions().local_set(idx);
        self.rc_own(idx, SliceTy::List(h));
        Ok(true)
    }

    pub(crate) fn try_map_set_assign(
        &mut self,
        var: &almide_ir::VarId,
        value: &IrExpr,
    ) -> Result<bool, EmitError> {
        let IrExprKind::Call {
            target: almide_ir::CallTarget::Module { module, func, .. },
            args,
            ..
        } = &value.kind
        else {
            return Ok(false);
        };
        if module.as_str() != "map" || func.as_str() != "set" {
            return Ok(false);
        }
        let [recv, key, val] = &args[..] else {
            return Ok(false);
        };
        if !matches!(&recv.kind, IrExprKind::Var { id } if id == var) {
            return Ok(false);
        }
        self.try_map_set_in_place(var, key, val)
    }
}

struct FieldPlace {
    idx: u32,
    root: SliceTy,
    global: bool,
    inner: Vec<(SliceTy, u32)>,
    leaf: (SliceTy, u32),
}

enum Appended<'a> {
    Str(&'a IrExpr),
    Built(std::rc::Rc<IrExpr>),
    Elem(&'a IrExpr),
}

impl Emitter<'_> {
    pub(crate) fn try_field_append_assign(
        &mut self,
        target: &almide_ir::VarId,
        path: &[almide_base::intern::Sym],
        value: &IrExpr,
    ) -> Result<bool, EmitError> {
        let Some(place) = self.field_append_place(target, path) else {
            return Ok(false);
        };
        let is_place = |e: &IrExpr| {
            crate::list_mut::record_field_receiver(e).is_some_and(|(id, p)| id == *target && p == path)
        };
        let free_of_root = |e: &IrExpr| !almide_ir::free_vars::free_vars(e, &Default::default()).contains(target);
        let (head, appended) = match place.leaf.0 {
            SliceTy::Scalar(Scalar::Str) => match concat_operands(value, almide_ir::BinOp::ConcatStr) {
                Some((left, right)) if is_place(left) && free_of_root(right) && appended_admitted(&place, right) => {
                    (left, Appended::Str(right))
                }
                _ => match interp_tail(value, *target, is_place) {
                    Some((head, tail)) if !place.global => (head, Appended::Built(self.owned_call_marks.pin(tail))),
                    _ => return Ok(false),
                },
            },
            SliceTy::List(_) => match concat_operands(value, almide_ir::BinOp::ConcatList) {
                Some((left, right)) if is_place(left) => match &right.kind {
                    IrExprKind::List { elements }
                        if elements.len() == 1
                            && (free_of_root(&elements[0]) || reads_only(&elements[0]))
                            && appended_admitted(&place, &elements[0]) =>
                    {
                        (left, Appended::Elem(&elements[0]))
                    }
                    _ => return Ok(false),
                },
                _ => return Ok(false),
            },
            _ => return Ok(false),
        };
        self.emit_field_append(target, head, &place, appended)?;
        Ok(true)
    }

    pub(crate) fn try_field_push_str(&mut self, recv: &IrExpr, x: &IrExpr) -> Result<bool, EmitError> {
        let Some((target, path)) = crate::list_mut::record_field_receiver(recv) else {
            return Ok(false);
        };
        let Some(place) = self.field_append_place(&target, &path) else {
            return Ok(false);
        };
        if place.leaf.0 != STR
            || almide_ir::free_vars::free_vars(x, &Default::default()).contains(&target)
            || !appended_admitted(&place, x)
        {
            return Ok(false);
        }
        self.emit_field_append(&target, recv, &place, Appended::Str(x))?;
        self.witness_inline_arg(x);
        Ok(true)
    }

    pub(crate) fn try_field_push_list(&mut self, recv: &IrExpr, v: &IrExpr) -> Result<bool, EmitError> {
        let Some((target, path)) = crate::list_mut::record_field_receiver(recv) else {
            return Ok(false);
        };
        let Some(place) = self.field_append_place(&target, &path) else {
            return Ok(false);
        };
        if !matches!(place.leaf.0, SliceTy::List(_))
            || (almide_ir::free_vars::free_vars(v, &Default::default()).contains(&target) && !reads_only(v))
            || !appended_admitted(&place, v)
        {
            return Ok(false);
        }
        self.emit_field_append(&target, recv, &place, Appended::Elem(v))?;
        self.witness_inline_arg(v);
        Ok(true)
    }

    fn field_append_place(&self, target: &almide_ir::VarId, path: &[almide_base::intern::Sym]) -> Option<FieldPlace> {
        if self.metered || self.cells.contains(target) {
            return None;
        }
        let (idx, root, global) = self.mut_var(target)?;
        let (leaf_field, inner_fields) = path.split_last()?;
        let mut cur = root;
        let mut inner = Vec::with_capacity(inner_fields.len());
        for field in inner_fields {
            if !matches!(cur, SliceTy::Named(_)) || !self.rc_droppable(cur) {
                return None;
            }
            let slot = self.record_field_slot(cur, field).ok()?;
            inner.push(slot);
            cur = slot.0;
        }
        if !matches!(cur, SliceTy::Named(_)) || !self.rc_droppable(cur) {
            return None;
        }
        let leaf = self.record_field_slot(cur, leaf_field).ok()?;
        matches!(leaf.0, SliceTy::Scalar(Scalar::Str) | SliceTy::List(_))
            .then_some(FieldPlace { idx, root, global, inner, leaf })
    }

    fn emit_field_append(
        &mut self,
        target: &almide_ir::VarId,
        head: &IrExpr,
        place: &FieldPlace,
        appended: Appended<'_>,
    ) -> Result<(), EmitError> {
        let early = match &appended {
            Appended::Elem(elem) if almide_ir::free_vars::free_vars(elem, &Default::default()).contains(target) => {
                let SliceTy::List(h) = place.leaf.0 else { return unsup("field-append:leaf") };
                let el = self.types.el(h);
                self.lower_pushed_elem(elem, el)?;
                let t = if el.slot_size() == 8 { self.hold_i64()? } else { self.hold_i32()? };
                self.f.instructions().local_set(t);
                Some((t, el.slot_size() == 8))
            }
            _ => None,
        };
        self.make_mut_place_unique(head)?;
        self.witness_mut_rebind(*target, place.global);
        let (lty, loff) = place.leaf;
        let hp = self.hold_i32()?;
        self.emit_read_mut_var(target, place.idx, place.root, place.global);
        for &(fty, off) in &place.inner {
            self.load_ty_slot(fty, off);
        }
        self.f.instructions().local_tee(hp).local_get(hp);
        self.load_ty_slot(lty, loff);
        match appended {
            Appended::Str(right) => self.append_str_to_slot(right, loff)?,
            Appended::Built(right) => self.append_str_to_slot(&right, loff)?,
            Appended::Elem(elem) => {
                let SliceTy::List(h) = lty else { return unsup("field-append:leaf") };
                let el = self.types.el(h);
                match early {
                    Some((t, _)) => {
                        self.f.instructions().local_get(t);
                    }
                    None => self.lower_pushed_elem(elem, el)?,
                }
                let push = if el.slot_size() == 8 { F_LIST_PUSH_8 } else { F_LIST_PUSH_4 };
                self.f.instructions().call(push);
                self.store_ty_slot(lty, loff);
            }
        }
        self.release_i32();
        match early {
            Some((_, true)) => self.release_i64(),
            Some((_, false)) => self.release_i32(),
            None => {}
        }
        Ok(())
    }

    fn lower_pushed_elem(&mut self, elem: &IrExpr, el: SliceTy) -> Result<(), EmitError> {
        self.lower(elem, Some(el))?;
        if el.val_type() == ValType::F64 {
            self.f.instructions().i64_reinterpret_f64();
        }
        self.rc_share_guard(elem, el);
        self.witness_store(elem, el);
        Ok(())
    }

    fn append_str_to_slot(&mut self, right: &IrExpr, off: u32) -> Result<(), EmitError> {
        self.lower(right, Some(STR))?;
        let release = self.hold_owned_operand(right)?;
        self.f.instructions().call(F_STR_APPEND);
        self.store_ty_slot(STR, off);
        self.release_owned_operand(release);
        Ok(())
    }
}

fn appended_admitted(place: &FieldPlace, e: &IrExpr) -> bool {
    !place.global || reads_only(e)
}

fn reads_only(e: &IrExpr) -> bool {
    match &e.kind {
        IrExprKind::Tuple { elements } | IrExprKind::List { elements } => elements.iter().all(reads_only),
        IrExprKind::Record { fields, .. } => fields.iter().all(|(_, f)| reads_only(f)),
        _ => is_inert(e),
    }
}

fn is_inert(e: &IrExpr) -> bool {
    match &e.kind {
        IrExprKind::LitInt { .. }
        | IrExprKind::LitFloat { .. }
        | IrExprKind::LitStr { .. }
        | IrExprKind::LitBool { .. }
        | IrExprKind::Unit
        | IrExprKind::Var { .. } => true,
        IrExprKind::BinOp { left, right, .. } => is_inert(left) && is_inert(right),
        IrExprKind::UnOp { operand, .. } => is_inert(operand),
        IrExprKind::Member { object, .. } | IrExprKind::TupleIndex { object, .. } => is_inert(object),
        _ => false,
    }
}

pub(crate) fn concat_operands(value: &IrExpr, op: almide_ir::BinOp) -> Option<(&IrExpr, &IrExpr)> {
    match &value.kind {
        IrExprKind::BinOp { op: o, left, right } if *o == op => Some((left, right)),
        IrExprKind::Block { stmts, expr: Some(tail) } if stmts.len() == 1 => {
            let almide_ir::IrStmtKind::Bind { var: t, value: bound, .. } = &stmts[0].kind else { return None };
            let IrExprKind::BinOp { op: o, left, right } = &tail.kind else { return None };
            if *o != op || !matches!(&right.kind, IrExprKind::Var { id } if id == t) {
                return None;
            }
            Some((left, bound))
        }
        _ => None,
    }
}

pub(crate) fn interp_tail(
    value: &IrExpr,
    root: almide_ir::VarId,
    is_place: impl Fn(&IrExpr) -> bool,
) -> Option<(&IrExpr, IrExpr)> {
    let (stmts, interp) = match &value.kind {
        IrExprKind::Block { stmts, expr: Some(t) } if matches!(t.kind, IrExprKind::StringInterp { .. }) => {
            (Some(stmts), t.as_ref())
        }
        _ => (None, value),
    };
    let IrExprKind::StringInterp { parts } = &interp.kind else { return None };
    if !almide_ir::free_vars::interp_extends_place(parts, root, is_place) {
        return None;
    }
    let Some(almide_ir::IrStringPart::Expr { expr: head }) = parts.first() else { return None };
    let rest = parts[1..].to_vec();
    let kind = match rest.as_slice() {
        [almide_ir::IrStringPart::Lit { value }] => IrExprKind::LitStr { value: value.clone() },
        _ => IrExprKind::StringInterp { parts: rest },
    };
    let ty = almide_types::types::Ty::String;
    let piece = IrExpr { kind, ty: ty.clone(), span: interp.span, def_id: None };
    let Some(stmts) = stmts else { return Some((head, piece)) };
    let kind = IrExprKind::Block { stmts: stmts.clone(), expr: Some(Box::new(piece)) };
    let block = IrExpr { kind, ty, span: value.span, def_id: None };
    (!almide_ir::free_vars::free_vars(&block, &Default::default()).contains(&root)).then_some((head, block))
}
