impl LowerCtx {
    fn store_defunc_iteration(
        &mut self,
        func: &str,
        st: &DefuncLoopSt,
        body_v: ValueId,
    ) -> Option<()> {
        use crate::PrimKind;
        match func {
            "map" => {
                let rh = st.result_h.expect("result_h is Some here: the \"map\" arm is only reached when func == \"map\", which seeds result_h in setup");
                let rbase = self.load_addr(rh, 12);
                let raddr = self.fresh_value();
                self.ops.push(Op::IntBinOp { dst: raddr, op: IntOp::Add, a: rbase, b: st.i8_v });
                if st.has_result_elem {
                    let eh = self.fresh_value();
                    self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(eh), args: vec![body_v] });
                    self.ops.push(Op::Prim { kind: PrimKind::Store { width: 8 }, dst: None, args: vec![raddr, eh] });
                } else {
                    self.ops.push(Op::Prim { kind: PrimKind::Store { width: 8 }, dst: None, args: vec![raddr, body_v] });
                }
                Some(())
            }
            "filter" => {
                let rh = st.result_h.expect("result_h is Some here: the \"filter\" arm is only reached when func == \"filter\", which seeds result_h in setup");
                let cur = st.cursor.expect("cursor is Some here: the \"filter\" arm is only reached when func == \"filter\", which seeds cursor in setup");
                self.ops.push(Op::IfThen { cond: body_v, dst: None });
                let c8 = self.fresh_value();
                self.ops.push(Op::IntBinOp { dst: c8, op: IntOp::Mul, a: cur, b: st.eight });
                let rbase = self.load_addr(rh, 12);
                let raddr = self.fresh_value();
                self.ops.push(Op::IntBinOp { dst: raddr, op: IntOp::Add, a: rbase, b: c8 });
                let stored = if st.has_result_elem {
                    let cloned = self.fresh_value();
                    self.ops.push(Op::Dup { dst: cloned, src: st.elem });
                    self.ops.push(Op::Consume { v: cloned });
                    let eh = self.fresh_value();
                    self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(eh), args: vec![cloned] });
                    eh
                } else {
                    st.elem
                };
                self.ops.push(Op::Prim { kind: PrimKind::Store { width: 8 }, dst: None, args: vec![raddr, stored] });
                let cnext = self.fresh_value();
                self.ops.push(Op::IntBinOp { dst: cnext, op: IntOp::Add, a: cur, b: st.one_v });
                self.ops.push(Op::SetLocal { local: cur, src: cnext });
                self.ops.push(Op::Else { val: None });
                self.ops.push(Op::EndIf { val: None });
                Some(())
            }
            "fold" => {
                if st.heap_fold_acc {
                    let drop_op = self.drop_op_for(st.acc_local.expect("acc_local is Some here: func == \"fold\" is the only path that reaches this branch"));
                    self.ops.push(drop_op);
                }
                self.ops.push(Op::SetLocal { local: st.acc_local.expect("acc_local is Some here: func == \"fold\" is the only path that reaches this branch"), src: body_v });
                Some(())
            }
            _ => None,
        }
    }

    fn finish_defunc_hof(&mut self, func: &str, st: &DefuncLoopSt) -> Option<ValueId> {
        use crate::PrimKind;
        match func {
            "fold" => Some(st.acc_local.expect("acc_local is Some here: this arm only runs when func == \"fold\"")),
            "map" => Some(st.result_list.expect("result_list is Some here: this arm only runs when func == \"map\"")),
            "filter" => {
                let rh = st.result_h.expect("result_h is Some here: the \"filter\" arm is only reached when func == \"filter\", which seeds result_h in setup");
                let cur = st.cursor.expect("cursor is Some here: the \"filter\" arm is only reached when func == \"filter\", which seeds cursor in setup");
                let four = self.fresh_value();
                self.ops.push(Op::ConstInt { dst: four, value: 4 });
                let lenaddr = self.fresh_value();
                self.ops.push(Op::IntBinOp { dst: lenaddr, op: IntOp::Add, a: rh, b: four });
                self.ops.push(Op::Prim { kind: PrimKind::Store { width: 4 }, dst: None, args: vec![lenaddr, cur] });
                Some(st.result_list.expect("result_list is Some here: this arm only runs when func == \"filter\", which shares result_list with map"))
            }
            _ => None,
        }
    }
}
