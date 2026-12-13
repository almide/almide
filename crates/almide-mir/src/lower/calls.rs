use super::*;
use crate::purity;
use crate::{CallArg, Init, Op, Repr, RtFn, ValueId};
use almide_ir::{
    CallTarget, IrExpr, IrExprKind, IrStringPart,
};
use almide_lang::types::Ty;

include!("calls_subst.rs");

impl LowerCtx {
    fn try_lower_value_call_special(
        &mut self,
        module: &str,
        func: &str,
        args: &[IrExpr],
        result_ty: &Ty,
    ) -> Result<Option<ValueId>, LowerError> {
        if module == "prim" {
            return self
                .lower_prim_call(func, args)?
                .ok_or_else(|| LowerError::Unsupported(format!("prim.{func} yields no value here")))
                .map(Some);
        }
        if crate::lower::is_identity_int_widening(module, func, args) {
            return self
                .lower_scalar_value(&args[0])
                .ok_or_else(|| {
                    LowerError::shaped(
                        args[0].span,
                        WallShape::CallArgument,
                        "identity int-widening operand outside the scalar subset not in this brick",
                    )
                })
                .map(Some);
        }
        if crate::lower::is_float_from_int_prim(module, func, args) {
            let v = self.lower_scalar_value(&args[0]).ok_or_else(|| {
                LowerError::shaped(
                    args[0].span,
                    WallShape::CallArgument,
                    "float.__from_int operand outside the scalar subset not in this brick",
                )
            })?;
            let dst = self.fresh_value();
            self.ops.push(Op::Prim {
                kind: crate::PrimKind::F64FromInt,
                dst: Some(dst),
                args: vec![v],
            });
            return Ok(Some(dst));
        }
        if module == "value" && func == "null" && args.is_empty() {
            use crate::{IntOp, PrimKind};
            let len = self.fresh_value();
            self.ops.push(Op::ConstInt { dst: len, value: 1 });
            let dst = self.fresh_value();
            self.ops.push(Op::Alloc {
                dst,
                repr: crate::Repr::Ptr { layout: crate::PLACEHOLDER_LAYOUT },
                init: crate::Init::DynList { len },
            });
            let h = self.fresh_value();
            self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(h), args: vec![dst] });
            let off = self.fresh_value();
            self.ops.push(Op::ConstInt { dst: off, value: 4 });
            let addr = self.fresh_value();
            self.ops.push(Op::IntBinOp { dst: addr, op: IntOp::Add, a: h, b: off });
            let zero = self.fresh_value();
            self.ops.push(Op::ConstInt { dst: zero, value: 0 });
            self.ops.push(Op::Prim { kind: PrimKind::Store { width: 4 }, dst: None, args: vec![addr, zero] });
            self.aggregate_blocks.insert(dst, crate::render_native_rec::VALUE_KEY.to_string());
            return Ok(Some(dst));
        }
        if (module == "list" || module == "fan") && crate::lower::is_higher_order(args) {
            if let Some(dst) = self.try_lower_defunc_list_hof(func, args, result_ty) {
                return Ok(Some(dst));
            }
        }
        Ok(None)
    }

    pub(crate) fn lower_pure_module_value_call(
        &mut self,
        module: &str,
        func: &str,
        args: &[IrExpr],
        result_ty: &Ty,
    ) -> Result<ValueId, LowerError> {
        if let Some(dst) = self.try_lower_value_call_special(module, func, args, result_ty)? {
            return Ok(dst);
        }
        if module == "list" && func == "pop" {
            self.cow_inplace_receiver(module, func, args)?;
        }
        let arg_tys: Vec<Ty> = args.iter().map(|a| a.ty.clone()).collect();
        let ops_mark = self.ops.len();
        let lowered = self.lower_pure_module_call_args(module, func, args)?;
        if crate::lower::is_higher_order(args) && self.last_call_had_unlifted_closure {
            self.ops.truncate(ops_mark);
            return Err(LowerError::Unsupported(format!(
                "{module}.{func} with an unliftable/closure-list higher-order argument cannot execute \
                 faithfully in this brick (walled, not mis-valued)"
            )));
        }
        let dst = self.fresh_value();
        let repr = repr_of(result_ty)?;
        let name = if module == "string" && func == "slice" && args.len() == 2 {
            "string.slice2".to_string()
        } else if let Some(name) = crate::lower::registry_sig::declared_collection_route(module, func, &arg_tys, result_ty)
            .or_else(|| self.krec_call_name(module, func, &arg_tys, result_ty)) {
            name
        } else {
            list_heap_call_name(module, func, &arg_tys, result_ty, self.router_hints(&arg_tys, result_ty))
        };
        self.ops.push(Op::CallFn {
            dst: Some(dst),
            name,
            args: lowered,
            result: Some(repr),
        });
        if repr.is_heap() {
            self.aggregate_blocks.insert(dst, crate::render_native_rec::block_key(result_ty));
        }
        Ok(dst)
    }

    pub(crate) fn lower_pure_module_call_args(
        &mut self,
        module: &str,
        func: &str,
        args: &[IrExpr],
    ) -> Result<Vec<CallArg>, LowerError> {
        admit_module_call_purity(module, func, args)?;
        let mut dropped_closure = false;
        self.last_call_had_unlifted_closure = false;
        let mut out: Vec<CallArg> = Vec::with_capacity(args.len());
        for a in args {
            match &a.kind {
                IrExprKind::Lambda { params, body, .. } => match self.lift_lambda(params, body, &a.ty) {
                    Some(blk) => out.push(CallArg::Handle(blk)),
                    None => {
                        dropped_closure = true;
                        self.record_elided_calls(body);
                    }
                },
                IrExprKind::ClosureCreate { func_name, .. } => self.ops.push(Op::CallFn {
                    dst: None,
                    name: func_name.as_str().to_string(),
                    args: Vec::new(),
                    result: None,
                }),
                IrExprKind::FnRef { name } => self.ops.push(Op::CallFn {
                    dst: None,
                    name: name.as_str().to_string(),
                    args: Vec::new(),
                    result: None,
                }),
                IrExprKind::Var { id } if matches!(a.ty, Ty::Fn { .. }) => {
                    match self.value_for(*id) {
                        Ok(v) if self.closure_values.contains(&v) => out.push(CallArg::Handle(v)),
                        Ok(_) => {
                            return Err(LowerError::Unsupported(format!(
                                "Module call {module}.{func} with a function-value argument that never \
                                 became a closure block (its lambda was outside the liftable subset) \
                                 not in this brick"
                            )))
                        }
                        Err(_) => {
                            return Err(LowerError::Unsupported(format!(
                                "Module call {module}.{func} with an unresolved function-value argument not in this brick"
                            )))
                        }
                    }
                }
                _ if matches!(a.ty, Ty::Fn { .. }) => {
                    return Err(LowerError::Unsupported(format!(
                        "Module call {module}.{func} with an opaque function-value argument (capabilities unanalyzable) not in this brick"
                    )))
                }
                _ => out.extend(self.lower_call_args(std::slice::from_ref(a))?),
            }
        }
        self.last_call_had_unlifted_closure = dropped_closure;
        Ok(out)
    }

    pub(crate) fn lower_effect_module_call(
        &mut self,
        module: &str,
        func: &str,
        args: &[IrExpr],
        result_ty: &Ty,
    ) -> Result<(), LowerError> {
        if module == "prim" {
            self.lower_prim_call(func, args)?;
            return Ok(());
        }
        if module == "process" && func == "exit" && args.len() == 1 {
            let code = self.lower_scalar_value(&args[0]).ok_or_else(|| {
                LowerError::Unsupported(
                    "process.exit code outside the scalar value subset not in this brick".into(),
                )
            })?;
            self.ops.push(Op::Prim { kind: crate::PrimKind::ProcExit, dst: None, args: vec![code] });
            return Ok(());
        }
        if self.try_cell_bytes_mutation(module, func, args, result_ty)? { return Ok(()); }
        if is_inplace_mutator(module, func) {
            self.cow_inplace_receiver(module, func, args)?;
        }
        let arg_tys: Vec<Ty> = args.iter().map(|a| a.ty.clone()).collect();
        let lowered = self.lower_pure_module_call_args(module, func, args)?;
        let call_name =
            list_heap_call_name(module, func, &arg_tys, result_ty, self.router_hints(&arg_tys, result_ty));
        if is_heap_ty(result_ty) {
            let dst = self.fresh_value();
            let repr = repr_of(result_ty)?;
            self.ops.push(Op::CallFn {
                dst: Some(dst),
                name: call_name,
                args: lowered,
                result: Some(repr),
            });
            self.live_heap_handles.push(dst);
        } else {
            self.ops.push(Op::CallFn {
                dst: None,
                name: call_name,
                args: lowered,
                result: None,
            });
        }
        Ok(())
    }

    pub(crate) fn cow_mut_param_call_args(&mut self, name: &str, args: &[IrExpr]) {
        let positions = crate::lower::MUT_PARAM_FNS.with(|s| s.borrow().get(name).cloned());
        let Some(positions) = positions else { return };
        for (a, is_mut) in args.iter().zip(positions) {
            if !is_mut {
                continue;
            }
            if !(matches!(a.ty, Ty::Bytes) || Self::is_scalar_list_ty(&a.ty)) {
                continue;
            }
            let IrExprKind::Var { id } = &a.kind else { continue };
            if crate::lower::mutable_global_info(*id).is_some() {
                continue;
            }
            if let Ok(v) = self.value_for(*id) {
                if !self.param_values.contains(&v) {
                    self.ops.push(Op::MakeUnique { v });
                }
            }
        }
    }

    pub(crate) fn cow_inplace_receiver(
        &mut self,
        module: &str,
        func: &str,
        args: &[IrExpr],
    ) -> Result<(), LowerError> {
        match args.first().map(|a| &a.kind) {
            Some(IrExprKind::Var { id }) => {
                if let Some((index, gty)) = crate::lower::mutable_global_info(*id) {
                    return self.mutable_global_cow(module, func, *id, index, &gty);
                }
                if let Ok(v) = self.value_for(*id) {
                    if !self.param_values.contains(&v) {
                        self.ops.push(Op::MakeUnique { v });
                    }
                    return Ok(());
                }
                if self.globals.contains_key(id) {
                    return Err(LowerError::Unsupported(format!(
                        "in-place mutator {module}.{func} over the IMMUTABLE module-level \
                         `let` {id:?} — a module-level `let` has no storage slot (each \
                         reference is a fresh per-use copy), so the write would vanish. \
                         Declare the buffer `var` to give it one"
                    )));
                }
                let v = self.value_for(*id)?;
                if !self.param_values.contains(&v) {
                    self.ops.push(Op::MakeUnique { v });
                }
                Ok(())
            }
            Some(IrExprKind::Member { object, field }) => {
                self.two_level_field_cow(object, *field).ok_or_else(|| {
                    LowerError::Unsupported(format!(
                        "in-place mutator {module}.{func} over the record field `.{}` of a \
                         receiver that is not a local var bound to a materialized record \
                         with a resolvable layout — the two-level record+field COW (#794) \
                         has nothing to make unique",
                        field.as_str()
                    ))
                })
            }
            other => Err(LowerError::Unsupported(format!(
                "in-place mutator {module}.{func} over a {} receiver — a writable receiver \
                 is a local var, a borrowed param, a module-level `var`, or a record field. \
                 A temporary (a call result, a literal) has no owner to write back to",
                other.map(kind_name).unwrap_or("missing"),
            ))),
        }
    }

    fn mutable_global_cow(
        &mut self,
        module: &str,
        func: &str,
        var: almide_ir::VarId,
        index: u32,
        gty: &Ty,
    ) -> Result<(), LowerError> {
        use crate::PrimKind;
        if self.in_frame > 0 && self.unit_arm_depth == 0 && self.scalar_loop_depth == 0 {
            return Err(LowerError::Unsupported(format!(
                "in-place mutator {module}.{func} over mutable module-level var {var:?} \
                 inside a modeled (non-executable) frame — the global write is an effect \
                 the model would elide"
            )));
        }
        if !is_heap_ty(gty) {
            return Err(LowerError::Unsupported(format!(
                "in-place mutator {module}.{func} over the SCALAR module-level var \
                 {var:?} — its slot holds a value, not a block to write through"
            )));
        }
        let addr = self.fresh_value();
        self.ops
            .push(Op::ConstInt { dst: addr, value: crate::mg_slot_addr(index) as i64 });
        let buf = self.fresh_value();
        self.ops
            .push(Op::Prim { kind: PrimKind::LoadHandle, dst: Some(buf), args: vec![addr] });
        self.ops.push(Op::MakeUnique { v: buf });
        let addr2 = self.fresh_value();
        self.ops
            .push(Op::ConstInt { dst: addr2, value: crate::mg_slot_addr(index) as i64 });
        let handle = self.fresh_value();
        self.ops
            .push(Op::Prim { kind: PrimKind::Handle, dst: Some(handle), args: vec![buf] });
        self.ops.push(Op::Prim {
            kind: PrimKind::Store { width: 8 },
            dst: None,
            args: vec![addr2, handle],
        });
        self.pending_inplace_receiver = Some((var, buf));
        Ok(())
    }
}

include!("calls_cell_mutation.rs");
pub(crate) fn borrow_release_roots(body: &IrExpr) -> std::collections::HashSet<VarId> {
    use almide_ir::visit::{walk_expr, walk_stmt, IrVisitor};
    struct Scan(std::collections::HashSet<VarId>);
    impl IrVisitor for Scan {
        fn visit_stmt(&mut self, stmt: &IrStmt) {
            match &stmt.kind {
                IrStmtKind::Assign { var: v, .. }
                | IrStmtKind::IndexAssign { target: v, .. }
                | IrStmtKind::MapInsert { target: v, .. }
                | IrStmtKind::FieldAssign { target: v, .. }
                | IrStmtKind::ListSwap { target: v, .. }
                | IrStmtKind::ListReverse { target: v, .. }
                | IrStmtKind::ListRotateLeft { target: v, .. }
                | IrStmtKind::ListCopySlice { dst: v, .. } => {
                    self.0.insert(*v);
                }
                _ => {}
            }
            walk_stmt(self, stmt);
        }
        fn visit_expr(&mut self, e: &IrExpr) {
            if let IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. } = &e.kind {
                let (m, f) = (module.as_str(), func.as_str());
                let mutates = is_inplace_mutator(m, f)
                    || (m == "list" && matches!(f, "push" | "clear"))
                    || (m == "string" && f == "push")
                    || (m == "bytes" && f == "push");
                if mutates {
                    self.0.extend(args.first().and_then(place_root));
                }
            }
            walk_expr(self, e);
        }
    }
    let mut s = Scan(std::collections::HashSet::new());
    s.visit_expr(body);
    s.0
}

pub(crate) fn place_root(e: &IrExpr) -> Option<VarId> {
    match &e.kind {
        IrExprKind::Member { object, .. }
        | IrExprKind::TupleIndex { object, .. }
        | IrExprKind::IndexAccess { object, .. } => place_root(object),
        IrExprKind::Var { id } => Some(*id),
        _ => None,
    }
}

pub(crate) fn is_inplace_mutator(module: &str, func: &str) -> bool {
    let func = if module == "bytes" { func.strip_prefix("__").unwrap_or(func) } else { func };
    (module == "bytes"
        && (func.starts_with("set_")
            || func.starts_with("write_")
            || func.starts_with("append_")
            || matches!(func, "fill" | "clear" | "copy_within" | "copy_from")))
        || (module == "list" && func == "pop")
        || (module == "string" && func == "clear")
}

pub(crate) fn is_admitted_effectful_pure_module_call(module: &str, func: &str) -> bool {
    crate::host_ops::host_op(module, func).is_some()
}

fn admit_module_call_purity(module: &str, func: &str, args: &[IrExpr]) -> Result<(), LowerError> {
    let admitted_fan_map =
        module == "fan" && matches!(func, "map" | "any_map") && args.len() == 2;
    if purity::is_pure(module, func)
        || is_admitted_effectful_pure_module_call(module, func)
        || admitted_fan_map
    {
        return Ok(());
    }
    Err(LowerError::Unsupported(format!(
        "effectful/impure stdlib Module call {module}.{func} needs a declared capability not in this brick"
    )))
}

include!("calls_b.rs");
