//! #3103 ruling (A): a `mut` argument is copied in and written back, so a
//! callee that reads the module-level `var` its argument is rooted at sees
//! the global's PRE-call value — on every leg. Native and the interpreter
//! pass a copy. The structural leg hands the callee the global's own block
//! (in place, no copy), so a callee reading the global mid-call saw its own
//! in-progress writes.
//!
//! The copy is paid only where it is observable: when the callee can REACH
//! that global — its body, or anything it calls transitively, reads or
//! writes it. Reach is a compile-time over-approximation over the program's
//! call graph: a call through a closure or fn value (a `Computed` or
//! `Method` target, or a fn reference that does not resolve) reaches every
//! global, and a lambda's body counts toward the fn that holds it. A callee
//! that cannot reach the global keeps the in-place, zero-copy call.
//!
//! The copy itself ([`Emitter::detach_shared_mut_arg`]) runs after the
//! argument is read: the global is repointed at a fresh copy of the place
//! (the pre-call value), and the block the argument holds is the callee's
//! alone. The C-132 write-back stores the returned buffer into the place.

use std::collections::{HashMap, HashSet};

use almide_ir::visit::{walk_expr, walk_stmt, IrVisitor};
use almide_ir::{CallTarget, IrExpr, IrExprKind, IrFunction, IrStmt, IrStmtKind, VarId};

use crate::emitter::Emitter;
use crate::*;

/// The globals a fn can reach; `None` = any (an unresolvable call).
pub(crate) type Reach = Option<HashSet<GVar>>;

/// Per table index: the globals the fn reaches, transitively.
pub(crate) fn global_reach(
    program_fns: &[(&IrFunction, Option<String>, u32)],
    table: &FnTable,
    globals: &HashMap<GVar, (u32, SliceTy)>,
) -> Vec<Reach> {
    let direct: Vec<(Reach, Vec<usize>)> = program_fns
        .iter()
        .map(|(f, qual, space)| {
            let mut s = Scan {
                table,
                cur_module: crate::emit::fn_module(qual.as_deref(), f),
                space: *space,
                globals,
                touched: Some(HashSet::new()),
                callees: Vec::new(),
            };
            s.visit_expr(&f.body);
            (s.touched, s.callees)
        })
        .collect();
    let mut reach: Vec<Reach> = direct.iter().map(|(t, _)| t.clone()).collect();
    loop {
        let mut changed = false;
        for (i, (_, callees)) in direct.iter().enumerate() {
            for &j in callees {
                if i == j {
                    continue;
                }
                let add = reach[j].clone();
                changed |= merge(&mut reach[i], add);
            }
        }
        if !changed {
            return reach;
        }
    }
}

/// Per table index: can the fn run a closure some module-level `var` keeps
/// (#5309)? It can when it reaches a `var` whose type has room for a function
/// value (`TypeTable::holds_closure`): the closure was stored there by
/// anyone, at any time, so nothing at the call site shows it.
pub(crate) fn runs_kept_closures(
    ir: &almide_ir::IrProgram,
    reach: &[Reach],
    globals: &HashMap<GVar, (u32, SliceTy)>,
    types: &crate::types_table::TypeTable,
) -> Vec<bool> {
    let spaces = std::iter::once((0, &ir.top_lets)).chain(ir.modules.iter().enumerate().map(|(i, m)| (i as u32 + 1, &m.top_lets)));
    let slots: HashSet<u32> = spaces
        .flat_map(|(space, lets)| lets.iter().map(move |t| (space, t)))
        .filter(|(_, t)| t.mutable)
        .filter_map(|(space, t)| globals.get(&(space, t.var)))
        .filter(|&&(_, ty)| types.holds_closure(ty))
        .map(|&(slot, _)| slot)
        .collect();
    let keeps = |g: &GVar| globals.get(g).is_some_and(|(slot, _)| slots.contains(slot));
    reach.iter().map(|r| !slots.is_empty() && r.as_ref().is_none_or(|set| set.iter().any(keeps))).collect()
}

/// `into ∪= from`; true when `into` grew.
fn merge(into: &mut Reach, from: Reach) -> bool {
    match (into.as_mut(), from) {
        (None, _) => false,
        (Some(_), None) => {
            *into = None;
            true
        }
        (Some(set), Some(add)) => {
            let before = set.len();
            set.extend(add);
            set.len() != before
        }
    }
}

struct Scan<'a> {
    table: &'a FnTable,
    cur_module: Option<&'a str>,
    space: u32,
    globals: &'a HashMap<GVar, (u32, SliceTy)>,
    touched: Reach,
    callees: Vec<usize>,
}

impl Scan<'_> {
    fn global(&mut self, id: VarId) {
        let g = (self.space, id);
        if self.globals.contains_key(&g)
            && let Some(set) = self.touched.as_mut()
        {
            set.insert(g);
        }
    }

    /// Every table fn a name may denote, as the emitter resolves it (the
    /// current module, the entry program, a qualified or `Type.method`
    /// suffix key) — over-approximated: more edges only cost a copy.
    fn named(&mut self, name: &str) -> bool {
        let before = self.callees.len();
        let suffix = format!(".{name}");
        for (key, &i) in &self.table.by_name {
            let hit = key == name
                || self.cur_module.is_some_and(|m| key.strip_prefix(m).and_then(|r| r.strip_prefix('.')) == Some(name))
                || key.ends_with(&suffix);
            if hit {
                self.callees.push(i);
            }
        }
        self.callees.len() != before
    }
}

impl IrVisitor for Scan<'_> {
    fn visit_expr(&mut self, e: &IrExpr) {
        match &e.kind {
            IrExprKind::Var { id } => self.global(*id),
            IrExprKind::Call { target, .. } | IrExprKind::TailCall { target, .. } => match target {
                // An unresolved bare name is a builtin or a constructor.
                CallTarget::Named { name } => {
                    self.named(name.as_str());
                }
                CallTarget::Module { module, func, .. } => {
                    if let Some(&i) = self.table.by_name.get(&format!("{module}.{func}")) {
                        self.callees.push(i);
                    }
                }
                CallTarget::Method { .. } | CallTarget::Computed { .. } => self.touched = None,
            },
            IrExprKind::FnRef { name } => {
                if !self.named(name.as_str()) {
                    self.touched = None;
                }
            }
            _ => {}
        }
        walk_expr(self, e);
    }

    fn visit_stmt(&mut self, s: &IrStmt) {
        match &s.kind {
            IrStmtKind::Assign { var, .. } => self.global(*var),
            IrStmtKind::IndexAssign { target, .. }
            | IrStmtKind::MapInsert { target, .. }
            | IrStmtKind::FieldAssign { target, .. } => self.global(*target),
            _ => {}
        }
        walk_stmt(self, s);
    }
}

impl Emitter<'_> {
    /// May a call to table fn `callee` run a closure of this program, one that
    /// shares a local of this frame? It is handed one by an argument whose type
    /// has room for it, or finds one a module-level `var` keeps (#5309).
    pub(crate) fn call_runs_closures(&self, callee: usize) -> bool {
        self.work.runs_kept_closures.get(callee) != Some(&false)
            || self.table.infos[callee].params.iter().any(|&p| self.types.holds_closure(p))
    }

    /// After a `mut` argument rooted at a module-level `var` was read for
    /// a call to table fn `callee`: when the callee can reach that global,
    /// repoint the global at a fresh copy of the place, so the callee's
    /// in-place writes land in the block the argument holds and a read of
    /// the global inside the call sees the pre-call value. Only an OWNED
    /// argument position is detached (a `mut` param always is): the site's
    /// share keeps the argument's block alive when the global lets go of it.
    /// A place with a tuple step keeps the in-place call.
    ///
    /// #5309: a local in a C-319 cell is the same case when the callee may run
    /// a closure that shares it ([`Emitter::call_runs_closures`]): the callee
    /// writes the block in place whenever it has room, and the closure read
    /// that write in the middle of the call.
    pub(crate) fn detach_shared_mut_arg(&mut self, arg: &IrExpr, callee: usize) -> Result<(), EmitError> {
        let mut path: Vec<almide_base::intern::Sym> = Vec::new();
        let mut cur = arg;
        let id = loop {
            match &cur.kind {
                IrExprKind::Member { object, field } => {
                    path.push(*field);
                    cur = object;
                }
                IrExprKind::Var { id } => break *id,
                _ => return Ok(()),
            }
        };
        let Some((idx, ty, global)) = self.mut_var(&id) else { return Ok(()) };
        let reaches = if global {
            let g = (self.var_space, id);
            !matches!(self.work.global_reach.borrow().get(callee), Some(Some(set)) if !set.contains(&g))
        } else {
            self.cells.contains(&id) && self.call_runs_closures(callee)
        };
        if !reaches {
            return Ok(());
        }
        path.reverse();
        if path.is_empty() {
            if !self.rc_droppable(ty) || matches!(ty, SliceTy::Fn(_)) {
                return Ok(());
            }
            let (copy, dec) = (self.copy_fn_of(ty), self.dec_fn_of(ty));
            let h = self.hold_i32()?;
            self.emit_read_mut_var(&id, idx, ty, global);
            self.f.instructions().call(copy).local_set(h);
            self.emit_read_mut_var(&id, idx, ty, global);
            self.f.instructions().call(dec).local_get(h);
            self.emit_store_mut_var(id, idx, ty, global)?;
            self.release_i32();
            // The holder's old block released, the copy its new credit: a
            // rebind of the outer holder (`o`, witness_mut.rs).
            self.witness_mut_rebind(id, global);
            return Ok(());
        }
        let mut leaf = ty;
        for field in &path {
            leaf = self.record_field_slot(leaf, field)?.0;
        }
        if !self.rc_droppable(leaf) || matches!(leaf, SliceTy::Fn(_)) {
            return Ok(());
        }
        self.field_assign_with(&id, &path, false, |s, fty| {
            s.lower(arg, Some(fty))?;
            let copy = s.copy_fn_of(fty);
            s.f.instructions().call(copy);
            Ok(())
        })
    }
}
