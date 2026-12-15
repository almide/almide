impl LowerCtx {
    pub(crate) fn drop_op_for(&self, v: ValueId) -> Op {
        if let Some(op) = self.variant_drop_route(v) {
            return op;
        }
        if let Some(op) = self.set_drop_route(v) {
            return op;
        }
        if self.closure_values.contains(&v) {
            return Op::DropVariant { v, ty: "closure".to_string() };
        }
        Op::Drop { v }
    }

    fn variant_drop_route(&self, v: ValueId) -> Option<Op> {
        let ty = self.value_drops.get(&v).and_then(|d| d.named_route.as_ref())?;
            if ty == "list_int_str" {
                return Some(Op::DropListIntStr { v });
            }
            if ty == "list_str_int" {
                return Some(Op::DropListStrInt { v });
            }
            if let Some(drop_fn) = ty.strip_prefix("optrec:") {
                return Some(Op::DropWrapperRec {
                    v,
                    drop_fn: drop_fn.to_string(),
                    is_result: false,
                    err_rec: false,
                });
            }
            if let Some(drop_fn) = ty.strip_prefix("resrec:") {
                return Some(Op::DropWrapperRec {
                    v,
                    drop_fn: drop_fn.to_string(),
                    is_result: true,
                    err_rec: false,
                });
            }
            if let Some(drop_fn) = ty.strip_prefix("reserr:") {
                return Some(Op::DropWrapperRec {
                    v,
                    drop_fn: drop_fn.to_string(),
                    is_result: true,
                    err_rec: true,
                });
            }
        Some(Op::DropVariant { v, ty: ty.clone() })
    }

    fn set_drop_route(&self, v: ValueId) -> Option<Op> {
        let routes: [(bool, fn(ValueId) -> Op); 12] = [
            (self.value_drops.get(&v).is_some_and(|d| d.value_result_list), |v| Op::DropResultListValue { v }),
            (self.value_drops.get(&v).is_some_and(|d| d.value_result), |v| Op::DropResultValue { v }),
            (self.value_drops.get(&v).is_some_and(|d| d.str_int_result), |v| Op::DropResultStrInt { v }),
            (self.value_drops.get(&v).is_some_and(|d| d.value_int_result), |v| Op::DropResultValueInt { v }),
            (self.value_drops.get(&v).is_some_and(|d| d.list_value_int_result), |v| Op::DropResultListValueInt { v }),
            (self.value_drops.get(&v).is_some_and(|d| d.list_str_int_result), |v| Op::DropResultListStrInt { v }),
            (self.value_drops.get(&v).is_some_and(|d| d.list_str_result), |v| Op::DropResultListStr { v }),
            (self.value_elem_lists.contains(&v), |v| Op::DropListValue { v }),
            (self.str_value_elem_lists.contains(&v), |v| Op::DropListStrValue { v }),
            (self.value_drops.get(&v).is_some_and(|d| d.str_str_elems), |v| Op::DropListStrStr { v }),
            (self.value_drops.get(&v).is_some_and(|d| d.list_list_str), |v| Op::DropListListStr { v }),
            (
                self.value_drops.get(&v).is_some_and(|d| d.flat_elems) || self.record_masks.contains_key(&v),
                |v| Op::DropListStr { v },
            ),
        ];
        let (_, make) = routes.into_iter().find(|(hit, _)| *hit)?;
        Some(make(v))
    }

    pub(crate) fn emit_scope_end_drops(&mut self) {
        let drops: Vec<Op> =
            self.live_heap_handles.iter().rev().map(|v| self.drop_op_for(*v)).collect();
        self.ops.extend(drops);
    }
}
