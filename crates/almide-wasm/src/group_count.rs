use almide_ir::{CallTarget, IrExpr, IrExprKind};
use wasm_encoder::{BlockType, MemArg};

use crate::collections::entry_layout;
use crate::emitter::Emitter;
use crate::work::Helper;
use crate::*;

fn group_count_parts<'e>(m: &'e IrExpr, count: &IrExpr) -> Option<(&'e IrExpr, &'e IrExpr)> {
    let IrExprKind::Lambda { params, body, .. } = &count.kind else { return None };
    let [(param, _)] = params.as_slice() else { return None };
    let IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. } = &body.kind else { return None };
    if module.as_str() != "list" || func.as_str() != "len" { return None; }
    let [arg] = args.as_slice() else { return None };
    if !matches!(arg.kind, IrExprKind::Var { id } if id == *param) { return None; }
    let IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. } = &m.kind else { return None };
    if module.as_str() != "list" || func.as_str() != "group_by" { return None; }
    let [xs, key] = args.as_slice() else { return None };
    let IrExprKind::Lambda { params, .. } = &key.kind else { return None };
    (params.len() == 1).then_some((xs, key))
}

fn mapped_identity_source<'e>(xs: &'e IrExpr, key: &IrExpr) -> Option<(&'e IrExpr, &'e IrExpr)> {
    let IrExprKind::Lambda { params, body, .. } = &key.kind else { return None };
    let [(param, _)] = params.as_slice() else { return None };
    if !matches!(body.kind, IrExprKind::Var { id } if id == *param) { return None; }
    let IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. } = &xs.kind else { return None };
    if module.as_str() != "list" || func.as_str() != "map" { return None; }
    let [source, callback] = args.as_slice() else { return None };
    let IrExprKind::Lambda { params, .. } = &callback.kind else { return None };
    (params.len() == 1).then_some((source, callback))
}

impl Emitter<'_> {
    pub(crate) fn lower_group_count(&mut self, m: &IrExpr, count: &IrExpr) -> ArmResult {
        let Some((xs, key)) = group_count_parts(m, count) else { return Ok(None) };
        let streamed = mapped_identity_source(xs, key);
        let (source, callback) = streamed.unwrap_or((xs, key));
        let (params, body) = self.hof_lambda(callback, 1)?;
        let kt = self.infer(body)?;
        if !matches!(kt, SliceTy::Scalar(_)) { return Ok(None); }
        self.witness_inline_arg(m);
        self.witness_inline_arg(count);
        if streamed.is_some() {
            self.witness_inline_arg(xs);
            self.witness_inline_arg(key);
        }
        let src = self.loop_src_open(source, body)?;
        let scan = self.keyed_find(kt)?;
        let append = self.keyed_append(kt);
        let reserve = self.work.helper(Helper::MapReserve);
        let (koff, voff, esz) = entry_layout(kt, INT);
        let value_slot = MemArg { offset: u64::from(voff), align: 2, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None };
        let hm = self.hold_i32()?;
        let he = self.hold_i32()?;
        let ho = self.hold_i32()?;
        let hkey = self.hold_for(kt)?;
        {
            let mut i = self.f.instructions();
            i.i32_const(0).call(F_ALLOC).local_set(hm);
            i.block(BlockType::Empty).loop_(BlockType::Empty);
        }
        self.loop_src_exit(src);
        self.loop_src_load(src);
        self.f.instructions().local_set(params[0]);
        self.witness_callback_open(callback, None);
        self.lower(body, Some(kt))?;
        let owned = self.rc_owned_result(body);
        self.witness_member_step(body, kt, owned);
        {
            let mut i = self.f.instructions();
            i.local_set(hkey);
            i.local_get(hm).i32_const(esz as i32).i32_const(koff as i32).local_get(hkey);
            i.call(scan).local_tee(he).if_(BlockType::Empty);
        }
        if owned { self.emit_release_hold(hkey, kt); }
        {
            let mut i = self.f.instructions();
            i.local_get(he).local_get(he).i64_load(value_slot);
            i.i64_const(1).i64_add().i64_store(value_slot);
            i.else_();
            i.local_get(hm).local_set(ho);
            i.local_get(hm).i32_const(esz as i32).call(reserve).local_set(hm);
            i.local_get(hm).i32_const(almide_layout::PAYLOAD as i32).i32_add();
            i.local_get(hm).i32_load(len_memarg()).i32_add().local_set(he);
            i.local_get(he).i32_const(koff as i32).i32_add().local_get(hkey);
        }
        if !owned { self.share_handle_top(kt); }
        self.store_ty_slot_at(kt);
        {
            let mut i = self.f.instructions();
            i.local_get(he).i64_const(1).i64_store(value_slot);
            i.local_get(hm);
            i.local_get(hm).i32_load(len_memarg()).i32_const(esz as i32).i32_add();
            i.i32_store(len_memarg());
            if let Some(append) = append {
                i.local_get(ho).local_get(hm).i32_const(esz as i32).i32_const(koff as i32).call(append).drop();
            }
            i.end();
        }
        self.loop_src_step(src);
        self.f.instructions().local_get(hm);
        self.release_for(kt);
        for _ in 0..3 { self.release_i32(); }
        self.loop_src_close(src);
        Ok(Some(Lowered::owned(SliceTy::Map(self.types.intern(kt), self.types.intern(INT)))))
    }
}
