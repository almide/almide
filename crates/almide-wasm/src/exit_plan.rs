use std::collections::BTreeSet;

use crate::emitter::Emitter;
use crate::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Continuation {
    ReturnSuccess,
    ReturnError,
    GuardReturn,
    Abort,
    TailTransfer { replaces_frame: bool },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ExitPlan {
    pub(crate) continuation: Continuation,
    pub(crate) released: BTreeSet<u32>,
    pub(crate) carried: BTreeSet<u32>,
    pub(crate) unbound: BTreeSet<u32>,
}

impl Emitter<'_> {
    fn frame_credits(&self) -> (BTreeSet<u32>, BTreeSet<u32>) {
        let owned: BTreeSet<u32> = self
            .rc_owned
            .iter()
            .copied()
            .chain(self.arm_rests.locals())
            .filter(|i| !self.tail_consumed.contains(i) && !self.null_temps.contains(i))
            .collect();
        let params: BTreeSet<u32> = self
            .rc_frame_params
            .iter()
            .copied()
            .filter(|p| !owned.contains(p) && !self.tail_consumed.contains(p) && !self.spent_params.contains(p))
            .collect();
        (owned, params)
    }

    pub(crate) fn tail_transfer_ok(&self, replaces_frame: bool) -> bool {
        if self.tail_release_allowed || !replaces_frame {
            return true;
        }
        let (owned, params) = self.frame_credits();
        owned.is_empty() && params.is_empty()
    }

    pub(crate) fn exit_plan(&self, continuation: Continuation) -> ExitPlan {
        let (owned, params) = self.frame_credits();
        let unbound = self.loop_carried_unbound(continuation);
        let frame: BTreeSet<u32> = owned.union(&params).chain(&unbound).copied().collect();
        let released: BTreeSet<u32> = match continuation {
            Continuation::ReturnSuccess
            | Continuation::ReturnError
            | Continuation::GuardReturn => frame.clone(),
            Continuation::Abort => BTreeSet::new(),
            Continuation::TailTransfer { replaces_frame } => {
                if !self.tail_release_allowed && replaces_frame {
                    BTreeSet::new()
                } else if !self.tail_release_allowed {
                    params.intersection(&self.loop_back_releasable).copied().collect()
                } else if replaces_frame {
                    frame.clone()
                } else {
                    let rebound = owned.iter().filter(|&&i| i < self.rc_param_ceiling && !self.tail_consumed.contains(&i));
                    params.iter().chain(rebound).copied().chain(self.arm_rests.locals()).collect()
                }
            }
        };
        let released: BTreeSet<u32> = released.union(&unbound).copied().collect();
        let carried: BTreeSet<u32> = frame.difference(&released).copied().collect();
        debug_assert!(released.is_disjoint(&carried));
        debug_assert_eq!(released.len() + carried.len(), frame.len());
        ExitPlan { continuation, released, carried, unbound }
    }

    fn loop_carried_unbound(&self, continuation: Continuation) -> BTreeSet<u32> {
        let tail = match continuation {
            Continuation::ReturnError | Continuation::GuardReturn => false,
            Continuation::TailTransfer { replaces_frame: true } => true,
            _ => return BTreeSet::new(),
        };
        self.loop_carried
            .iter()
            .copied()
            .filter(|i| !self.rc_owned.contains(i) && !self.arm_rests.contains(*i))
            .filter(|i| !(tail && !self.tail_release_allowed && self.loop_carried_raw.contains(i)))
            .collect()
    }

    pub(crate) fn populate_loop_carried(&mut self, body: &almide_ir::IrExpr) {
        let Some(me) = self.self_index else { return };
        let self_tail = |t: &almide_ir::CallTarget| {
            matches!(t, almide_ir::CallTarget::Named { name }
                if self.resolve_named_fn(name).is_some_and(|j| self.table.infos[j].wasm_index == me))
        };
        let binds = frame_binds(body);
        if binds.is_empty() || !any_tail_call(body, &self_tail) {
            return;
        }
        let raw = if self.tail_release_allowed { Default::default() } else { raw_address_sources(body, &binds) };
        self.carry_binds(binds, |v| raw.contains(v));
    }

    fn carry_binds(&mut self, binds: Vec<almide_ir::VarId>, raw: impl Fn(&almide_ir::VarId) -> bool) {
        for v in binds {
            let Some(&(idx, ty)) = self.locals.get(&v) else { continue };
            if idx < self.rc_param_ceiling || self.cells.contains(&v) || self.deferred_ranges.contains_key(&v) || !self.rc_droppable(ty) {
                continue;
            }
            self.loop_carried.insert(idx);
            self.owned_ty.entry(idx).or_insert(ty);
            if raw(&v) {
                self.loop_carried_raw.insert(idx);
            }
        }
    }

    pub(crate) fn carry_loop_body_binds(&mut self, body: &[almide_ir::IrStmt]) -> (BTreeSet<u32>, BTreeSet<u32>) {
        let saved = (self.loop_carried.clone(), self.loop_carried_raw.clone());
        let all_raw = !self.tail_release_allowed;
        self.carry_binds(stmt_binds(body), |_| all_raw);
        saved
    }

    fn record_exit(&mut self, plan: &ExitPlan) {
        if !OMIT_EXIT_RECORD.load(std::sync::atomic::Ordering::Relaxed) {
            self.exit_ledger.push(ExitRecord { plan: plan.clone(), start: self.f.byte_len() });
        }
    }

    pub(crate) fn lower_part(&mut self, e: &almide_ir::IrExpr, ty: SliceTy) -> Result<SliceTy, EmitError> {
        self.half_built += 1;
        let got = self.lower(e, Some(ty));
        self.half_built -= 1;
        got
    }

    fn witness_half_built_left(&mut self, plan: &ExitPlan) {
        if matches!(plan.continuation, Continuation::ReturnError | Continuation::GuardReturn)
            && let Some(w) = self.witness.as_mut()
        {
            (0..self.half_built).for_each(|_| {
                w.temp_born();
            });
        }
    }

    pub(crate) fn emit_exit(&mut self, plan: &ExitPlan) {
        self.record_exit(plan);
        self.witness_half_built_left(plan);
        let omit_first = OMIT_FIRST_RELEASE.load(std::sync::atomic::Ordering::Relaxed);
        for (k, &idx) in plan.released.iter().enumerate() {
            if omit_first && k == 0 {
                continue;
            }
            let dec = self.dec_fn_of_local(idx);
            self.f.instructions().local_get(idx).call(dec);
        }
        match plan.continuation {
            Continuation::ReturnSuccess => {
                for &idx in &plan.released {
                    self.witness_dec(idx);
                }
            }
            Continuation::TailTransfer { replaces_frame } => {
                for &idx in plan.released.difference(&plan.unbound) {
                    self.witness_dec(idx);
                }
                self.witness_release_unbound(&plan.unbound);
                if replaces_frame {
                    if let Some(w) = self.witness.as_mut() {
                        w.frame_replaced();
                    }
                } else {
                    if plan.carried.iter().any(|&i| self.arm_rests.contains(i)) {
                        self.witness_decline("pattern:list-rest:early-exit");
                    }
                    let carried: Vec<u32> =
                        plan.carried.iter().filter(|i| self.rc_owned.contains(i)).copied().collect();
                    self.witness_loop_back(&carried);
                }
            }
            Continuation::Abort => {
                if let Some(w) = self.witness.as_mut() {
                    w.abort_end();
                }
            }
            Continuation::ReturnError if self.witness.as_mut().is_some_and(|w| w.take_err_exit()) => {
                for &idx in plan.released.difference(&plan.unbound) {
                    self.witness_dec(idx);
                }
                self.witness_release_unbound(&plan.unbound);
            }
            Continuation::GuardReturn => {
                for &idx in plan.released.difference(&plan.unbound) {
                    self.witness_dec(idx);
                }
                self.witness_release_unbound(&plan.unbound);
                if let Some(w) = self.witness.as_mut() {
                    w.frame_replaced();
                }
            }
            Continuation::ReturnError => {
                if let Some(w) = self.witness.as_mut() {
                    w.poison();
                }
            }
        }
    }
}

static OMIT_FIRST_RELEASE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Test hook (E083 negative half): make the emitter omit the first release
/// of every exit plan, so the validator has a defect to name.
#[doc(hidden)]
pub fn test_omit_first_release(on: bool) {
    OMIT_FIRST_RELEASE.store(on, std::sync::atomic::Ordering::Relaxed);
}

static OMIT_EXIT_RECORD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Test hook: make `emit_exit` write its exit without recording the plan,
/// so `validate_exits` meets a transfer no plan claims (#4854).
#[doc(hidden)]
pub fn test_omit_exit_record(on: bool) {
    OMIT_EXIT_RECORD.store(on, std::sync::atomic::Ordering::Relaxed);
}

#[derive(Clone, Debug)]
pub(crate) struct ExitRecord {
    pub(crate) plan: ExitPlan,
    pub(crate) start: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Op {
    LocalGet(u32),
    Call(u32),
    Return,
    ReturnCall,
    FnEnd,
    Unreachable,
    Other,
}

struct Defects<'a> {
    function: &'a str,
}

impl Defects<'_> {
    fn at(&self, headline: &str, value: String, expected: &str, emitted: &str) -> EmitError {
        EmitError::OwnershipLowering(OwnDefect {
            headline: headline.to_string(),
            function: self.function.to_string(),
            value,
            expected: expected.to_string(),
            emitted: emitted.to_string(),
        })
    }
}

fn read_ops(f: &wasm_encoder::Function, d: &Defects<'_>) -> Result<Vec<(usize, Op)>, EmitError> {
    use wasm_encoder::Encode;
    let mut encoded = Vec::new();
    f.encode(&mut encoded);
    let mut pos = 0;
    while encoded[pos] & 0x80 != 0 {
        pos += 1;
    }
    pos += 1;
    let body = &encoded[pos..];
    let fail = |e: wasmparser::BinaryReaderError| {
        d.at("exit validator could not read the function back", e.to_string(), "a parseable body", "wasmparser refused it")
    };
    let fb = wasmparser::FunctionBody::new(wasmparser::BinaryReader::new(body, 0));
    let mut reader = fb.get_operators_reader().map_err(fail)?;
    let mut ops: Vec<(usize, Op)> = Vec::new();
    let mut depth: u32 = 0;
    while !reader.eof() {
        let (op, off) = reader.read_with_offset().map_err(fail)?;
        use wasmparser::Operator as W;
        let kind = match op {
            W::LocalGet { local_index } => Op::LocalGet(local_index),
            W::Call { function_index } => Op::Call(function_index),
            W::Return => Op::Return,
            W::Unreachable => Op::Unreachable,
            W::ReturnCall { .. } | W::ReturnCallIndirect { .. } => Op::ReturnCall,
            W::Block { .. } | W::Loop { .. } | W::If { .. } | W::TryTable { .. } => {
                depth += 1;
                Op::Other
            }
            W::End if depth == 0 => Op::FnEnd,
            W::End => {
                depth -= 1;
                Op::Other
            }
            _ => Op::Other,
        };
        ops.push((off as usize, kind));
    }
    Ok(ops)
}

const ABORT_NAME: &str = "the abort";

fn scan_window(
    ops: &[(usize, Op)],
    start: usize,
    claimed: &[(usize, usize)],
    cont_name: &str,
    drop_fns: &[u32],
    d: &Defects<'_>,
) -> Result<(Vec<u32>, usize, Op), EmitError> {
    let Some(first) = ops.iter().position(|&(off, _)| off >= start) else {
        return Err(d.at("an exit plan has no instructions after it", cont_name.to_string(), "releases and a transfer", "end of function"));
    };
    let mut decs: Vec<u32> = Vec::new();
    let mut j = first;
    while j < ops.len() {
        let (off, kind) = ops[j];
        if let Some(&(_, e)) = claimed.iter().find(|&&(s, e)| off >= s && off <= e) {
            j = ops.iter().position(|&(o, _)| o > e).unwrap_or(ops.len());
            continue;
        }
        match kind {
            Op::Call(fi) if fi == F_DEC_FLAT || drop_fns.contains(&fi) => match (j > first).then(|| ops[j - 1].1) {
                Some(Op::LocalGet(i)) => decs.push(i),
                _ => {
                    return Err(d.at(
                        "a release in an exit window names no local",
                        cont_name.to_string(),
                        "local.get <credit>; call $dec_flat",
                        "call $dec_flat with another operand",
                    ))
                }
            },
            Op::Return | Op::ReturnCall | Op::FnEnd => return Ok((decs, j, kind)),
            Op::Unreachable if cont_name == ABORT_NAME => return Ok((decs, j, kind)),
            _ => {}
        }
        j += 1;
    }
    Err(d.at("an exit plan reaches no transfer", cont_name.to_string(), "return / return_call / end", "none"))
}

fn check_window(
    rec: &ExitRecord,
    decs: &[u32],
    got: Op,
    cont_name: &str,
    name_of: &dyn Fn(u32) -> String,
    d: &Defects<'_>,
) -> Result<(), EmitError> {
    let cont = rec.plan.continuation;
    let want = match cont {
        Continuation::ReturnSuccess => Op::FnEnd,
        Continuation::ReturnError | Continuation::GuardReturn => Op::Return,
        Continuation::TailTransfer { .. } => Op::ReturnCall,
        Continuation::Abort => Op::Unreachable,
    };
    if got != want {
        return Err(d.at("an exit transfers by a different instruction than its plan", cont_name.to_string(), &format!("{want:?}"), &format!("{got:?}")));
    }
    if let Some(&idx) = rec.plan.released.iter().find(|i| !decs.contains(i)) {
        return Err(d.at("an exit leaves a released credit undecremented", name_of(idx), &format!("release before {cont_name}"), "none"));
    }
    if let Some(&idx) = decs.iter().find(|i| rec.plan.carried.contains(i)) {
        return Err(d.at("an exit releases a credit its plan carries", name_of(idx), &format!("carried across {cont_name}"), "released"));
    }
    if let Some(&idx) = decs.iter().find(|i| !rec.plan.released.contains(i)) {
        return Err(d.at("an exit releases a value outside its plan", name_of(idx), "no release (not a frame credit at this edge)", "released"));
    }
    let replaces = !matches!(cont, Continuation::TailTransfer { replaces_frame: false } | Continuation::Abort);
    if replaces && let Some(&idx) = rec.plan.carried.iter().next() {
        return Err(d.at("tail exit leaves an ownership credit outstanding", name_of(idx), "transfer or release before tail transfer", "neither"));
    }
    Ok(())
}

pub(crate) fn is_raw_address_op(target: &almide_ir::CallTarget) -> bool {
    almide_ir::addr_hold::is_address_op(target)
}

fn frame_binds(body: &almide_ir::IrExpr) -> Vec<almide_ir::VarId> {
    let mut s = BindScan(Vec::new());
    almide_ir::visit::IrVisitor::visit_expr(&mut s, body);
    s.0
}

fn stmt_binds(body: &[almide_ir::IrStmt]) -> Vec<almide_ir::VarId> {
    let mut s = BindScan(Vec::new());
    for stmt in body {
        almide_ir::visit::IrVisitor::visit_stmt(&mut s, stmt);
    }
    s.0
}

struct BindScan(Vec<almide_ir::VarId>);
impl almide_ir::visit::IrVisitor for BindScan {
    fn visit_expr(&mut self, e: &almide_ir::IrExpr) {
        if !matches!(e.kind, almide_ir::IrExprKind::Lambda { .. }) {
            almide_ir::visit::walk_expr(self, e);
        }
    }
    fn visit_stmt(&mut self, s: &almide_ir::IrStmt) {
        if let almide_ir::IrStmtKind::Bind { var, .. } = &s.kind
            && !self.0.contains(var)
        {
            self.0.push(*var);
        }
        almide_ir::visit::walk_stmt(self, s);
    }
}

fn any_tail_call(e: &almide_ir::IrExpr, hit: &dyn Fn(&almide_ir::CallTarget) -> bool) -> bool {
    use almide_ir::IrExprKind as K;
    match &e.kind {
        K::Call { target, .. } | K::TailCall { target, .. } => hit(target),
        K::If { then, else_, .. } => any_tail_call(then, hit) || any_tail_call(else_, hit),
        K::Match { arms, .. } => arms.iter().any(|a| any_tail_call(&a.body, hit)),
        K::Block { expr: Some(x), .. } | K::Try { expr: x } | K::Unwrap { expr: x } => any_tail_call(x, hit),
        _ => false,
    }
}

fn any_call(body: &almide_ir::IrExpr, hit: &dyn Fn(&almide_ir::CallTarget) -> bool) -> bool {
    struct Scan<'h>(bool, &'h dyn Fn(&almide_ir::CallTarget) -> bool);
    impl almide_ir::visit::IrVisitor for Scan<'_> {
        fn visit_expr(&mut self, e: &almide_ir::IrExpr) {
            if self.0 {
                return;
            }
            if let almide_ir::IrExprKind::Call { target, .. } | almide_ir::IrExprKind::TailCall { target, .. } = &e.kind
                && (self.1)(target)
            {
                self.0 = true;
                return;
            }
            almide_ir::visit::walk_expr(self, e);
        }
    }
    let mut s = Scan(false, hit);
    almide_ir::visit::IrVisitor::visit_expr(&mut s, body);
    s.0
}

pub(crate) fn address_yielders(program_fns: &[(&almide_ir::IrFunction, Option<String>, u32)], table: &FnTable) -> Vec<bool> {
    use almide_types::types::Ty;
    let mut out = vec![false; program_fns.len()];
    loop {
        let mut changed = false;
        for (i, (f, qual, _)) in program_fns.iter().enumerate() {
            if out[i] || !matches!(f.ret_ty, Ty::Int | Ty::RawPtr) {
                continue;
            }
            let module = crate::emit::fn_module(qual.as_deref(), f);
            let hit = |t: &almide_ir::CallTarget| {
                is_raw_address_op(t)
                    || matches!(t, almide_ir::CallTarget::Named { name } if module
                        .and_then(|m| table.by_name.get(&format!("{m}.{name}")))
                        .or_else(|| table.by_name.get(name.as_str()))
                        .is_some_and(|&j| out[j]))
            };
            if any_call(&f.body, &hit) {
                out[i] = true;
                changed = true;
            }
        }
        if !changed {
            return out;
        }
    }
}

impl Emitter<'_> {
    pub(crate) fn body_takes_raw_address(&self, body: &almide_ir::IrExpr) -> bool {
        let hit = |t: &almide_ir::CallTarget| {
            is_raw_address_op(t)
                || matches!(t, almide_ir::CallTarget::Named { name }
                    if self.resolve_named_fn(name).is_some_and(|j| self.table.infos[j].yields_address))
        };
        crate::rc_ownership::body_uses_prim(body) || any_call(body, &hit) || passes_a_handle(body)
    }
}

fn passes_a_handle(body: &almide_ir::IrExpr) -> bool {
    struct Scan(bool);
    impl almide_ir::visit::IrVisitor for Scan {
        fn visit_expr(&mut self, e: &almide_ir::IrExpr) {
            if self.0 {
                return;
            }
            if let almide_ir::IrExprKind::Call { args, .. } | almide_ir::IrExprKind::TailCall { args, .. } = &e.kind
                && args.iter().any(|a| a.ty == almide_types::types::Ty::RawPtr)
            {
                self.0 = true;
                return;
            }
            almide_ir::visit::walk_expr(self, e);
        }
    }
    let mut s = Scan(false);
    almide_ir::visit::IrVisitor::visit_expr(&mut s, body);
    s.0
}

pub(crate) fn raw_address_sources(body: &almide_ir::IrExpr, params: &[almide_ir::VarId]) -> std::collections::HashSet<almide_ir::VarId> {
    struct Scan<'p> {
        params: &'p [almide_ir::VarId],
        hit: std::collections::HashSet<almide_ir::VarId>,
    }
    impl Scan<'_> {
        fn mark_in(&mut self, args: &[almide_ir::IrExpr]) {
            for &p in self.params {
                if args.iter().any(|a| crate::rc_ownership::rc_mentions_var(a, p)) {
                    self.hit.insert(p);
                }
            }
        }
    }
    impl almide_ir::visit::IrVisitor for Scan<'_> {
        fn visit_expr(&mut self, e: &almide_ir::IrExpr) {
            match &e.kind {
                almide_ir::IrExprKind::Call { target, args, .. } | almide_ir::IrExprKind::TailCall { target, args } => {
                    let prim = matches!(target, almide_ir::CallTarget::Module { module, .. } if module.as_str() == "prim")
                        || is_raw_address_op(target);
                    let computed = matches!(target, almide_ir::CallTarget::Computed { .. });
                    let handle_arg = args.iter().any(|a| a.ty == almide_types::types::Ty::RawPtr);
                    if prim || computed || handle_arg || e.ty == almide_types::types::Ty::Int {
                        self.mark_in(args);
                    }
                    if let almide_ir::CallTarget::Computed { callee } = target {
                        self.mark_in(std::slice::from_ref(callee.as_ref()));
                    }
                }
                almide_ir::IrExprKind::RuntimeCall { args, .. } => self.mark_in(args),
                _ => {}
            }
            almide_ir::visit::walk_expr(self, e);
        }
    }
    let mut s = Scan { params, hit: Default::default() };
    almide_ir::visit::IrVisitor::visit_expr(&mut s, body);
    s.hit
}

pub(crate) fn validate_exits(
    f: &wasm_encoder::Function,
    ledger: &[ExitRecord],
    function: &str,
    drop_fns: &[u32],
    name_of: impl Fn(u32) -> String,
) -> Result<(), EmitError> {
    let d = Defects { function };
    let ops = read_ops(f, &d)?;
    let mut order: Vec<usize> = (0..ledger.len()).collect();
    order.sort_by_key(|&k| std::cmp::Reverse(ledger[k].start));
    let mut claimed: Vec<(usize, usize)> = Vec::new();
    let mut transfers: Vec<usize> = Vec::new();
    for k in order {
        let rec = &ledger[k];
        let cont_name = match rec.plan.continuation {
            Continuation::ReturnSuccess => "the epilogue return",
            Continuation::ReturnError => "the error return",
            Continuation::GuardReturn => "the guard return",
            Continuation::TailTransfer { .. } => "the tail transfer",
            Continuation::Abort => ABORT_NAME,
        };
        let (decs, tj, tk) = scan_window(&ops, rec.start, &claimed, cont_name, drop_fns, &d)?;
        claimed.push((rec.start, ops[tj].0));
        transfers.push(tj);
        check_window(rec, &decs, tk, cont_name, &name_of, &d)?;
    }
    every_transfer_planned(&ops, &transfers, &d)
}

fn every_transfer_planned(ops: &[(usize, Op)], transfers: &[usize], d: &Defects<'_>) -> Result<(), EmitError> {
    let unplanned = |j: &usize| matches!(ops[*j].1, Op::Return | Op::ReturnCall) && !transfers.contains(j);
    match (0..ops.len()).find(unplanned) {
        None => Ok(()),
        Some(j) => Err(d.at(
            "an exit in the function's bytes has no exit plan",
            format!("the transfer at body offset {}", ops[j].0),
            "an exit plan recorded before every return / return_call",
            if ops[j].1 == Op::Return { "a return no plan claims" } else { "a return_call no plan claims" },
        )),
    }
}
