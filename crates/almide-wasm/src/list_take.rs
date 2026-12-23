use almide_ir::visit::{walk_expr, IrVisitor};
use almide_ir::{CallTarget, IrExpr, IrExprKind, VarId};
use wasm_encoder::BlockType;

use crate::emitter::Emitter;
use crate::*;

#[derive(Clone, Copy)]
pub(crate) struct ListTake {
    flag: u32,
}

fn reads(e: &IrExpr, p: VarId) -> usize {
    struct Count(VarId, usize);
    impl IrVisitor for Count {
        fn visit_expr(&mut self, e: &IrExpr) {
            if matches!(e.kind, IrExprKind::Var { id } if id == self.0) {
                self.1 += 1;
            }
            walk_expr(self, e);
        }
    }
    let mut n = Count(p, 0);
    n.visit_expr(e);
    n.1
}

impl Emitter<'_> {
    fn callee_once(&self, target: &CallTarget) -> Option<&FnInfo> {
        let at = match target {
            CallTarget::Named { name } => {
                let name = name.as_str();
                self.cur_module
                    .and_then(|m| self.table.by_name.get(&format!("{m}.{name}")))
                    .or_else(|| self.table.by_name.get(name))
                    .copied()?
            }
            CallTarget::Module { module, func, .. } if module.as_str() == "string" => {
                self.resolve_qualified(&format!("{module}.{func}"))?
            }
            _ => return None,
        };
        let info = self.table.infos.get(at)?;
        (!info.scoped_entry).then_some(info)
    }

    pub(crate) fn sole_moved_read<'e>(&self, body: &'e IrExpr, p: VarId) -> Option<&'e IrExpr> {
        if self.metered || self.cells.contains(&p) || reads(body, p) != 1 {
            return None;
        }
        let mut at = body;
        loop {
            let IrExprKind::Call { target, args, .. } = &at.kind else { return None };
            let info = self.callee_once(target)?;
            let (k, a) = args.iter().enumerate().find(|(_, a)| reads(a, p) == 1)?;
            if matches!(a.kind, IrExprKind::Var { .. }) {
                return info.param_owned.get(k).copied().unwrap_or(false).then_some(a);
            }
            at = a;
        }
    }

    pub(crate) fn list_take_open(&mut self, bh: u32) -> Result<ListTake, EmitError> {
        let flag = self.hold_i32()?;
        let rc = wasm_encoder::MemArg { offset: u64::from(almide_layout::RC.offset), align: 2, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None };
        let window = crate::witness::rc::site_id();
        let from = self.f.byte_len();
        {
            let mut i = self.f.instructions();
            i.local_get(bh).global_get(G_LINE_END).i32_ge_u();
            i.local_get(bh).i32_load(rc).i32_const(1).i32_eq();
            i.i32_and().local_set(flag);
        }
        crate::witness::rc::site_window(window, from, self.f.byte_len());
        if let Some(w) = self.witness.as_mut() {
            w.probe_parked_temp(bh, window);
        }
        Ok(ListTake { flag })
    }

    pub(crate) fn list_take_elem(&mut self, take: ListTake, elem: SliceTy, (bh, ih): (u32, u32), param: u32) {
        self.f.instructions().local_get(take.flag).if_(BlockType::Empty);
        let then_at = self.arm_anchor_here();
        self.witness_branch_open();
        self.witness_branch_arm();
        self.witness_branch_anchor(then_at);
        let window = crate::witness::rc::site_id();
        let from = self.f.byte_len();
        self.f
            .instructions()
            .local_get(bh)
            .local_get(ih)
            .i32_const(elem.slot_size() as i32)
            .i32_mul()
            .i32_add()
            .i32_const(0);
        self.store_ty_slot(elem, 0);
        crate::witness::rc::site_window(window, from, self.f.byte_len());
        if let Some(w) = self.witness.as_mut() {
            w.take_into(param, window);
        }
        self.f.instructions().else_();
        let else_at = self.arm_anchor_here();
        self.witness_branch_arm();
        self.witness_branch_anchor(else_at);
        self.f.instructions().local_get(param).call(F_INC);
        if let Some(w) = self.witness.as_mut()
            && !w.share_local(param)
        {
            w.poison();
        }
        self.witness_branch_close();
        self.f.instructions().end();
    }

    pub(crate) fn settle_taken(&mut self, e: &IrExpr, op: char) -> bool {
        let Some(local) = self.owned_call_marks.use_taken(e) else { return false };
        if let Some(w) = self.witness.as_mut() {
            w.note_arg(crate::witness_hooks::node(e));
            w.settle_local(local, op);
        }
        true
    }
}
