use almide_ir::{CallTarget, IrExpr, IrExprKind, IrMatchArm, IrPattern, VarId};
use wasm_encoder::BlockType;

use crate::emitter::Emitter;
use crate::list_take::{operand_reading, reads};
use crate::types_table::NamedDef;
use crate::*;

#[derive(Clone, Copy)]
struct Slot<'e> {
    local: u32,
    ty: SliceTy,
    read: Option<&'e IrExpr>,
}

pub(crate) struct ShellTake<'e> {
    slots: Vec<Slot<'e>>,
}

#[derive(Clone, Copy)]
pub(crate) struct ShellSource {
    local: u32,
    taken: usize,
}

type Parts<'p> = Vec<(Option<&'p IrPattern>, SliceTy)>;

pub(crate) struct Hands<'h, 'e> {
    pub(crate) ctor: &'h dyn Fn(&str, &IrExpr) -> bool,
    pub(crate) moved: &'h dyn Fn(&'e IrExpr, VarId) -> Option<&'e IrExpr>,
}

impl<'e> Hands<'_, 'e> {
    fn stored_reading(&self, e: &'e IrExpr, p: VarId) -> Option<&'e IrExpr> {
        let one = |e: &&IrExpr| reads(e, p) == 1;
        match &e.kind {
            IrExprKind::Tuple { elements } | IrExprKind::List { elements } => elements.iter().find(one),
            IrExprKind::Record { fields, .. } => fields.iter().map(|(_, f)| f).find(one),
            IrExprKind::OptionSome { expr } | IrExprKind::ResultOk { expr } | IrExprKind::ResultErr { expr } => Some(expr),
            IrExprKind::Call { target: CallTarget::Named { name }, args, .. } if (self.ctor)(name.as_str(), e) => args.iter().find(one),
            _ => None,
        }
    }

    pub(crate) fn read_in(&self, body: &'e IrExpr, p: VarId, valued: bool) -> Option<&'e IrExpr> {
        let mut at = body;
        let mut lands = valued;
        loop {
            if matches!(at.kind, IrExprKind::Var { .. }) {
                return lands.then_some(at);
            }
            if let Some(inner) = self.stored_reading(at, p) {
                (at, lands) = (inner, true);
                continue;
            }
            if let IrExprKind::Block { expr: Some(tail), .. } = &at.kind
                && reads(tail, p) == 1
            {
                at = tail;
                continue;
            }
            return match operand_reading(at, p) {
                Some(inner) if !matches!(inner.kind, IrExprKind::Var { .. }) => self.read_in(inner, p, false),
                Some(_) => None,
                None => (self.moved)(at, p),
            };
        }
    }
}

impl Emitter<'_> {
    fn pattern_parts<'p>(&self, p: &'p IrPattern, ty: SliceTy) -> Option<Parts<'p>> {
        let all = |ps: &'p [IrPattern], tys: Vec<SliceTy>| (ps.len() == tys.len()).then(|| ps.iter().map(Some).zip(tys).collect());
        match (p, ty) {
            (IrPattern::Some { inner }, SliceTy::Option(h)) => Some(vec![(Some(&**inner), self.types.el(h))]),
            (IrPattern::Ok { inner }, SliceTy::Result(o, _)) => Some(vec![(Some(&**inner), self.types.el(o))]),
            (IrPattern::Err { inner }, SliceTy::Result(_, e)) => Some(vec![(Some(&**inner), self.types.el(e))]),
            (IrPattern::Tuple { elements }, SliceTy::Tuple(t)) => all(elements, self.types.tuple_def(t).fields.iter().map(|f| f.0).collect()),
            (IrPattern::Constructor { name, args }, SliceTy::Named(t)) => {
                let NamedDef::Variant(v) = self.types.def(t) else { return None };
                let case = v.cases.iter().find(|c| c.name == *name)?;
                all(args, case.fields.iter().map(|f| f.ty).collect())
            }
            (IrPattern::RecordPattern { name, fields, .. }, SliceTy::Named(t)) => {
                let layout = self.record_pattern_layout(name, t).ok()?;
                let part = |n: &str| fields.iter().find(|f| f.name == n).and_then(|f| f.pattern.as_ref());
                Some(layout.iter().map(|(n, fty, _)| (part(n), *fty)).collect())
            }
            _ => None,
        }
    }

    pub(crate) fn dying_subject(&self, subject: &IrExpr, ty: SliceTy) -> Option<ShellSource> {
        let IrExprKind::Var { id } = &subject.kind else { return None };
        let alone = self.moves.matched == Some(*id) || (self.tail_release_allowed && self.matched_params.contains_key(id));
        if !alone || self.metered || self.cells.contains(id) || !self.rc_droppable(ty) {
            return None;
        }
        if matches!(ty, SliceTy::Named(t) if self.types.named_on_cycle(t)) || self.is_http_call(ty) {
            return None;
        }
        let &(idx, _) = self.locals.get(id)?;
        self.holds_credit(idx).then_some(ShellSource { local: idx, taken: 0 })
    }

    pub(crate) fn settle_shells(&mut self, subject: &IrExpr, arms: usize) {
        let (Some(s), IrExprKind::Var { id }) = (self.shell_source, &subject.kind) else { return };
        if s.taken == arms && self.matched_params.get(id) == Some(&true) {
            self.spent_params.insert(s.local);
        }
    }

    fn shell_plan<'e>(&self, arm: &'e IrMatchArm, ty: SliceTy, valued: bool) -> Option<Vec<Slot<'e>>> {
        let parts = self.pattern_parts(&arm.pattern, ty)?;
        let flat = |p: &Option<&IrPattern>| p.is_none_or(|p| matches!(p, IrPattern::Bind { .. } | IrPattern::Wildcard));
        if !parts.iter().all(|(p, _)| flat(p)) {
            return None;
        }
        let ctor = |name: &str, e: &IrExpr| self.is_variant_ctor(name, e);
        let moved = |e: &'e IrExpr, p: VarId| self.moved_read_in(e, p);
        let hands = Hands { ctor: &ctor, moved: &moved };
        let slots: Option<Vec<_>> = parts
            .iter()
            .filter(|(_, fty)| self.elem_is_handle(*fty))
            .map(|(p, fty)| {
                let Some(IrPattern::Bind { var, .. }) = p else { return None };
                let &(local, _) = self.locals.get(var)?;
                let once = self.read_once_in(&arm.body, *var);
                let read = once.then(|| hands.read_in(&arm.body, *var, valued)).flatten();
                (self.is_owned_handle(*fty) && !self.cells.contains(var)).then_some(Slot { local, ty: *fty, read })
            })
            .collect();
        slots.filter(|s| s.iter().any(|s| s.read.is_some()))
    }

    pub(crate) fn shell_open<'e>(&mut self, arm: &'e IrMatchArm, ty: SliceTy, valued: bool) -> Option<ShellTake<'e>> {
        let slots = self.shell_source.and_then(|_| self.shell_plan(arm, ty, valued))?;
        let source = self.shell_source.as_mut().map(|s| {
            s.taken += 1;
            s.local
        })?;
        self.emit_shell(source, ty, &slots);
        for s in &slots {
            match s.read {
                Some(read) => self.owned_call_marks.set_taken(read, s.local),
                None => self.arm_rests.hold_local(s.local, s.ty),
            }
        }
        Some(ShellTake { slots })
    }

    pub(crate) fn shell_close(&mut self, shell: Option<ShellTake<'_>>) -> Result<(), EmitError> {
        for s in shell.into_iter().flat_map(|s| s.slots) {
            match s.read {
                Some(read) if self.owned_call_marks.end_taken(read) != 1 => return unsup("match-take:read"),
                Some(_) => {}
                None => self.release_arm_rest(s.local, s.ty),
            }
        }
        Ok(())
    }

    fn emit_shell(&mut self, source: u32, ty: SliceTy, slots: &[Slot<'_>]) {
        if let Some(w) = self.witness.as_mut() {
            slots.iter().for_each(|s| w.slot_unheld(s.local, s.read.is_some()));
        }
        let probe = self.uniqueness_test(source);
        if let Some(w) = self.witness.as_mut() {
            w.probe_cursor(source, probe);
        }
        self.f.instructions().if_(BlockType::Empty);
        self.shell_arm(true);
        let window = crate::witness::rc::site_id();
        let from = self.f.byte_len();
        self.f.instructions().local_get(source).call(F_FREE);
        crate::witness::rc::site_window(window, from, self.f.byte_len());
        if let Some(w) = self.witness.as_mut() {
            slots.iter().for_each(|s| w.take_into(s.local, window));
        }
        self.witness_dec(source);
        self.f.instructions().else_();
        self.shell_arm(false);
        for l in slots.iter().map(|s| s.local) {
            self.f.instructions().local_get(l).call(F_INC);
            if let Some(w) = self.witness.as_mut()
                && !w.share_local(l)
            {
                w.poison();
            }
        }
        let dec = self.dec_fn_of(ty);
        self.f.instructions().local_get(source).call(dec);
        self.witness_dec(source);
        self.witness_branch_close();
        self.f.instructions().end().i32_const(0).local_set(source);
        if let Some(w) = self.witness.as_mut() {
            w.empty_local(source);
        }
    }

    fn shell_arm(&mut self, first: bool) {
        let at = self.arm_anchor_here();
        if first {
            self.witness_branch_open();
        }
        self.witness_branch_arm();
        self.witness_branch_anchor(at);
    }
}
