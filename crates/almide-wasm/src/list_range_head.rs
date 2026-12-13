use almide_ir::visit::{walk_expr, walk_stmt, IrVisitor};
use almide_ir::{CallTarget, IrExpr, IrExprKind, IrStmt, IrStmtKind};

use crate::emitter::Emitter;
use crate::*;

#[derive(Clone, Copy)]
pub(crate) enum LoopSrc {
    Block { elem: SliceTy, base: u32, count: u32, idx: u32, kept: Option<SliceTy> },
    Count { cur: u32, end: u32 },
    Bytes { base: u32, count: u32, idx: u32, kept: Option<SliceTy> },
}

impl LoopSrc {
    pub(crate) fn elem(self) -> SliceTy {
        match self {
            LoopSrc::Block { elem, .. } => elem,
            LoopSrc::Count { .. } | LoopSrc::Bytes { .. } => INT,
        }
    }
}

pub(crate) fn range_head(xs: &IrExpr) -> Option<(&IrExpr, &IrExpr)> {
    if let IrExprKind::Range { start, end, inclusive: false } = &xs.kind {
        return Some((start, end));
    }
    let IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. } = &xs.kind else {
        return None;
    };
    match args.as_slice() {
        [a, b] if module.as_str() == "list" && func.as_str() == "range" => Some((a, b)),
        _ => None,
    }
}

pub(crate) fn runs_no_code(e: &IrExpr) -> bool {
    struct Scan(bool);
    impl IrVisitor for Scan {
        fn visit_expr(&mut self, e: &IrExpr) {
            if matches!(e.kind, IrExprKind::Call { .. } | IrExprKind::RuntimeCall { .. } | IrExprKind::Fan { .. }) {
                self.0 = false;
            }
            if self.0 {
                walk_expr(self, e);
            }
        }
        fn visit_stmt(&mut self, s: &IrStmt) {
            if matches!(
                s.kind,
                IrStmtKind::Assign { .. }
                    | IrStmtKind::IndexAssign { .. }
                    | IrStmtKind::FieldAssign { .. }
                    | IrStmtKind::MapInsert { .. }
            ) {
                self.0 = false;
            }
            if self.0 {
                walk_stmt(self, s);
            }
        }
    }
    let mut s = Scan(true);
    s.visit_expr(e);
    s.0
}

impl Emitter<'_> {
    pub(crate) fn lower_fold_source(&mut self, xs: &IrExpr, init: &IrExpr) -> Result<(SliceTy, bool), EmitError> {
        if runs_no_code(init) {
            return Ok((self.lower_arg(xs, None, ArgMode::Borrow)?, false));
        }
        self.witness_inline_arg(xs);
        let got = self.lower(xs, None)?;
        if !self.rc_droppable(got) {
            return Ok((got, false));
        }
        if !self.rc_owned_result(crate::rc_ownership::rc_tail(xs)) {
            self.rc_inc_top();
        }
        self.witness_shared_released(xs, got);
        Ok((got, true))
    }

    pub(crate) fn release_fold_source(&mut self, local: u32, kept: Option<SliceTy>) {
        if let Some(t) = kept {
            let dec = self.dec_fn_of(t);
            self.f.instructions().local_get(local).call(dec);
        }
    }

    pub(crate) fn loop_src_open(&mut self, xs: &IrExpr, init: &IrExpr) -> Result<LoopSrc, EmitError> {
        let Some((a, b)) = range_head(xs) else {
            return self.loop_src_open_block(xs, init);
        };
        self.witness_inline_arg(xs);
        self.lower(a, Some(INT))?;
        let cur = self.hold_i64()?;
        self.f.instructions().local_set(cur);
        self.lower(b, Some(INT))?;
        let end = self.hold_i64()?;
        self.f.instructions().local_set(end);
        Ok(LoopSrc::Count { cur, end })
    }

    pub(crate) fn loop_src_open_block(&mut self, xs: &IrExpr, init: &IrExpr) -> Result<LoopSrc, EmitError> {
        let (got, keep) = self.lower_fold_source(xs, init)?;
        let (elem, base, count, idx) = self.hof_loop_header(got)?;
        Ok(LoopSrc::Block { elem, base, count, idx, kept: keep.then_some(got) })
    }

    pub(crate) fn loop_src_open_bytes(&mut self, block: &IrExpr, init: &IrExpr) -> Result<LoopSrc, EmitError> {
        let (got, keep) = self.lower_fold_source(block, init)?;
        if got != STR && got != crate::bytes::BYTES {
            return unsup(&format!("byte-walk-of:{got:?}"));
        }
        let base = self.hold_i32()?;
        let count = self.hold_i32()?;
        let idx = self.hold_i32()?;
        self.f
            .instructions()
            .local_tee(base)
            .i32_load(len_memarg())
            .local_set(count)
            .i32_const(0)
            .local_set(idx);
        Ok(LoopSrc::Bytes { base, count, idx, kept: keep.then_some(got) })
    }

    pub(crate) fn loop_src_exit(&mut self, s: LoopSrc) {
        match s {
            LoopSrc::Block { count, idx, .. } | LoopSrc::Bytes { count, idx, .. } => {
                self.f.instructions().local_get(idx).local_get(count).i32_ge_u().br_if(1);
            }
            LoopSrc::Count { cur, end } => {
                self.f.instructions().local_get(cur).local_get(end).i64_ge_s().br_if(1);
            }
        }
    }

    pub(crate) fn loop_src_load(&mut self, s: LoopSrc) {
        match s {
            LoopSrc::Block { elem, base, idx, .. } => {
                self.f
                    .instructions()
                    .local_get(base)
                    .local_get(idx)
                    .i32_const(elem.slot_size() as i32)
                    .i32_mul()
                    .i32_add();
                self.load_ty_slot(elem, 0);
            }
            LoopSrc::Count { cur, .. } => {
                self.f.instructions().local_get(cur);
            }
            LoopSrc::Bytes { base, idx, .. } => {
                crate::bytes::emit_widened_byte(&mut self.f.instructions(), base, idx);
            }
        }
    }

    pub(crate) fn loop_src_step(&mut self, s: LoopSrc) {
        match s {
            LoopSrc::Block { idx, .. } | LoopSrc::Bytes { idx, .. } => self.hof_step(idx),
            LoopSrc::Count { cur, .. } => {
                self.f.instructions().local_get(cur).i64_const(1).i64_add().local_set(cur).br(0).end().end();
            }
        }
    }

    pub(crate) fn loop_src_close(&mut self, s: LoopSrc) {
        match s {
            LoopSrc::Block { base, kept, .. } | LoopSrc::Bytes { base, kept, .. } => {
                self.release_fold_source(base, kept);
                self.release_i32();
                self.release_i32();
                self.release_i32();
            }
            LoopSrc::Count { .. } => {
                self.release_i64();
                self.release_i64();
            }
        }
    }
}
