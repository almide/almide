use std::collections::HashMap;

use almide_ir::visit::{IrVisitor, walk_expr, walk_stmt};
use almide_ir::{CallTarget, IrExpr, IrExprKind, IrFunction, IrStmt, IrStmtKind, VarId};

use crate::FnTable;
use crate::param_take::{Caller, Choice};
use crate::types_table::TypeTable;

pub(crate) fn infer(
    program_fns: &[(&IrFunction, Option<String>, u32)],
    table: &FnTable,
    types: &TypeTable,
    outside: &[Caller<'_>],
) -> Vec<Vec<bool>> {
    let n = program_fns.len();
    let mut owned: Vec<Vec<bool>> = (0..n)
        .map(|i| vec![false; table.infos[i].params.len()])
        .collect();
    let registry: std::collections::HashSet<usize> = table.impl_index.values().copied().collect();
    let all_owned: Vec<bool> = program_fns
        .iter()
        .enumerate()
        .map(|(i, (f, _, _))| {
            table.infos[i].refuse.is_some()
                || registry.contains(&i)
                || crate::rc_ownership::body_uses_prim(&f.body)
        })
        .collect();
    for (i, (f, _, _)) in program_fns.iter().enumerate() {
        for (k, &t) in table.infos[i].params.iter().enumerate() {
            let droppable = crate::rc_ownership::rc_droppable_ty(types, t);
            if droppable && (all_owned[i] || f.params.get(k).is_some_and(|p| p.is_mut)) {
                owned[i][k] = true;
            }
        }
    }
    let inside = program_fns.iter().enumerate().map(|(i, (f, qual, _))| Caller {
        body: &f.body,
        module: crate::emit::fn_module(qual.as_deref(), f).map(str::to_string),
        params: Some((i, *f)),
    });
    let callers: Vec<Caller<'_>> = inside.chain(outside.iter().cloned()).collect();
    let choice = Choice { callers: &callers, table, types };
    loop {
        close(program_fns, table, types, &all_owned, &mut owned);
        let gained = choice.worth_owning(&all_owned, &owned);
        if gained.is_empty() {
            return owned;
        }
        for (i, k) in gained {
            owned[i][k] = true;
        }
    }
}

fn close(
    program_fns: &[(&IrFunction, Option<String>, u32)],
    table: &FnTable,
    types: &TypeTable,
    all_owned: &[bool],
    owned: &mut [Vec<bool>],
) {
    loop {
        let mut changed = false;
        for (i, (f, qual, _)) in program_fns.iter().enumerate() {
            if all_owned[i] {
                continue;
            }
            let module = crate::emit::fn_module(qual.as_deref(), f).map(str::to_string);
            let params: HashMap<VarId, usize> = f
                .params
                .iter()
                .enumerate()
                .map(|(k, p)| (p.var, k))
                .collect();
            let mut scan = Scan {
                params: &params,
                table,
                types,
                module,
                owned,
                me: i,
                mark: Vec::new(),
                cross: Vec::new(),
            };
            scan.visit_expr(&f.body);
            scan.tail_fresh(&f.body);
            scan.tail_spread_base(&f.body);
            scan.dying_var_rebinds(&f.body);
            scan.tail_consumed(&f.body);
            let Scan { mark, cross, .. } = scan;
            for k in mark {
                if crate::rc_ownership::rc_droppable_ty(types, table.infos[i].params[k])
                    && !owned[i][k]
                {
                    owned[i][k] = true;
                    changed = true;
                }
            }
            changed |= mark_callee_params(table, types, owned, cross);
        }
        if !changed {
            return;
        }
    }
}

fn mark_callee_params(table: &FnTable, types: &TypeTable, owned: &mut [Vec<bool>], cross: Vec<(usize, usize)>) -> bool {
    let mut changed = false;
    for (j, k2) in cross {
        if table.infos[j].import.is_some() {
            continue;
        }
        if let Some(t) = table.infos[j].params.get(k2)
            && crate::rc_ownership::rc_droppable_ty(types, *t)
            && !owned[j][k2]
        {
            owned[j][k2] = true;
            changed = true;
        }
    }
    changed
}

struct Scan<'a> {
    params: &'a HashMap<VarId, usize>,
    table: &'a FnTable,
    types: &'a TypeTable,
    module: Option<String>,
    owned: &'a [Vec<bool>],
    me: usize,
    mark: Vec<usize>,
    cross: Vec<(usize, usize)>,
}

impl Scan<'_> {
    fn tail_fresh(&mut self, e: &IrExpr) {
        match &e.kind {
            IrExprKind::Block { expr: Some(t), .. } => self.tail_fresh(t),
            IrExprKind::If { then, else_, .. } => {
                self.tail_fresh(then);
                self.tail_fresh(else_);
            }
            IrExprKind::Match { arms, .. } => {
                for a in arms {
                    self.tail_fresh(&a.body);
                }
            }
            IrExprKind::Try { expr } | IrExprKind::Unwrap { expr } => self.tail_fresh(expr),
            IrExprKind::Call {
                target: CallTarget::Named { name },
                args,
                ..
            }
            | IrExprKind::TailCall {
                target: CallTarget::Named { name },
                args,
            } => {
                let Resolved::Fn(j) = self.resolve(name.as_str()) else {
                    return;
                };
                for (k2, a) in args.iter().enumerate() {
                    if !self.tail_safe_arg(a) {
                        self.cross.push((j, k2));
                    }
                }
            }
            _ => {}
        }
    }

    fn tail_spread_base(&mut self, body: &IrExpr) {
        if let IrExprKind::SpreadRecord { base, .. } = &crate::rc_ownership::rc_tail(body).kind
            && let Some(k) = self.param_of(base)
        {
            self.mark.push(k);
        }
    }

    fn dying_var_rebinds(&mut self, body: &IrExpr) {
        let mut found = Vec::new();
        crate::rebind_move::dying_rebinds(body, |read, m| {
            if m == almide_ir::Mutability::Var {
                found.extend(self.param_of(read));
            }
        });
        self.mark.extend(found);
    }

    fn tail_consumed(&mut self, body: &IrExpr) {
        let mut reads = Vec::new();
        crate::map_inplace::dying_move::tail_consumed_reads(body, &mut Vec::new(), &mut reads);
        if reads.is_empty() {
            return;
        }
        let mut moved: Vec<*const IrExpr> = Vec::new();
        crate::rebind_move::dying_rebinds(body, |read, _| moved.push(read as *const IrExpr));
        let mut source: HashMap<VarId, VarId> = HashMap::new();
        if !moved.is_empty() {
            struct Binds<'m> {
                moved: &'m [*const IrExpr],
                source: &'m mut HashMap<VarId, VarId>,
            }
            impl IrVisitor for Binds<'_> {
                fn visit_stmt(&mut self, s: &IrStmt) {
                    if let IrStmtKind::Bind { var, value, .. } = &s.kind
                        && let IrExprKind::Var { id } = &value.kind
                        && self.moved.contains(&(value as *const IrExpr))
                    {
                        self.source.insert(*var, *id);
                    }
                    walk_stmt(self, s);
                }
            }
            Binds { moved: &moved, source: &mut source }.visit_expr(body);
        }
        let mut found = Vec::new();
        for read in reads {
            let IrExprKind::Var { id } = &read.kind else { continue };
            let mut id = *id;
            for _ in 0..=source.len() {
                if let Some(&k) = self.params.get(&id) {
                    found.push(k);
                    break;
                }
                match source.get(&id) {
                    Some(&s) => id = s,
                    None => break,
                }
            }
        }
        self.mark.extend(found);
    }

    fn tail_safe_arg(&self, a: &IrExpr) -> bool {
        match &a.kind {
            IrExprKind::LitStr { .. } => true,
            IrExprKind::Var { id } => match self.params.get(id) {
                Some(&k) => !self.owned[self.me].get(k).copied().unwrap_or(true),
                None => false,
            },
            _ => false,
        }
    }
}

impl Scan<'_> {
    fn param_of(&self, e: &IrExpr) -> Option<usize> {
        match &e.kind {
            IrExprKind::Var { id } => self.params.get(id).copied(),
            _ => None,
        }
    }

    fn mark_var(&mut self, id: &VarId) {
        if let Some(&k) = self.params.get(id) {
            self.mark.push(k);
        }
    }

    fn resolve(&self, name: &str) -> Resolved {
        if self.types.ctors.contains_key(name) {
            return Resolved::Ctor;
        }
        let hit = self
            .module
            .as_deref()
            .and_then(|m| self.table.by_name.get(&format!("{m}.{name}")))
            .or_else(|| self.table.by_name.get(name))
            .copied();
        match hit {
            Some(i) => Resolved::Fn(i),
            None => Resolved::Unknown,
        }
    }

    fn call_args(&mut self, target: &CallTarget, args: &[IrExpr]) {
        let resolved = match target {
            CallTarget::Named { name } => self.resolve(name.as_str()),
            CallTarget::Module { .. } => Resolved::Unknown,
            CallTarget::Computed { .. } => return,
            _ => Resolved::Unknown,
        };
        let lent = |k2: usize| matches!(target, CallTarget::Module { module, func, .. } if crate::bytes_rw::borrows_buffer(module.as_str(), func.as_str(), k2));
        for (k2, a) in args.iter().enumerate() {
            let Some(k) = self.param_of(a) else { continue };
            if lent(k2) {
                continue;
            }
            let owned = match resolved {
                Resolved::Ctor => false,
                Resolved::Unknown => true,
                Resolved::Fn(j) => self.owned[j].get(k2).copied().unwrap_or(true),
            };
            if owned {
                self.mark.push(k);
            }
        }
    }
}

#[derive(Clone, Copy)]
enum Resolved {
    Fn(usize),
    Ctor,
    Unknown,
}

impl IrVisitor for Scan<'_> {
    fn visit_expr(&mut self, e: &IrExpr) {
        match &e.kind {
            IrExprKind::Call { target, args, .. } | IrExprKind::TailCall { target, args } => {
                self.call_args(target, args);
            }
            IrExprKind::RuntimeCall { args, .. } => {
                for a in args {
                    if let Some(k) = self.param_of(a) {
                        self.mark.push(k);
                    }
                }
            }
            IrExprKind::Lambda { .. } => return,
            _ => {}
        }
        walk_expr(self, e);
    }

    fn visit_stmt(&mut self, s: &IrStmt) {
        match &s.kind {
            IrStmtKind::Assign { var, .. }
            | IrStmtKind::IndexAssign { target: var, .. }
            | IrStmtKind::MapInsert { target: var, .. }
            | IrStmtKind::FieldAssign { target: var, .. }
            | IrStmtKind::ListSwap { target: var, .. }
            | IrStmtKind::ListReverse { target: var, .. }
            | IrStmtKind::ListRotateLeft { target: var, .. }
            | IrStmtKind::RcInc { var }
            | IrStmtKind::RcDec { var } => self.mark_var(var),
            IrStmtKind::ListCopySlice { dst, src, .. } => {
                self.mark_var(dst);
                self.mark_var(src);
            }
            _ => {}
        }
        walk_stmt(self, s);
    }
}
