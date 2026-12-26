use almide_ir::visit::{walk_expr, walk_stmt, IrVisitor};
use almide_ir::{CallTarget, IrExpr, IrExprKind, IrStmt, IrStmtKind};
use wasm_encoder::BlockType;

use crate::emitter::Emitter;
use crate::list_range_head::LoopSrc;
use crate::list_take::TakeSite;
use crate::*;

enum Stage<'a> {
    Map(&'a IrExpr),
    Filter(&'a IrExpr),
}

#[derive(Clone, Copy)]
struct FusedEl<'s, 'e> {
    stages: &'s [&'s Stage<'e>],
    drop: Option<usize>,
    from: usize,
    src: LoopSrc,
    pair: Option<(u32, SliceTy, u32, u32, u32)>,
    elem0: SliceTy,
    acc: u32,
    item: u32,
    acc_ty: SliceTy,
    cb: Option<&'e IrExpr>,
    fold: Option<&'s (Vec<u32>, &'e IrExpr)>,
    xs: &'e IrExpr,
    noted: bool,
    head: &'e IrExpr,
    take: Option<TakeSite<'e>>,
}

fn fused_stride(stages: &[&Stage]) -> Option<(usize, bool)> {
    use almide_types::types::Ty;
    let mut defs = std::collections::HashMap::new();
    let mut ivar = None;
    let mut prev: Option<&IrExpr> = None;
    for (k, st) in stages.iter().enumerate() {
        let (Stage::Map(f) | Stage::Filter(f)) = **st;
        let IrExprKind::Lambda { params, body, .. } = &f.kind else { return None };
        let [(p, Ty::Int)] = params.as_slice() else { return None };
        match prev {
            None => ivar = Some(*p),
            Some(b) => {
                defs.insert(*p, b);
            }
        }
        match st {
            Stage::Map(_) if crate::stride::pure_int(body) => prev = Some(body),
            Stage::Map(_) => return None,
            Stage::Filter(_) => return Some((k, crate::stride::parity_test(body, ivar?, &defs)?)),
        }
    }
    None
}

fn judge_stage(e: &IrExpr) -> almide_ir::fusion::Stage {
    struct Scan {
        pure: bool,
        total: bool,
    }
    impl IrVisitor for Scan {
        fn visit_expr(&mut self, e: &IrExpr) {
            match &e.kind {
                IrExprKind::Call { target, .. } => match target {
                    CallTarget::Module { module, .. } => {
                        if !almide_ir::fusion::stdlib_module_is_pure(module.as_str()) {
                            self.pure = false;
                        }
                        if !almide_ir::fusion::stdlib_module_is_total(module.as_str()) {
                            self.total = false;
                        }
                    }
                    _ => self.pure = false,
                },
                IrExprKind::BinOp { op, right, .. } => {
                    if almide_ir::speculation::binop_may_trap(*op, right) {
                        self.total = false;
                    }
                }
                IrExprKind::IndexAccess { .. } | IrExprKind::MapAccess { .. } => self.total = false,
                IrExprKind::RuntimeCall { .. }
                | IrExprKind::Fan { .. }
                | IrExprKind::Lambda { .. } => self.pure = false,
                _ => {}
            }
            if self.pure {
                walk_expr(self, e);
            }
        }
        fn visit_stmt(&mut self, s: &IrStmt) {
            if matches!(
                s.kind,
                IrStmtKind::Assign { .. } | IrStmtKind::IndexAssign { .. } | IrStmtKind::FieldAssign { .. }
                    | IrStmtKind::MapInsert { .. }
            ) {
                self.pure = false;
            }
            if self.pure {
                walk_stmt(self, s);
            }
        }
    }
    let mut s = Scan { pure: true, total: true };
    s.visit_expr(e);
    almide_ir::fusion::Stage { pure: s.pure, total: s.total, short_circuits: false }
}

impl Emitter<'_> {
    fn release_fused_owners(&mut self, owners: &[(u32, SliceTy)]) {
        for &(local, t) in owners {
            let dec = self.dec_fn_of(t);
            self.f.instructions().local_get(local).call(dec);
        }
    }

    fn enumerate_adapter<'e>(&self, cur: &'e IrExpr, first: &Stage) -> Option<&'e IrExpr> {
        let IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. } = &cur.kind else { return None };
        if module.as_str() != "list" || func.as_str() != "enumerate" || args.len() != 1 {
            return None;
        }
        let Stage::Map(f) = first else { return None };
        let IrExprKind::Lambda { params, body, .. } = &f.kind else { return None };
        let [(pair, _)] = params.as_slice() else { return None };
        if !crate::list_enumerate_fold::projections_only(body, *pair) {
            return None;
        }
        let Some(SliceTy::List(h)) = slice_ty_of(&args[0].ty, self.types) else { return None };
        matches!(self.types.el(h), INT | FLOAT | BOOL).then_some(&args[0])
    }

    pub(crate) fn lower_list_fold_fused(
        &mut self,
        xs: &IrExpr,
        init: &IrExpr,
        cb: &IrExpr,
    ) -> Result<Option<Option<Lowered>>, EmitError> {
        self.lower_list_reduction_fused(xs, init, Some(cb))
    }

    pub(crate) fn lower_list_sum_fused(&mut self, xs: &IrExpr) -> Result<Option<Option<Lowered>>, EmitError> {
        let Some(SliceTy::List(h)) = slice_ty_of(&xs.ty, self.types) else { return Ok(None) };
        let (kind, ty) = match self.types.el(h) {
            INT => (IrExprKind::LitInt { value: 0 }, almide_types::types::Ty::Int),
            FLOAT => (IrExprKind::LitFloat { value: 0.0 }, almide_types::types::Ty::Float),
            _ => return Ok(None),
        };
        let zero = IrExpr { kind, ty, span: None, def_id: None };
        self.lower_list_reduction_fused(xs, &zero, None)
    }

    fn lower_list_reduction_fused(
        &mut self,
        xs: &IrExpr,
        init: &IrExpr,
        cb: Option<&IrExpr>,
    ) -> Result<Option<Option<Lowered>>, EmitError> {
        let mut stages_rev: Vec<Stage> = Vec::new();
        let mut cur = xs;
        while let IrExprKind::Call {
            target: CallTarget::Module { module, func, .. }, args, ..
        } = &cur.kind
        {
            if module.as_str() != "list" {
                break;
            }
            match (func.as_str(), args.as_slice()) {
                ("map", [inner, f]) => {
                    stages_rev.push(Stage::Map(f));
                    cur = inner;
                }
                ("filter", [inner, f]) => {
                    stages_rev.push(Stage::Filter(f));
                    cur = inner;
                }
                _ => break,
            }
        }
        let walk = crate::bytes::widened_byte_walk(cur);
        if stages_rev.is_empty() && walk.is_none() {
            return Ok(None);
        }
        let mut verdicts = Vec::new();
        if walk.is_some() {
            verdicts.extend(crate::bytes::byte_form(cur).map(|f| f.stage()));
        }
        for st in stages_rev.iter().rev() {
            let f = match st {
                Stage::Map(f) | Stage::Filter(f) => *f,
            };
            let IrExprKind::Lambda { body, .. } = &f.kind else {
                return Ok(None);
            };
            verdicts.push(judge_stage(body));
        }
        if let Some(cb) = cb {
            let IrExprKind::Lambda { body, .. } = &cb.kind else {
                return Ok(None);
            };
            let (b, i) = (judge_stage(body), judge_stage(init));
            verdicts.push(almide_ir::fusion::Stage { pure: b.pure && i.pure, total: b.total && i.total, short_circuits: false });
        }
        if !almide_ir::fusion::stages_mergeable(&verdicts) {
            return Ok(None);
        }
        let stages: Vec<&Stage> = stages_rev.iter().rev().collect();
        let enumerated = stages.first().and_then(|first| self.enumerate_adapter(cur, first));

        let Some(acc_ty) = slice_ty_of(&init.ty, self.types) else {
            return unsup(&format!("list-fold-acc:{}", ty_name(&init.ty)));
        };
        let fold = cb.map(|cb| self.hof_lambda(cb, 2)).transpose()?;
        let (acc, item) = match &fold {
            Some((params, _)) => (params[0], params[1]),
            None => (self.hold_val(acc_ty)?, self.hold_val(acc_ty)?),
        };
        let parked = self.borrowed_temps.len();
        let src = match (enumerated, &walk) {
            (Some(inner), _) => self.loop_src_open_block(inner, init)?,
            (None, Some((block, consumed))) => {
                for node in consumed {
                    self.witness_inline_arg(node);
                }
                self.loop_src_open_bytes(block, init)?
            }
            (None, None) => self.loop_src_open(cur, init)?,
        };
        let take = self.fused_take(stages.first().filter(|_| enumerated.is_none()), parked, src)?;
        self.lower_arg(init, Some(acc_ty), ArgMode::Retain)?;
        self.f.instructions().local_set(acc);

        let elem0 = src.elem();
        let pair = match (enumerated, src) {
            (Some(_), LoopSrc::Block { idx: ih, .. }) => {
                let ti = self.types.tuple(vec![INT, elem0]);
                let def = self.types.tuple_def(ti);
                let (io, vo, size) = (def.fields[0].1, def.fields[1].1, def.size);
                let p = self.hold_i32()?;
                self.f.instructions().i32_const(size as i32).call(F_ALLOC).local_set(p);
                Some((p, SliceTy::Tuple(ti), io, vo, ih))
            }
            _ => None,
        };
        let el = FusedEl { stages: &stages, drop: None, from: 0, src, pair, elem0, acc, item, acc_ty, cb, fold: fold.as_ref(), xs, noted: false, head: cur, take };
        match (src, pair, fused_stride(&stages)) {
            (LoopSrc::Count { cur, end }, None, Some((drop, keep))) => {
                self.fused_strided(&FusedEl { drop: Some(drop), ..el }, cur, end, keep)?;
            }
            _ => {
                self.f.instructions().block(BlockType::Empty).loop_(BlockType::Empty);
                self.loop_src_exit(src);
                self.fused_element(&el)?;
                self.loop_src_step(src);
            }
        }
        if let Some((p, ..)) = pair {
            self.f.instructions().local_get(p).call(F_DEC_FLAT);
            self.release_i32();
        }
        self.f.instructions().local_get(acc);
        self.take_site_close(take.is_some());
        self.loop_src_close(src);
        if cb.is_none() {
            self.release_val(acc_ty);
            self.release_val(acc_ty);
        }
        Ok(Some(Some(Lowered::owned(acc_ty))))
    }

    fn fused_take<'e>(&mut self, first: Option<&&Stage<'e>>, parked: usize, src: LoopSrc) -> Result<Option<TakeSite<'e>>, EmitError> {
        let Some(Stage::Map(f)) = first else { return Ok(None) };
        let (p, _) = self.hof_lambda(f, 1)?;
        self.take_source_open((f, 0), parked, src, p[0])
    }

    fn fused_strided(&mut self, x: &FusedEl<'_, '_>, cur: u32, end: u32, keep: bool) -> Result<(), EmitError> {
        let n = self.strided_header(cur, end, false, keep)?;
        let affine = match x.stages.first() {
            Some(Stage::Map(f)) if x.drop.is_some_and(|d| d > 0) => match &f.kind {
                IrExprKind::Lambda { params, body, .. } => params.first().and_then(|(p, _)| crate::stride::affine(body, *p)),
                _ => None,
            },
            _ => None,
        };
        let (from, k) = match affine {
            Some((k, c)) => {
                self.f.instructions().local_get(cur).i64_const(k).i64_mul().i64_const(c).i64_add().local_set(cur);
                (1, k)
            }
            None => (0, 1),
        };
        let x = FusedEl { from, ..*x };
        let step = k.wrapping_mul(2);
        let next = self.hold_i64()?;
        self.strided_lane_open(n);
        self.fused_element(&x)?;
        self.f.instructions().local_get(cur).i64_const(step).i64_add().local_set(next);
        self.fused_element(&FusedEl { noted: true, src: LoopSrc::Count { cur: next, end }, ..x })?;
        self.release_i64();
        self.f.instructions().local_get(cur).i64_const(step.wrapping_mul(2)).i64_add().local_set(cur);
        self.strided_middle(n);
        self.fused_element(&FusedEl { noted: true, ..x })?;
        self.strided_footer();
        Ok(())
    }

    fn fused_element(&mut self, x: &FusedEl<'_, '_>) -> Result<(), EmitError> {
        let FusedEl { stages, drop, from, src, pair, elem0, acc, item, acc_ty, cb, fold, xs, noted, head, take } = *x;
        if noted {
            self.witness_fused_reopen(acc, acc_ty);
        } else {
            self.witness_fused_open(xs, cb, acc, acc_ty);
        }
        self.f.instructions().block(BlockType::Empty);
        if let Some((p, ..)) = pair {
            self.f.instructions().local_get(p);
        }
        self.loop_src_load(src);
        let mut cur_ty = elem0;
        if let Some((p, pair_ty, io, vo, ih)) = pair {
            self.witness_inline_arg(head);
            self.store_ty_slot(elem0, vo);
            self.f.instructions().local_get(p).local_get(ih).i64_extend_i32_u();
            self.store_ty_slot(INT, io);
            self.f.instructions().local_get(p);
            cur_ty = pair_ty;
        }
        let mut owners: Vec<(u32, SliceTy)> = Vec::new();
        let mut pending: Option<SliceTy> = None;
        for (k, st) in stages.iter().enumerate() {
            if k < from || Some(k) == drop {
                continue;
            }
            match st {
                Stage::Map(f) => {
                    let (p, body) = self.hof_lambda(f, 1)?;
                    self.f.instructions().local_set(p[0]);
                    self.witness_stage_param(p[0], cur_ty, pending.is_some());
                    owners.extend(pending.take().map(|t| (p[0], t)));
                    let site = take.filter(|_| k == 0);
                    self.take_site_enter(&site);
                    let Some(u) = slice_ty_of(&body.ty, self.types) else {
                        return unsup(&format!("fuse-map-ret:{}", ty_name(&body.ty)));
                    };
                    self.lower(body, Some(u))?;
                    self.take_site_leave(&site)?;
                    if self.elem_is_handle(u) && self.rc_owned_result(body) {
                        pending = Some(u);
                    }
                    cur_ty = u;
                }
                Stage::Filter(f) => {
                    let (p, body) = self.hof_lambda(f, 1)?;
                    self.f.instructions().local_set(p[0]);
                    self.witness_stage_param(p[0], cur_ty, pending.is_some());
                    owners.extend(pending.take().map(|t| (p[0], t)));
                    self.lower(body, Some(BOOL))?;
                    self.witness_filter_skip();
                    self.f.instructions().i32_eqz().if_(BlockType::Empty);
                    self.release_fused_owners(&owners);
                    self.f.instructions().br(1).end();
                    self.f.instructions().local_get(p[0]);
                }
            }
        }
        self.f.instructions().local_set(item);
        self.witness_stage_param(item, cur_ty, pending.is_some());
        owners.extend(pending.take().map(|t| (item, t)));
        if let (Some(cb), Some((_, fold_body))) = (cb, fold) {
            self.lower_fold_body(cb, fold_body, acc_ty)?;
            self.rc_share_guard(fold_body, acc_ty);
            if let Some(dec) = self.elem_is_handle(acc_ty).then(|| self.dec_fn_of(acc_ty)) {
                self.f.instructions().local_get(acc).call(dec);
            }
            self.witness_fold_step(fold_body, acc, acc_ty);
        } else {
            let mut i = self.f.instructions();
            i.local_get(acc).local_get(item);
            if acc_ty == INT { i.i64_add(); } else { i.f64_add(); }
        }
        self.f.instructions().local_set(acc);
        self.release_fused_owners(&owners);
        self.witness_fused_close();
        self.f.instructions().end();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use almide_types::types::Ty;

    fn e(kind: IrExprKind) -> IrExpr {
        IrExpr { kind, ty: Ty::Int, span: None, def_id: None }
    }
    fn var(n: u32) -> IrExpr {
        e(IrExprKind::Var { id: almide_ir::VarId(n) })
    }
    fn module_call(module: &str, func: &str) -> IrExpr {
        e(IrExprKind::Call {
            target: CallTarget::Module {
                module: almide_base::intern::sym(module),
                func: almide_base::intern::sym(func),
                def_id: None,
            },
            args: vec![var(0)],
            type_args: vec![],
        })
    }

    #[test]
    fn a_user_module_call_is_not_a_pure_stage() {
        assert!(!judge_stage(&module_call("util", "say")).pure);
        assert!(judge_stage(&module_call("int", "abs")).pure);
        assert!(!judge_stage(&module_call("fs", "read_text")).pure);
    }

    #[test]
    fn a_trapping_stage_is_partial_and_two_of_them_do_not_fuse() {
        let div = e(IrExprKind::BinOp { op: almide_ir::BinOp::DivInt, left: Box::new(var(0)), right: Box::new(var(1)) });
        let idx = e(IrExprKind::IndexAccess { object: Box::new(var(2)), index: Box::new(var(0)) });
        let (a, b) = (judge_stage(&div), judge_stage(&idx));
        assert!(a.pure && !a.total && b.pure && !b.total);
        assert!(!almide_ir::fusion::stages_mergeable(&[a, b]));
        let add = e(IrExprKind::BinOp { op: almide_ir::BinOp::AddInt, left: Box::new(var(0)), right: Box::new(var(1)) });
        assert!(almide_ir::fusion::stages_mergeable(&[judge_stage(&add), a]));
    }
}
