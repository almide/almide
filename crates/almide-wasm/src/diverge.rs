use almide_ir::{CallTarget, IrExpr, IrExprKind};
use almide_types::types::Ty;

use crate::emitter::Emitter;
use crate::*;

pub(crate) fn is_diverging_call(target: &CallTarget) -> bool {
    match target {
        CallTarget::Named { name } => name.as_str() == "panic",
        CallTarget::Module { module, func, .. } => module.as_str() == "process" && func.as_str() == "exit",
        _ => false,
    }
}

pub(crate) fn diverging_fns(program_fns: &[(&almide_ir::IrFunction, Option<String>, u32)], table: &crate::FnTable) -> Vec<bool> {
    let mut out = vec![false; program_fns.len()];
    loop {
        let mut changed = false;
        for (i, (f, qual, _)) in program_fns.iter().enumerate() {
            if out[i] {
                continue;
            }
            let module = crate::emit::fn_module(qual.as_deref(), f);
            let hit = |t: &CallTarget| {
                let j = match t {
                    CallTarget::Named { name } => module
                        .and_then(|m| table.by_name.get(&format!("{m}.{name}")))
                        .or_else(|| table.by_name.get(name.as_str())),
                    CallTarget::Module { module, func, .. } => table.by_name.get(&format!("{module}.{func}")),
                    _ => None,
                };
                is_diverging_call(t) || j.is_some_and(|&j| out[j])
            };
            if tail_diverges(&f.body, &hit) {
                out[i] = true;
                changed = true;
            }
        }
        if !changed {
            return out;
        }
    }
}

fn tail_diverges(e: &IrExpr, hit: &impl Fn(&CallTarget) -> bool) -> bool {
    match &e.kind {
        IrExprKind::Call { target, .. } => hit(target),
        IrExprKind::If { then, else_, .. } => tail_diverges(then, hit) && tail_diverges(else_, hit),
        IrExprKind::Block { expr: Some(t), .. } => tail_diverges(t, hit),
        IrExprKind::Block { stmts, expr: None } => matches!(
            stmts.last().map(|s| &s.kind),
            Some(almide_ir::IrStmtKind::Expr { expr }) if tail_diverges(expr, hit)
        ),
        _ => false,
    }
}

impl Emitter<'_> {
    pub(crate) fn witness_diverged(&mut self, callee: usize) {
        if self.table.infos[callee].diverges && !matches!(self.table.infos[callee].ret, Some(SliceTy::Result(..))) {
            self.f.instructions().unreachable();
            if let Some(w) = self.witness.as_mut() {
                w.abort_end();
            }
        }
    }

    pub(crate) fn diverged_call_value(
        &mut self,
        target: &CallTarget,
        want: Option<SliceTy>,
    ) -> Result<SliceTy, EmitError> {
        let Some(t) = want else { return unsup("diverging-call-untyped") };
        if !self.never_returns(target) {
            self.f.instructions().unreachable();
        }
        Ok(t)
    }

    pub(crate) fn lower_node_or_never(&mut self, e: &IrExpr, want: Option<SliceTy>) -> Result<SliceTy, EmitError> {
        crate::debug_lines::enter(self.f.byte_len(), e.span);
        let r = self.lower_node_or_never_unspanned(e, want);
        crate::debug_lines::leave(self.f.byte_len());
        r
    }

    fn lower_node_or_never_unspanned(&mut self, e: &IrExpr, want: Option<SliceTy>) -> Result<SliceTy, EmitError> {
        let never_unwrap =
            e.ty == Ty::Never && matches!(e.kind, IrExprKind::Try { .. } | IrExprKind::Unwrap { .. });
        match want {
            Some(w) if never_unwrap => {
                self.in_tail = false;
                if self.lower_node(e, None)? != w {
                    self.f.instructions().drop().unreachable();
                }
                Ok(w)
            }
            _ => match self.routine(|r: &Option<_>| r.is_some(), |em| em.try_concat_dying(e))? {
                Some(t) => Ok(t),
                None => self.lower_node(e, want),
            },
        }
    }
}
