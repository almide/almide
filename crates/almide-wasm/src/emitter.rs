use std::collections::{HashMap, HashSet};

use almide_ir::{IrExpr, IrExprKind, UnOp, VarId};
use wasm_encoder::{BlockType, Function, ValType};

use crate::*;
#[path = "diverge.rs"]
pub(crate) mod diverge;
use diverge::is_diverging_call;

#[path = "node_marks.rs"]
pub(crate) mod node_marks;

pub(crate) struct Emitter<'a> {
    pub(crate) pool: &'a mut Pool,
    pub(crate) locals: &'a HashMap<VarId, (u32, SliceTy)>,
    pub(crate) rc_param_ceiling: u32,
    pub(crate) tail_release_allowed: bool,
    pub(crate) rc_frame_params: Vec<u32>,
    pub(crate) tail_consumed: std::collections::BTreeSet<u32>,
    pub(crate) loop_back_releasable: std::collections::BTreeSet<u32>,
    pub(crate) loop_carried: std::collections::BTreeSet<u32>,
    pub(crate) loop_carried_raw: std::collections::BTreeSet<u32>,
    pub(crate) self_index: Option<u32>,
    pub(crate) rc_owned: std::collections::BTreeSet<u32>,
    pub(crate) owned_ty: std::collections::HashMap<u32, SliceTy>,
    pub(crate) owned_call_marks: node_marks::NodeMarks,
    pub(crate) if_sites: std::collections::HashMap<*const almide_ir::IrExpr, (u64, [Option<u64>; 2])>,
    pub(crate) room_proven: Option<(VarId, VarId, i64)>,
    pub(crate) room_held: Option<(VarId, VarId, i64)>,
    pub(crate) display_src: Option<u32>,
    pub(crate) borrowed_temps: Vec<(u32, SliceTy)>,
    pub(crate) region_site: Option<usize>,
    pub(crate) region_parked: Option<u32>,
    pub(crate) borrow_base: u32,
    pub(crate) borrow_pool: u32,
    pub(crate) exit_ledger: Vec<crate::exit_plan::ExitRecord>,
    pub(crate) arm_rests: crate::patterns::arm_rests::ArmRests,
    pub(crate) table: &'a FnTable,
    pub(crate) types: &'a TypeTable,
    pub(crate) calls: &'a mut HashSet<usize>,
    pub(crate) fn_ret: Option<SliceTy>,
    pub(crate) cursor_local: u32,
    pub(crate) tmp_i32_local: u32,
    pub(crate) scr_i32_local: u32,
    pub(crate) scr_i64_local: u32,
    pub(crate) in_main: bool,
    pub(crate) build_depth: u32,
    pub(crate) work: &'a FnWork,
    pub(crate) globals: &'a HashMap<crate::GVar, (u32, SliceTy)>,
    pub(crate) global_constants: &'a HashMap<crate::GVar, i64>,
    pub(crate) var_space: u32,
    pub(crate) deferred_ranges: &'a HashMap<VarId, (u32, u32, bool)>,
    pub(crate) metered: bool,
    pub(crate) cells: &'a std::collections::HashSet<VarId>,
    pub(crate) tomb_vars: &'a std::collections::HashSet<VarId>,
    pub(crate) raw_map_read: bool,
    pub(crate) tomb_tail: std::collections::HashSet<usize>,
    pub(crate) moves: crate::writeback_move::BlockMoves,
    /// The locals the call emitted last moved its arguments out of, left
    /// NULL (`empty_moved_in`).
    pub(crate) nulled_by_call: Vec<u32>,
    /// Locals known to hold NULL as the statement being lowered starts: the
    /// previous statement was a call that moved them in. An assignment to one
    /// has no old occupant to release.
    pub(crate) known_empty: std::collections::HashSet<u32>,
    /// Vars the function binds in exactly one place and never assigns.
    pub(crate) once_bound: std::collections::HashSet<VarId>,
    /// The temp the statement being lowered binds without releasing an old
    /// occupant: bound once, and moved out and emptied by the next statement
    /// every time, so its slot is NULL whenever the bind runs.
    pub(crate) bind_into_null: Option<VarId>,
    /// Temps bound that way whose next statement has not emptied them yet.
    pub(crate) owed_empty: Vec<VarId>,
    /// The locals of temps bound that way: NULL at every exit, since the
    /// statement after the bind empties them before anything can leave.
    pub(crate) null_temps: std::collections::HashSet<u32>,
    pub(crate) region_repair: Option<(u32, u32)>,
    pub(crate) loop_ctl: Option<(u32, u32)>,
    pub(crate) hoisted_counts: HashMap<VarId, u32>,
    pub(crate) room_limits: HashMap<(VarId, u8), u32>,
    pub(crate) cow_flags: HashMap<VarId, u32>,
    pub(crate) cow_prejudged: HashSet<VarId>,
    pub(crate) judged_global: Option<VarId>,
    pub(crate) bounds_facts: Option<Vec<(VarId, VarId, i64)>>,
    pub(crate) payload_ptrs: HashMap<VarId, u32>,
    pub(crate) int_ranges: HashMap<VarId, crate::int_range::Range>,
    pub(crate) len_floors: HashMap<VarId, i64>,
    /// A span cut by `bytes.__cut(base, at, n)` and bound to a variable
    /// (#5509): the variable holds `at`, and n bytes of `base` from it were
    /// there when it was bound. Kept while nothing may change base's length.
    pub(crate) cut_facts: HashMap<VarId, (VarId, i64)>,
    pub(crate) loop_entry_ranges: Option<(usize, HashMap<VarId, crate::int_range::Range>)>,
    pub(crate) in_tail: bool,
    pub(crate) try_see_through: bool,
    pub(crate) witness: Option<crate::witness::WitnessRecorder>,
    pub(crate) branch_depth: u32,
    pub(crate) cur_module: Option<&'a str>,
    pub(crate) hold_i32_base: u32,
    pub(crate) hold_i32_depth: u32,
    pub(crate) hold_i64_base: u32,
    pub(crate) hold_i64_depth: u32,
    pub(crate) hold_f64_base: u32,
    pub(crate) hold_f64_depth: u32,
    pub(crate) scr_f64_local: u32,
    pub(crate) key_eq: bool,
    pub(crate) f: &'a mut Function,
}

pub(crate) const HOLD_I32_POOL: u32 = 24;
pub(crate) const HOLD_I64_POOL: u32 = 16;
pub(crate) const HOLD_F64_POOL: u32 = 8;
pub(crate) const BORROW_POOL: u32 = 8;

impl Emitter<'_> {
    pub(crate) fn hold_i32(&mut self) -> Result<u32, EmitError> {
        if self.hold_i32_depth >= HOLD_I32_POOL {
            return unsup("hold-depth-i32");
        }
        let idx = self.hold_i32_base + self.hold_i32_depth;
        self.hold_i32_depth += 1;
        Ok(idx)
    }

    pub(crate) fn release_i32(&mut self) {
        self.hold_i32_depth -= 1;
    }

    pub(crate) fn hold_i64(&mut self) -> Result<u32, EmitError> {
        if self.hold_i64_depth >= HOLD_I64_POOL {
            return unsup("hold-depth-i64");
        }
        let idx = self.hold_i64_base + self.hold_i64_depth;
        self.hold_i64_depth += 1;
        Ok(idx)
    }

    pub(crate) fn release_i64(&mut self) {
        self.hold_i64_depth -= 1;
    }

    pub(crate) fn hold_f64(&mut self) -> Result<u32, EmitError> {
        if self.hold_f64_depth >= HOLD_F64_POOL {
            return unsup("hold-depth-f64");
        }
        let idx = self.hold_f64_base + self.hold_f64_depth;
        self.hold_f64_depth += 1;
        Ok(idx)
    }

    pub(crate) fn release_f64(&mut self) {
        self.hold_f64_depth -= 1;
    }

    fn lower_index_access(
        &mut self,
        object: &IrExpr,
        index: &IrExpr,
    ) -> Result<SliceTy, EmitError> {
        let list_var = match &object.kind {
            almide_ir::IrExprKind::Var { id } => Some(*id),
            _ => None,
        };
        let hoisted = list_var.and_then(|id| self.hoisted_count_of(id));
        let known = list_var.is_some_and(|id| self.bounds_known(id, index));
        let elem = match self.lower(object, None)? {
            SliceTy::List(h) => self.types.el(h),
            crate::bytes::BYTES => return self.lower_bytes_index(index, hoisted),
            other => return Err(EmitError::Unsupported(format!("index-of:{other:?}"))),
        };
        let stride = elem.slot_size();
        let hold = self.hold_i32()?;
        self.f.instructions().local_set(hold);
        self.lower(index, Some(INT))?;
        let idx = self.hold_i64()?;
        let site = self.bounds_site(list_var, index);
        if known {
            self.f.instructions().local_set(idx);
        } else {
            self.f.instructions().local_tee(idx);
            self.emit_read_bounds_check(hold, hoisted, stride, site);
        }
        if let Some(id) = list_var {
            self.bounds_note(id, index, !known);
        }
        let off = self.emit_elem_addr(list_var, hold, idx, index, i64::from(stride))?;
        self.load_slot_off(elem, off);
        crate::witness::bounds::access(site, false, self.f);
        self.release_i64();
        self.release_i32();
        Ok(elem)
    }

    fn emit_read_bounds_check(&mut self, hold: u32, hoisted: Option<u32>, stride: u32, site: Option<crate::witness::bounds::Site>) {
        let msg = self.pool.intern("index out of bounds");
        {
            let mut i = self.f.instructions();
            match hoisted {
                Some(count) => { i.local_get(count); }
                None => {
                    i.local_get(hold).i32_load(len_memarg()).i32_const(stride as i32).i32_div_u();
                    i.i64_extend_i32_u();
                }
            }
            i.i64_ge_u();
            i.if_(BlockType::Empty);
        }
        let then_at = self.arm_anchor_here();
        self.f.instructions().i32_const(msg as i32);
        crate::witness::bounds::check(site, self.f);
        self.witness_branch_open();
        self.witness_branch_arm();
        self.witness_branch_anchor(then_at);
        self.abort_frame();
        let through_at = self.arm_anchor();
        self.witness_branch_arm();
        self.witness_branch_anchor(through_at);
        self.witness_branch_close();
        self.f.instructions().end();
        self.arm_anchor_bind(through_at);
    }

    pub(crate) fn emit_error_frame_abort(&mut self) {
        let prefix = self.pool.intern("Error: ");
        let hm = self.tmp_i32_local;
        self.f.instructions().local_set(hm);
        self.f.instructions().i32_const(prefix as i32).local_get(hm).call(F_CONCAT);
        self.f
            .instructions()
            .call(F_EPRINTLN_BLOCK)
            .i32_const(1)
            .call(F_EXIT_IMPORT)
            .unreachable();
    }

    pub(crate) fn hold_val(&mut self, ty: SliceTy) -> Result<u32, EmitError> {
        match ty.val_type() {
            ValType::I64 => self.hold_i64(),
            ValType::F64 => self.hold_f64(),
            _ => self.hold_i32(),
        }
    }

    pub(crate) fn release_val(&mut self, ty: SliceTy) {
        match ty.val_type() {
            ValType::I64 => self.release_i64(),
            ValType::F64 => self.release_f64(),
            _ => self.release_i32(),
        }
    }

    fn effect_tail_callee_ret(&self, e: &IrExpr) -> Option<SliceTy> {
        let IrExprKind::Call {
            target: almide_ir::CallTarget::Named { name }, ..
        } = &e.kind
        else {
            return None;
        };
        let name = name.as_str();
        if self.types.ctors.contains_key(name) {
            return None;
        }
        let i = self
            .cur_module
            .and_then(|m| self.table.by_name.get(&format!("{m}.{name}")))
            .or_else(|| self.table.by_name.get(name))
            .copied()?;
        let info = &self.table.infos[i];
        if info.refuse.is_some() || info.import.is_some() {
            return None;
        }
        info.ret
    }

    pub(crate) fn lower_tail(
        &mut self,
        e: &IrExpr,
        want: Option<SliceTy>,
    ) -> Result<SliceTy, EmitError> {
        self.in_tail = true;
        self.lower(e, want)
    }

    pub(crate) fn lower(&mut self, e: &IrExpr, want: Option<SliceTy>) -> Result<SliceTy, EmitError> {
        let saved = self.loop_ctl.take();
        self.owned_call_marks.forget(e);
        let r = self.lower_node_or_never(e, want);
        self.loop_ctl = saved;
        crate::decline_site::note(&r, e.span);
        r
    }

    pub(crate) fn lower_node(&mut self, e: &IrExpr, want: Option<SliceTy>) -> Result<SliceTy, EmitError> {
        let tail = std::mem::take(&mut self.in_tail);
        let got = match &e.kind {
            IrExprKind::LitInt { value } => {
                self.f.instructions().i64_const(*value);
                INT
            }
            IrExprKind::MapLiteral { entries } => self.lower_map_literal(e, entries, want)?,
            IrExprKind::EmptyMap => {
                let ty = want.map_or_else(|| self.infer(e), Ok)?;
                let SliceTy::Map(..) = ty else {
                    return unsup(&format!("ty-mismatch:empty-map-vs-{ty:?}"));
                };
                self.f.instructions().i32_const(0).call(F_ALLOC);
                ty
            }
            IrExprKind::Unit => {
                self.f.instructions().i32_const(0);
                SliceTy::Unit
            }
            IrExprKind::LitFloat { value } => {
                let v = if matches!(e.ty, almide_types::types::Ty::Float32) {
                    *value as f32 as f64
                } else {
                    *value
                };
                self.f.instructions().f64_const(v.into());
                FLOAT
            }
            IrExprKind::LitBool { value } => {
                self.f.instructions().i32_const(i32::from(*value));
                BOOL
            }
            IrExprKind::LitStr { value } => {
                let base = self.pool.intern(value);
                self.f.instructions().i32_const(base as i32);
                STR
            }
            IrExprKind::Var { id } => {
                if let Some(&(idx, ty)) = self.locals.get(id) {
                    self.f.instructions().local_get(idx);
                    self.witness_read(id, idx, ty);
                    if self.cells.contains(id) {
                        self.load_ty_slot(ty, 0);
                    }
                    self.settle_tomb_read(id, ty);
                    ty
                } else if let Some(&(gidx, ty)) = self.globals.get(&(self.var_space, *id)) {
                    self.f.instructions().global_get(gidx);
                    ty
                } else {
                    return unsup("var:unmapped");
                }
            }
            IrExprKind::FnRef { name } => self.lower_fn_ref(e, name, want)?,
            IrExprKind::Lambda { params, body, .. } => {
                self.lower_lambda_value(e, params, body, want)?
            }
            IrExprKind::Fan { exprs } => self.lower_fan_block(e, exprs)?,
            IrExprKind::RuntimeCall { symbol, args } => {
                if let Some(t) = self.lower_budget_prim(symbol.as_str(), args)? {
                    t
                } else {
                    return unsup(&format!("rt:{}", symbol.as_str()));
                }
            }
            IrExprKind::Try { expr } | IrExprKind::Unwrap { expr }
                if tail
                    && matches!(self.fn_ret, Some(SliceTy::Result(..)))
                    && self.effect_tail_callee_ret(expr) == self.fn_ret =>
            {
                self.in_tail = true;
                self.try_see_through = true;
                self.lower(expr, self.fn_ret)?;
                match want.or_else(|| slice_ty_of(&e.ty, self.types)) {
                    Some(t) => t,
                    None => return unsup("try-tail-untyped"),
                }
            }
            IrExprKind::Call { target, args, .. } => {
                let hint = slice_ty_of(&e.ty, self.types).or(want);
                match self.lower_call_at(target, args, tail, hint)? {
                    Some(ty) => ty,
                    None if want == Some(SliceTy::Unit) => {
                        self.f.instructions().i32_const(0);
                        SliceTy::Unit
                    }
                    None if is_diverging_call(target) || e.ty == almide_types::types::Ty::Never => {
                        self.diverged_call_value(target, want)?
                    }
                    None => return unsup("call-unit-in-value"),
                }
            }
            IrExprKind::UnOp { op, operand } => match op {
                UnOp::NegInt => {
                    self.f.instructions().i64_const(0);
                    self.lower(operand, Some(INT))?;
                    self.f.instructions().i64_sub();
                    self.emit_narrow_wrap(&e.ty, &operand.ty);
                    INT
                }
                UnOp::Not => {
                    self.lower(operand, Some(BOOL))?;
                    self.f.instructions().i32_eqz();
                    BOOL
                }
                UnOp::NegFloat => {
                    self.lower(operand, Some(FLOAT))?;
                    self.f.instructions().f64_neg();
                    FLOAT
                }
            },
            IrExprKind::BinOp { op, left, right } => self.lower_binop(*op, left, right)?,
            IrExprKind::Block { stmts, expr } => {
                self.lower_block_stmts(stmts, expr.as_deref())?;
                let Some(t) = expr else { return unsup("expr:Block-no-tail") };
                self.in_tail = tail;
                let outer = self.judged_global;
                self.judged_global = self.judged_after(stmts.last(), t).or(outer);
                let got = self.lower(t, want);
                self.judged_global = outer;
                got?
            }
            IrExprKind::If { .. } | IrExprKind::Match { .. } => {
                self.lower_control(e, want, tail)?
            }
            IrExprKind::StringInterp { parts } => {
                let start = self.lower_interp_build(parts)?;
                self.f
                    .instructions()
                    .local_get(start)
                    .local_get(self.cursor_local)
                    .call(F_BUF_TO_BLOCK)
                    .local_get(start)
                    .global_set(G_LINE_CURSOR);
                self.f
                    .instructions()
                    .local_get(start)
                    .local_set(self.cursor_local);
                self.release_i32();
                STR
            }
            _ => self.lower_data(e, want)?,
        };
        self.settle_want(e, got, want)
    }

    pub(crate) fn lower_data(
        &mut self,
        e: &IrExpr,
        want: Option<SliceTy>,
    ) -> Result<SliceTy, EmitError> {
        let got = match &e.kind {
            _ if is_sum_shape(&e.kind) => self.lower_sum(e, want)?,
            _ if matches!(
                &e.kind,
                IrExprKind::Record { .. }
                    | IrExprKind::SpreadRecord { .. }
                    | IrExprKind::Member { .. }
                    | IrExprKind::Tuple { .. }
                    | IrExprKind::TupleIndex { .. }
            ) => self.lower_record(e, want)?,
            IrExprKind::Range { start, end, inclusive } => {
                self.lower_range_value(start, end, *inclusive, want)?
            }
            IrExprKind::List { elements } => {
                let (hty, elem, h) = match want.map_or_else(|| self.infer(e), Ok)? {
                    SliceTy::List(h) => (SliceTy::List(h), self.types.el(h), h),
                    other => return unsup(&format!("ty-mismatch:list-vs-{other:?}")),
                };
                let stride = elem.slot_size();
                let hold = self.hold_i32()?;
                self.f
                    .instructions()
                    .i32_const((elements.len() as u32 * stride) as i32)
                    .call(F_ALLOC)
                    .local_set(hold);
                let site = crate::witness::init::site(almide_layout::PAYLOAD, stride, elements.len(), h.index() as u32, self.f);
                for (i, el) in elements.iter().enumerate() {
                    self.f.instructions().local_get(hold);
                    self.lower(el, Some(elem))?;
                    self.rc_share_guard(el, elem);
                    self.witness_store(el, elem);
                    self.store_ty_slot(elem, i as u32 * stride);
                    crate::witness::init::store(site, i, self.f);
                }
                self.f.instructions().local_get(hold);
                self.release_i32();
                hty
            }
            IrExprKind::MapAccess { object, key } => {
                let args = self.owned_call_marks.pin_args(vec![(**object).clone(), (**key).clone()]);
                let before = self.witness.as_ref().map(|w| w.arg_hooks());
                match self.arm_scope(|em| {
                    let l = em.lower_map_call("get", &args, want)?;
                    if let Some(before) = before {
                        em.witness_module_result("map.get", &args, before);
                    }
                    Ok(l)
                })? {
                    Some(t) => {
                        if t.own == crate::arm::Own::Owned {
                            self.owned_call_marks.mark(e);
                        }
                        t.ty
                    }
                    None => return unsup("map-access-void"),
                }
            }
            IrExprKind::IndexAccess { object, index } => self.lower_index_access(object, index)?,
            IrExprKind::Todo { .. } => return unsup("expr:Todo"),
            other => return unsup(&format!("expr:{}", expr_kind_name(other))),
        };
        Ok(got)
    }

    pub(crate) fn store_ty_slot(&mut self, t: SliceTy, payload_relative: u32) {
        let m = slot_memarg(payload_relative);
        match t.val_type() {
            ValType::I64 => self.f.instructions().i64_store(m),
            ValType::F64 => self.f.instructions().f64_store(m),
            _ => self.f.instructions().i32_store(m),
        };
    }

    pub(crate) fn load_ty_slot(&mut self, t: SliceTy, payload_relative: u32) {
        let m = slot_memarg(payload_relative);
        match t.val_type() {
            ValType::I64 => self.f.instructions().i64_load(m),
            ValType::F64 => self.f.instructions().f64_load(m),
            _ => self.f.instructions().i32_load(m),
        };
    }

    pub(crate) fn infer(&self, e: &IrExpr) -> Result<SliceTy, EmitError> {
        match slice_ty_of(&e.ty, self.types) {
            Some(t) => Ok(t),
            None => unsup(&format!("infer-ty:{}", ty_name(&e.ty))),
        }
    }
}

#[path = "emitter_control.rs"]
mod control;
use control::is_sum_shape;
