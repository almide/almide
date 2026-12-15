impl LowerCtx {
    fn materialize_closure_block(
        &mut self,
        name: String,
        layout: &CaptureLayout,
        cap_vals: Vec<ValueId>,
    ) -> ValueId {
        if layout.handle_slots() == 0 {
            let fr = self.fresh_value();
            self.ops.push(Op::FuncRef { dst: fr, name });
            let hdr = self.fresh_value();
            self.ops.push(Op::ConstInt { dst: hdr, value: 0 });
            let mut elems: Vec<ValueId> = Vec::with_capacity(2 + cap_vals.len());
            elems.push(fr);
            elems.push(hdr);
            elems.extend(cap_vals.iter().copied());
            let blk = self.fresh_value();
            self.ops.push(Op::ListLit { dst: blk, elems });
            self.live_heap_handles.push(blk);
            self.closure_values.insert(blk);
            return blk;
        }
        let mut cap_vals = cap_vals;
        let mut rich_wrappers: std::collections::HashSet<ValueId> = std::collections::HashSet::new();
        for (i, (cap_var, cap_ty)) in layout.captures.iter().enumerate() {
            if !layout.is_rich(i) {
                continue;
            }
            let tag_name = if self.cell_of.contains_key(cap_var) {
                self.map_named_value_drop(cap_ty)
                    .map(|n| format!("cell:{n}"))
                    .expect("Routed cell admitted only via map_named_value_drop")
            } else {
                self.rich_capture_elem_name(cap_ty)
                    .or_else(|| self.record_capture_name(cap_ty).or_else(|| self.variant_capture_name(cap_ty)).map(|n| format!("one:{n}")))
                    .expect("rich class admitted only via rich_capture_elem_name / record_capture_name / variant_capture_name")
            };
            let tag_val = crate::lower::rich_env_tag(&tag_name);
            let two = self.fresh_value();
            self.ops.push(Op::ConstInt { dst: two, value: 2 });
            let w = self.fresh_value();
            self.ops.push(Op::Alloc {
                dst: w,
                repr: crate::Repr::Ptr { layout: crate::PLACEHOLDER_LAYOUT },
                init: Init::DynList { len: two },
            });
            if self.cell_of.contains_key(cap_var) {
                self.aggregate_blocks.insert(w, crate::lambda_sigs::cell_wrapper_key(cap_ty));
            } else {
                self.aggregate_blocks.insert(w, crate::render_native_rec::block_key(&Ty::Tuple(vec![Ty::Int, cap_ty.clone()].into())));
            }
            let wh = self.fresh_value();
            self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(wh), args: vec![w] });
            let tv = self.fresh_value();
            self.ops.push(Op::ConstInt { dst: tv, value: tag_val });
            let o12 = self.fresh_value();
            self.ops.push(Op::ConstInt { dst: o12, value: 12 });
            let s0 = self.fresh_value();
            self.ops.push(Op::IntBinOp { dst: s0, op: IntOp::Add, a: wh, b: o12 });
            self.ops.push(Op::Prim { kind: PrimKind::Store { width: 8 }, dst: None, args: vec![s0, tv] });
            let owned = self.fresh_value();
            self.ops.push(Op::Dup { dst: owned, src: cap_vals[i] });
            let lh = self.fresh_value();
            self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(lh), args: vec![owned] });
            let o20 = self.fresh_value();
            self.ops.push(Op::ConstInt { dst: o20, value: 20 });
            let s1 = self.fresh_value();
            self.ops.push(Op::IntBinOp { dst: s1, op: IntOp::Add, a: wh, b: o20 });
            self.ops.push(Op::Prim { kind: PrimKind::Store { width: 8 }, dst: None, args: vec![s1, lh] });
            self.ops.push(Op::Consume { v: owned });
            self.live_heap_handles.retain(|x| *x != owned);
            cap_vals[i] = w;
            rich_wrappers.insert(w);
        }
        let len_c = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: len_c, value: (2 + cap_vals.len()) as i64 });
        let blk = self.fresh_value();
        self.ops.push(Op::Alloc {
            dst: blk,
            repr: crate::Repr::Ptr { layout: crate::PLACEHOLDER_LAYOUT },
            init: Init::DynList { len: len_c },
        });
        let fr = self.fresh_value();
        self.ops.push(Op::FuncRef { dst: fr, name });
        let hdr = self.fresh_value();
        self.ops.push(Op::ConstInt {
            dst: hdr,
            value: (layout.n_heap as i64)
                | ((layout.n_nested_heap as i64) << 16)
                | ((layout.n_closure as i64) << 32)
                | ((layout.n_cellmap as i64) << 48)
                | ((layout.n_rich as i64) << 56),
        });
        let h = self.fresh_value();
        self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(h), args: vec![blk] });
        for (i, v) in [fr, hdr].into_iter().chain(cap_vals.iter().copied()).enumerate() {
            let off = self.fresh_value();
            self.ops.push(Op::ConstInt { dst: off, value: layout::slot_offset(i) as i64 });
            let addr = self.fresh_value();
            self.ops.push(Op::IntBinOp { dst: addr, op: IntOp::Add, a: h, b: off });
            let cap_index = i as i64 - 2;
            if cap_index >= 0 && (cap_index as usize) < layout.handle_slots() {
                let owned = if rich_wrappers.contains(&v) {
                    v
                } else {
                    let owned = self.fresh_value();
                    self.ops.push(Op::Dup { dst: owned, src: v });
                    owned
                };
                let handle = self.fresh_value();
                self.ops
                    .push(Op::Prim { kind: PrimKind::Handle, dst: Some(handle), args: vec![owned] });
                self.ops.push(Op::Prim {
                    kind: PrimKind::Store { width: 8 },
                    dst: None,
                    args: vec![addr, handle],
                });
                self.ops.push(Op::Consume { v: owned });
                self.live_heap_handles.retain(|x| *x != owned);
            } else {
                self.ops.push(Op::Prim {
                    kind: PrimKind::Store { width: 8 },
                    dst: None,
                    args: vec![addr, v],
                });
            }
        }
        self.live_heap_handles.push(blk);
        self.closure_values.insert(blk);
        blk
    }
}
