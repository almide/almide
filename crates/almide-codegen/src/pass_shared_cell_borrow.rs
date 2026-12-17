use std::collections::{HashMap, HashSet};
use almide_ir::*;
use almide_ir::visit::{walk_expr, IrVisitor};
use almide_ir::visit_mut::{walk_expr_mut, walk_stmt_mut, IrMutVisitor};
use almide_base::intern::sym;
use super::pass::{NanoPass, PassResult, Target};

#[derive(Debug)]
pub struct SharedCellBorrowPass;

impl NanoPass for SharedCellBorrowPass {
    fn name(&self) -> &str { "SharedCellBorrow" }

    fn targets(&self) -> Option<Vec<Target>> {
        Some(vec![Target::Rust])
    }

    fn depends_on(&self) -> Vec<&'static str> { vec!["IrLinkFlatten", "CloneInsertion", "CaptureClone"] }

    fn run(&self, mut program: IrProgram, _target: Target) -> PassResult {
        let cells: HashSet<VarId> = program
            .codegen_annotations
            .shared_mut_vars
            .iter()
            .filter(|v| {
                let ty = &program.var_table.get(**v).ty;
                !top_let_storage::capture_copy_cell(ty)
                    && !matches!(ty, almide_lang::types::Ty::String)
            })
            .copied()
            .collect();
        if cells.is_empty() {
            return PassResult { program, changed: false };
        }
        let mut changed = false;
        let mut fns = std::mem::take(&mut program.functions);
        let fn_cells: Vec<VarId> = {
            let mut v: Vec<VarId> = cells.iter().copied().collect();
            v.sort_by_key(|v| v.0);
            v
        };
        for f in fns.iter_mut() {
            let body = std::mem::take(&mut f.body);
            f.body = hoist_match_subjects(body, &fn_cells, &mut program.var_table, &mut changed);
            let qualifying = StmtSummaries::of(&f.body, &fn_cells);
            let mut marks = MarkActive { cells: &fn_cells, qualifying: &qualifying, active: vec![0; fn_cells.len()], changed: &mut changed };
            marks.visit_expr_mut(&mut f.body);
        }
        program.functions = fns;
        PassResult { program, changed }
    }
}

fn hoist_match_subjects(
    expr: IrExpr,
    cells: &[VarId],
    vt: &mut VarTable,
    changed: &mut bool,
) -> IrExpr {
    let rebuilt = expr.map_children(&mut |c| hoist_match_subjects(c, cells, vt, changed));
    let needs_hoist = matches!(
        &rebuilt.kind,
        IrExprKind::Match { subject, .. }
            if !matches!(subject.kind, IrExprKind::Var { .. })
                && touches_any(subject, cells)
    );
    if !needs_hoist {
        return rebuilt;
    }
    let IrExpr { kind: IrExprKind::Match { subject, arms }, ty, span, def_id } = rebuilt else {
        unreachable!("needs_hoist checked the Match shape")
    };
    let subj_ty = subject.ty.clone();
    let v = vt.alloc(sym("__scb_subj"), subj_ty.clone(), Mutability::Let, span);
    let (value, lent) = match subject.kind {
        IrExprKind::Borrow { expr, as_str, mutable: false } => {
            let owned = match &expr.kind {
                IrExprKind::Var { .. } => *expr,
                _ => IrExpr { ty: expr.ty.clone(), span: expr.span, def_id: None, kind: IrExprKind::Clone { expr } },
            };
            (owned, Some(as_str))
        }
        kind => (IrExpr { kind, ty: subj_ty.clone(), span: subject.span, def_id: subject.def_id }, None),
    };
    let bind = IrStmt {
        kind: IrStmtKind::Bind { var: v, mutability: Mutability::Let, ty: subj_ty.clone(), value },
        span,
    };
    let subj_var = IrExpr { kind: IrExprKind::Var { id: v }, ty: subj_ty.clone(), span, def_id: None };
    let subj_var = match lent {
        Some(as_str) => IrExpr { kind: IrExprKind::Borrow { expr: Box::new(subj_var), as_str, mutable: false }, ty: subj_ty, span, def_id: None },
        None => subj_var,
    };
    let hoisted = IrExpr {
        kind: IrExprKind::Match { subject: Box::new(subj_var), arms },
        ty: ty.clone(),
        span,
        def_id,
    };
    *changed = true;
    IrExpr {
        kind: IrExprKind::Block { stmts: vec![bind], expr: Some(Box::new(hoisted)) },
        ty,
        span,
        def_id: None,
    }
}

fn touches_any(expr: &IrExpr, cells: &[VarId]) -> bool {
    struct Touch<'a> {
        cells: &'a [VarId],
        found: bool,
    }
    impl IrVisitor for Touch<'_> {
        fn visit_expr(&mut self, e: &IrExpr) {
            if self.found {
                return;
            }
            if let IrExprKind::Var { id } = &e.kind {
                if self.cells.contains(id) {
                    self.found = true;
                    return;
                }
            }
            walk_expr(self, e);
        }
    }
    let mut t = Touch { cells, found: false };
    t.visit_expr(expr);
    t.found
}

struct StmtSummaries {
    qualifying: HashMap<*const IrStmt, Vec<VarId>>,
}

impl StmtSummaries {
    fn of(body: &IrExpr, cells: &[VarId]) -> StmtSummaries {
        let mut s = Summarize {
            cells,
            disq: 0,
            total: vec![0; cells.len()],
            good: vec![0; cells.len()],
            stack: Vec::new(),
            qualifying: HashMap::new(),
        };
        s.visit_expr(body);
        StmtSummaries { qualifying: s.qualifying }
    }
}

struct Summarize<'a> {
    cells: &'a [VarId],
    disq: u32,
    total: Vec<u32>,
    good: Vec<u32>,
    stack: Vec<u32>,
    qualifying: HashMap<*const IrStmt, Vec<VarId>>,
}

impl Summarize<'_> {
    fn slot(&self, id: VarId) -> Option<usize> {
        self.cells.iter().position(|c| *c == id)
    }

    fn count_good(&mut self, args: &[IrExpr]) {
        for a in args {
            if let Some(k) = shared_cell_read_of(a).and_then(|id| self.slot(id)) {
                self.good[k] += 1;
            }
        }
    }

    fn qualifying_cells(&self, stmt: &IrStmt, base: usize) -> Vec<VarId> {
        let n = self.cells.len();
        if self.disq != self.stack[base] {
            return Vec::new();
        }
        let (total0, good0) = (&self.stack[base + 1..base + 1 + n], &self.stack[base + 1 + n..base + 1 + 2 * n]);
        (0..n)
            .filter(|&k| {
                let total = self.total[k] - total0[k];
                let good = self.good[k] - good0[k];
                total > 0 && good == total && !stmt_writes_var(stmt, self.cells[k])
            })
            .map(|k| self.cells[k])
            .collect()
    }
}

impl IrVisitor for Summarize<'_> {
    fn visit_expr(&mut self, e: &IrExpr) {
        self.disq += u32::from(is_disqualifying_shape(e));
        if let IrExprKind::Var { id } = &e.kind {
            if let Some(k) = self.slot(*id) {
                self.total[k] += 1;
            }
        }
        if let IrExprKind::Call { args, .. } | IrExprKind::RuntimeCall { args, .. } | IrExprKind::TailCall { args, .. } = &e.kind {
            self.count_good(args);
        }
        walk_expr(self, e);
    }

    fn visit_stmt(&mut self, stmt: &IrStmt) {
        let base = self.stack.len();
        self.stack.push(self.disq);
        self.stack.extend_from_slice(&self.total);
        self.stack.extend_from_slice(&self.good);
        walk_stmt(self, stmt);
        let cells = self.qualifying_cells(stmt, base);
        if !cells.is_empty() {
            self.qualifying.insert(std::ptr::from_ref(stmt), cells);
        }
        self.stack.truncate(base);
    }
}

fn is_disqualifying_shape(e: &IrExpr) -> bool {
    match &e.kind {
        IrExprKind::Lambda { .. }
        | IrExprKind::ForIn { .. }
        | IrExprKind::While { .. }
        | IrExprKind::RenderedCall { .. } => true,
        IrExprKind::Call { target: CallTarget::Computed { .. }, .. } => true,
        IrExprKind::Match { subject, .. } => !matches!(subject.kind, IrExprKind::Var { .. }),
        _ => false,
    }
}

fn stmt_writes_var(stmt: &IrStmt, v: VarId) -> bool {
    match &stmt.kind {
        IrStmtKind::Assign { var, .. } | IrStmtKind::Bind { var, .. } => *var == v,
        IrStmtKind::IndexAssign { target, .. }
        | IrStmtKind::MapInsert { target, .. }
        | IrStmtKind::FieldAssign { target, .. } => *target == v,
        _ => false,
    }
}

fn shared_cell_read_of(arg: &IrExpr) -> Option<VarId> {
    let IrExprKind::Borrow { expr: inner, mutable: false, .. } = &arg.kind else {
        return None;
    };
    match &inner.kind {
        IrExprKind::Var { id } => Some(*id),
        IrExprKind::Deref { expr: dinner } => match &dinner.kind {
            IrExprKind::Var { id } => Some(*id),
            _ => None,
        },
        _ => None,
    }
}

struct MarkActive<'a> {
    cells: &'a [VarId],
    qualifying: &'a StmtSummaries,
    active: Vec<u32>,
    changed: &'a mut bool,
}

impl MarkActive<'_> {
    fn slot(&self, id: VarId) -> Option<usize> {
        self.cells.iter().position(|c| *c == id)
    }

    fn is_active(&self, id: VarId) -> bool {
        self.slot(id).is_some_and(|k| self.active[k] > 0)
    }
}

impl IrMutVisitor for MarkActive<'_> {
    fn visit_stmt_mut(&mut self, stmt: &mut IrStmt) {
        let key = std::ptr::from_ref(&*stmt);
        let opened: Vec<usize> = self
            .qualifying
            .qualifying
            .get(&key)
            .map(|cells| cells.iter().filter_map(|v| self.slot(*v)).collect())
            .unwrap_or_default();
        for &k in &opened {
            self.active[k] += 1;
        }
        walk_stmt_mut(self, stmt);
        for &k in &opened {
            self.active[k] -= 1;
        }
    }

    fn visit_expr_mut(&mut self, expr: &mut IrExpr) {
        if let IrExprKind::Borrow { expr: inner, mutable: false, .. } = &mut expr.kind {
            if matches!(&inner.kind, IrExprKind::Var { id } if self.is_active(*id)) {
                let var_expr = std::mem::take(inner.as_mut());
                **inner = IrExpr {
                    ty: var_expr.ty.clone(),
                    span: var_expr.span,
                    def_id: None,
                    kind: IrExprKind::Deref { expr: Box::new(var_expr) },
                };
                *self.changed = true;
                return;
            }
        }
        walk_expr_mut(self, expr);
    }
}
