use std::collections::{HashMap, HashSet};

use almide_ir::visit::{walk_expr, walk_pattern, walk_stmt, IrVisitor};
use almide_ir::{CallTarget, IrExpr, IrExprKind, IrFunction, IrPattern, IrStmt, IrStmtKind, VarId};

use crate::*;

pub(crate) fn private_mut_params(
    program_fns: &[(&IrFunction, Option<String>, u32)],
    table: &FnTable,
    outside: &[&IrExpr],
) -> Vec<Vec<bool>> {
    let keeps = kept_private(program_fns, table);
    let referenced = referenced_fns(program_fns, table);
    let handed_places = places_handed(program_fns, table, &keeps, outside);
    program_fns
        .iter()
        .enumerate()
        .map(|(i, (f, qual, _))| {
            let info = &table.infos[i];
            let entered_unique = !referenced.contains(&i) && !f.is_effect && info.param_mut == info.param_mut_decl;
            let linked = crate::emit::fn_module(qual.as_deref(), f)
                .map(|m| crate::cells::linked_param_mut(m, f.name.as_str(), info.params.len(), &info.param_mut));
            (0..info.params.len())
                .map(|k| {
                    entered_unique
                        && !handed_places.contains(&(i, k))
                        && keeps[i][k]
                        && info.param_mut.get(k) == Some(&true)
                        && linked.as_ref().is_none_or(|l| l.get(k) == Some(&true))
                })
                .collect()
        })
        .collect()
}

fn places_handed(
    program_fns: &[(&IrFunction, Option<String>, u32)],
    table: &FnTable,
    keeps: &[Vec<bool>],
    outside: &[&IrExpr],
) -> HashSet<(usize, usize)> {
    struct Sites<'a> {
        table: &'a FnTable,
        keeps: &'a [Vec<bool>],
        cur_module: Option<&'a str>,
        locals: HashSet<VarId>,
        out: HashSet<(usize, usize)>,
    }
    impl Sites<'_> {
        fn note(&mut self, callees: Vec<usize>, args: &[&IrExpr]) {
            for j in callees {
                let info = &self.table.infos[j];
                for (k, a) in args.iter().enumerate() {
                    if info.param_mut_decl.get(k) != Some(&true) {
                        continue;
                    }
                    let IrExprKind::Var { id } = a.kind else {
                        self.out.insert((j, k));
                        continue;
                    };
                    let mut scan = Uses {
                        table: self.table,
                        keeps: self.keeps,
                        cur_module: self.cur_module,
                        watched: HashSet::from([id]),
                        writeback: HashSet::new(),
                        leaked: HashSet::new(),
                        exits: HashSet::new(),
                        handed: HashMap::new(),
                        ok: HashSet::new(),
                    };
                    for (m, other) in args.iter().enumerate() {
                        if m != k {
                            scan.visit_expr(other);
                        }
                    }
                    let leaks = scan.settle().contains(&id);
                    let calls = args.iter().enumerate().any(|(m, other)| m != k && calls_any(other));
                    if leaks || (!self.locals.contains(&id) && calls) {
                        self.out.insert((j, k));
                    }
                }
            }
        }
    }
    impl IrVisitor for Sites<'_> {
        fn visit_expr(&mut self, e: &IrExpr) {
            match &e.kind {
                IrExprKind::Call { target, args, .. } | IrExprKind::TailCall { target, args } => match target {
                    CallTarget::Named { name } => {
                        let found = candidates(self.table, self.cur_module, name.as_str());
                        self.note(found, &args.iter().collect::<Vec<_>>());
                    }
                    CallTarget::Module { module, func, .. } => {
                        let key = format!("{module}.{func}");
                        let mut found: Vec<usize> = self.table.by_name.get(&key).copied().into_iter().collect();
                        if let Some(&i) = crate::whitelist::impl_of_surface(&key).and_then(|f| self.table.impl_index.get(f)) {
                            found.push(i);
                        }
                        self.note(found, &args.iter().collect::<Vec<_>>());
                    }
                    CallTarget::Method { object, method } => {
                        let found = candidates(self.table, self.cur_module, method.as_str());
                        self.note(found, &std::iter::once(&**object).chain(args.iter()).collect::<Vec<_>>());
                    }
                    CallTarget::Computed { .. } => {}
                },
                _ => {}
            }
            walk_expr(self, e);
        }
    }
    let mut sites = Sites { table, keeps, cur_module: None, locals: HashSet::new(), out: HashSet::new() };
    for e in outside {
        sites.locals = binders(e, &[]);
        sites.visit_expr(e);
    }
    for (f, qual, _) in program_fns {
        sites.cur_module = crate::emit::fn_module(qual.as_deref(), f);
        sites.locals = binders(&f.body, &f.params.iter().map(|p| p.var).collect::<Vec<_>>());
        sites.visit_expr(&f.body);
    }
    sites.out
}

fn binders(body: &IrExpr, params: &[VarId]) -> HashSet<VarId> {
    struct Binders(HashSet<VarId>);
    impl IrVisitor for Binders {
        fn visit_stmt(&mut self, s: &IrStmt) {
            if let IrStmtKind::Bind { var, .. } = &s.kind {
                self.0.insert(*var);
            }
            walk_stmt(self, s);
        }
        fn visit_pattern(&mut self, p: &IrPattern) {
            if let IrPattern::Bind { var, .. } | IrPattern::As { var, .. } = p {
                self.0.insert(*var);
            }
            walk_pattern(self, p);
        }
    }
    struct Captured(HashSet<VarId>);
    impl IrVisitor for Captured {
        fn visit_expr(&mut self, e: &IrExpr) {
            if matches!(e.kind, IrExprKind::Lambda { .. }) {
                let mut seen = Mentions(HashSet::new());
                seen.visit_expr(e);
                self.0.extend(seen.0);
                return;
            }
            walk_expr(self, e);
        }
    }
    let mut b = Binders(params.iter().copied().collect());
    b.visit_expr(body);
    let mut c = Captured(HashSet::new());
    c.visit_expr(body);
    b.0.retain(|v| !c.0.contains(v));
    b.0
}

fn calls_any(e: &IrExpr) -> bool {
    struct Calls(bool);
    impl IrVisitor for Calls {
        fn visit_expr(&mut self, e: &IrExpr) {
            if matches!(e.kind, IrExprKind::Call { .. } | IrExprKind::TailCall { .. } | IrExprKind::RuntimeCall { .. }) {
                self.0 = true;
                return;
            }
            walk_expr(self, e);
        }
    }
    let mut c = Calls(false);
    c.visit_expr(e);
    c.0
}

fn is_buffer(t: SliceTy) -> bool {
    t == crate::bytes::BYTES || matches!(t, SliceTy::List(_))
}

fn kept_private(program_fns: &[(&IrFunction, Option<String>, u32)], table: &FnTable) -> Vec<Vec<bool>> {
    let mut keeps: Vec<Vec<bool>> = program_fns
        .iter()
        .enumerate()
        .map(|(i, (f, _, _))| {
            let info = &table.infos[i];
            let open = info.refuse.is_none() && info.import.is_none() && info.params.len() == f.params.len();
            (0..info.params.len())
                .map(|k| {
                    let convention = info.param_mut_decl.get(k) != Some(&true) || info.param_mut.get(k) == Some(&true);
                    open && convention && is_buffer(info.params[k])
                })
                .collect()
        })
        .collect();
    loop {
        let mut changed = false;
        for (i, (f, qual, _)) in program_fns.iter().enumerate() {
            if !keeps[i].iter().any(|&p| p) {
                continue;
            }
            let watched: HashSet<VarId> = f.params.iter().enumerate().filter(|(k, _)| keeps[i][*k]).map(|(_, p)| p.var).collect();
            let mut scan = Uses {
                table,
                keeps: &keeps,
                cur_module: crate::emit::fn_module(qual.as_deref(), f),
                writeback: f.params.iter().filter(|p| p.is_mut && watched.contains(&p.var)).map(|p| p.var).collect(),
                watched,
                leaked: HashSet::new(),
                exits: written_back(f),
                handed: HashMap::new(),
                ok: HashSet::new(),
            };
            scan.visit_expr(&f.body);
            let leaked = scan.settle();
            for (k, p) in f.params.iter().enumerate() {
                if keeps[i][k] && leaked.contains(&p.var) {
                    keeps[i][k] = false;
                    changed = true;
                }
            }
        }
        if !changed {
            return keeps;
        }
    }
}

fn written_back(f: &IrFunction) -> HashSet<usize> {
    let muts = f.params.iter().filter(|p| p.is_mut).count();
    let returned = match &f.ret_ty {
        almide_types::types::Ty::Tuple(items) => items.len(),
        almide_types::types::Ty::Unit => 0,
        _ => 1,
    };
    let mut out = HashSet::new();
    if muts == 0 || returned < muts {
        return out;
    }
    struct Guards {
        order: Vec<VarId>,
        lone: bool,
        out: HashSet<usize>,
    }
    impl Guards {
        fn leaf(&mut self, e: &IrExpr) {
            match &e.kind {
                IrExprKind::Var { id } if self.lone && self.order == [*id] => {
                    self.out.insert(std::ptr::from_ref(e) as usize);
                }
                IrExprKind::Block { expr: Some(t), .. } => self.leaf(t),
                IrExprKind::If { then, else_, .. } => {
                    self.leaf(then);
                    self.leaf(else_);
                }
                IrExprKind::Match { arms, .. } => arms.iter().for_each(|a| self.leaf(&a.body)),
                IrExprKind::Tuple { elements } if !self.lone && elements.len() >= self.order.len() => {
                    for (x, want) in elements[elements.len() - self.order.len()..].iter().zip(&self.order) {
                        if matches!(x.kind, IrExprKind::Var { id } if id == *want) {
                            self.out.insert(std::ptr::from_ref(x) as usize);
                        }
                    }
                }
                _ => {}
            }
        }
    }
    impl IrVisitor for Guards {
        fn visit_expr(&mut self, e: &IrExpr) {
            if !matches!(e.kind, IrExprKind::Lambda { .. }) {
                walk_expr(self, e);
            }
        }
        fn visit_stmt(&mut self, s: &IrStmt) {
            if let IrStmtKind::Guard { else_, .. } = &s.kind {
                self.leaf(else_);
            }
            walk_stmt(self, s);
        }
    }
    let order = f.params.iter().filter(|p| p.is_mut).map(|p| p.var).collect();
    let mut guards = Guards { order, lone: returned == 1, out: HashSet::new() };
    guards.leaf(&f.body);
    guards.visit_expr(&f.body);
    out.extend(guards.out);
    out
}

fn referenced_fns(program_fns: &[(&IrFunction, Option<String>, u32)], table: &FnTable) -> HashSet<usize> {
    struct Refs<'a> {
        table: &'a FnTable,
        cur_module: Option<&'a str>,
        out: HashSet<usize>,
    }
    impl IrVisitor for Refs<'_> {
        fn visit_expr(&mut self, e: &IrExpr) {
            if let IrExprKind::FnRef { name } = &e.kind {
                self.out.extend(candidates(self.table, self.cur_module, name.as_str()));
            }
            walk_expr(self, e);
        }
    }
    let mut refs = Refs { table, cur_module: None, out: HashSet::new() };
    for (f, qual, _) in program_fns {
        refs.cur_module = crate::emit::fn_module(qual.as_deref(), f);
        refs.visit_expr(&f.body);
    }
    refs.out
}

fn candidates(table: &FnTable, cur_module: Option<&str>, name: &str) -> Vec<usize> {
    let suffix = format!(".{name}");
    table
        .by_name
        .iter()
        .filter(|(key, _)| {
            key.as_str() == name
                || cur_module.is_some_and(|m| key.strip_prefix(m).and_then(|r| r.strip_prefix('.')) == Some(name))
                || key.ends_with(&suffix)
        })
        .map(|(_, &i)| i)
        .collect()
}

fn resolved(table: &FnTable, cur_module: Option<&str>, name: &str) -> Option<usize> {
    let local = cur_module.and_then(|m| {
        table
            .by_name
            .get(&format!("{m}.{name}"))
            .or_else(|| name.contains('.').then(|| table.by_name.get(&format!("{m}.{m}.{name}"))).flatten())
    });
    if let Some(&i) = local.or_else(|| table.by_name.get(name)) {
        return Some(i);
    }
    if !name.contains('.') || crate::whitelist::impl_of_surface(name).is_some() {
        return None;
    }
    let suffix = format!(".{name}");
    let mut hits = table.by_name.iter().filter(|(k, _)| k.ends_with(&suffix));
    let first = hits.next()?;
    hits.next().is_none().then_some(*first.1)
}

struct Mentions(HashSet<VarId>);

impl IrVisitor for Mentions {
    fn visit_expr(&mut self, e: &IrExpr) {
        if let IrExprKind::Var { id } = &e.kind {
            self.0.insert(*id);
        }
        walk_expr(self, e);
    }

    fn visit_stmt(&mut self, s: &IrStmt) {
        match &s.kind {
            IrStmtKind::Assign { var, .. } | IrStmtKind::Bind { var, .. } | IrStmtKind::RcInc { var } | IrStmtKind::RcDec { var } => {
                self.0.insert(*var);
            }
            IrStmtKind::IndexAssign { target, .. }
            | IrStmtKind::MapInsert { target, .. }
            | IrStmtKind::FieldAssign { target, .. }
            | IrStmtKind::ListSwap { target, .. }
            | IrStmtKind::ListReverse { target, .. }
            | IrStmtKind::ListRotateLeft { target, .. } => {
                self.0.insert(*target);
            }
            IrStmtKind::ListCopySlice { dst, src, .. } => {
                self.0.insert(*dst);
                self.0.insert(*src);
            }
            _ => {}
        }
        walk_stmt(self, s);
    }
}

struct Uses<'a> {
    table: &'a FnTable,
    keeps: &'a [Vec<bool>],
    cur_module: Option<&'a str>,
    watched: HashSet<VarId>,
    writeback: HashSet<VarId>,
    leaked: HashSet<VarId>,
    exits: HashSet<usize>,
    handed: HashMap<VarId, VarId>,
    ok: HashSet<usize>,
}

impl Uses<'_> {
    fn settle(mut self) -> HashSet<VarId> {
        loop {
            let more: Vec<VarId> = self.handed.iter().filter(|(t, v)| self.leaked.contains(t) && !self.leaked.contains(v)).map(|(_, v)| *v).collect();
            if more.is_empty() {
                return self.leaked;
            }
            self.leaked.extend(more);
        }
    }

    fn watched_var(&self, e: &IrExpr) -> Option<VarId> {
        match &e.kind {
            IrExprKind::Var { id } if self.watched.contains(id) => Some(*id),
            _ => None,
        }
    }

    fn twice(&self, args: &[IrExpr], v: VarId) -> bool {
        args.iter().filter(|a| matches!(a.kind, IrExprKind::Var { id } if id == v)).count() > 1
    }

    fn callees(&self, target: &CallTarget) -> Vec<usize> {
        match target {
            CallTarget::Module { module, func, .. } => self.table.by_name.get(&format!("{module}.{func}")).copied().into_iter().collect(),
            CallTarget::Named { name } => resolved(self.table, self.cur_module, name.as_str()).into_iter().collect(),
            _ => Vec::new(),
        }
    }

    fn lowered_call(&mut self, target: &CallTarget, args: &[IrExpr], ty: &almide_types::types::Ty) -> bool {
        let CallTarget::Module { module, func, .. } = target else { return false };
        let (module, func) = (module.as_str(), func.as_str());
        if *ty != almide_types::types::Ty::Unit || self.table.by_name.contains_key(&format!("{module}.{func}")) {
            return false;
        }
        let Some(muts) = almide_ir::mut_args::stdlib_mut_positions(module, func) else { return false };
        for (k, a) in args.iter().enumerate() {
            match self.watched_var(a) {
                Some(v) if self.twice(args, v) => {
                    self.leaked.insert(v);
                }
                Some(_) if muts.contains(&k) || crate::bytes_rw::borrows_buffer(module, func, k) => {}
                Some(v) => {
                    self.leaked.insert(v);
                }
                None => self.visit_expr(a),
            }
        }
        true
    }

    fn byte_call(&mut self, target: &CallTarget, args: &[IrExpr]) -> bool {
        let CallTarget::Module { module, func, .. } = target else { return false };
        let (module, func) = (module.as_str(), func.as_str());
        let store = crate::bytes_rw::is_scalar_buffer_store(module, func) || crate::bytes_rw::is_window_store(module, func);
        if !(store || crate::bytes_rw::borrows_buffer(module, func, 0)) {
            return false;
        }
        for (k, a) in args.iter().enumerate() {
            match self.watched_var(a) {
                Some(v) if self.twice(args, v) => {
                    self.leaked.insert(v);
                }
                Some(_) if k == 0 || crate::bytes_rw::borrows_buffer(module, func, k) => {}
                _ => self.visit_expr(a),
            }
        }
        true
    }

    fn user_call(&mut self, target: &CallTarget, args: &[IrExpr]) -> bool {
        let callees = self.callees(target);
        if callees.is_empty() {
            return false;
        }
        for (k, a) in args.iter().enumerate() {
            let Some(v) = self.watched_var(a) else {
                self.visit_expr(a);
                continue;
            };
            let kept = !self.twice(args, v)
                && callees.iter().all(|&j| {
                    let info = &self.table.infos[j];
                    if info.diverges && !matches!(info.ret, Some(SliceTy::Result(..))) {
                        return true;
                    }
                    let keeps = self.keeps[j].get(k) == Some(&true);
                    info.params.len() == args.len()
                        && info.refuse.is_none()
                        && info.import.is_none()
                        && keeps
                        && (info.param_mut_decl.get(k) != Some(&true) || info.param_mut.get(k) == Some(&true))
                });
            if !kept {
                self.leaked.insert(v);
            }
        }
        true
    }

    fn back_call(&self, value: &IrExpr) -> Option<VarId> {
        let (IrExprKind::Call { target, args, .. } | IrExprKind::TailCall { target, args }) = &value.kind else { return None };
        let callees = self.callees(target);
        let &[j] = callees.as_slice() else { return None };
        let info = &self.table.infos[j];
        let muts: Vec<usize> = (0..args.len()).filter(|&k| info.param_mut_decl.get(k) == Some(&true)).collect();
        let &[k] = muts.as_slice() else { return None };
        if info.ret != info.params.get(k).copied() {
            return None;
        }
        self.watched_var(&args[k]).filter(|v| !self.handed.contains_key(v))
    }

    fn destructured_back(&self, stmts: &[IrStmt]) -> Option<(VarId, VarId, VarId)> {
        let [first, second, third, ..] = stmts else { return None };
        let IrStmtKind::Bind { var: tup, value, .. } = &first.kind else { return None };
        let IrStmtKind::BindDestructure { pattern: IrPattern::Tuple { elements }, value: from } = &second.kind else { return None };
        let IrStmtKind::Assign { var: v, value: back } = &third.kind else { return None };
        if !matches!(from.kind, IrExprKind::Var { id } if id == *tup) || self.watched.contains(tup) || elements.len() < 2 {
            return None;
        }
        let Some(IrPattern::Bind { var: w, .. }) = elements.last() else { return None };
        if !matches!(back.kind, IrExprKind::Var { id } if id == *w) || !self.watched.contains(v) || self.handed.contains_key(v) {
            return None;
        }
        let (IrExprKind::Call { target, args, .. } | IrExprKind::TailCall { target, args }) = &value.kind else { return None };
        let callees = self.callees(target);
        let &[j] = callees.as_slice() else { return None };
        let info = &self.table.infos[j];
        let muts: Vec<usize> = (0..args.len()).filter(|&k| info.param_mut_decl.get(k) == Some(&true)).collect();
        let &[k] = muts.as_slice() else { return None };
        let rest_free = elements[..elements.len() - 1].iter().all(|p| match p {
            IrPattern::Bind { var, .. } => !self.watched.contains(var),
            IrPattern::Wildcard => true,
            _ => false,
        });
        (rest_free && self.watched_var(&args[k]) == Some(*v)).then_some((*tup, *w, *v))
    }

    fn back_of(&self, value: &IrExpr) -> Option<(VarId, Vec<usize>)> {
        let mut leaves = Vec::new();
        leaves_of(value, &mut leaves);
        let mut found: Option<VarId> = None;
        let mut oks = Vec::new();
        for leaf in leaves {
            let v = match &leaf.kind {
                IrExprKind::Var { id } if self.watched.contains(id) && !self.handed.contains_key(id) => {
                    oks.push(std::ptr::from_ref(leaf) as usize);
                    *id
                }
                _ => self.back_call(leaf)?,
            };
            if found.is_some_and(|f| f != v) {
                return None;
            }
            found = Some(v);
        }
        Some((found?, oks))
    }

    fn block(&mut self, stmts: &[IrStmt], tail: Option<&IrExpr>) {
        let mut k = 0;
        while k < stmts.len() {
            if let Some((tup, w, v)) = self.destructured_back(&stmts[k..])
                && let IrStmtKind::Bind { value, .. } = &stmts[k].kind
            {
                self.visit_expr(value);
                for t in [tup, w] {
                    self.handed.insert(t, v);
                    self.watched.insert(t);
                }
                k += 3;
                continue;
            }
            if let (IrStmtKind::Bind { var: t, value, .. }, Some(IrStmtKind::Assign { var: v, value: back })) =
                (&stmts[k].kind, stmts.get(k + 1).map(|s| &s.kind))
                && matches!(back.kind, IrExprKind::Var { id } if id == *t)
                && self.watched.contains(v)
                && !self.watched.contains(t)
                && let Some((w, oks)) = self.back_of(value)
                && w == *v
            {
                self.ok.extend(oks);
                self.visit_expr(value);
                self.handed.insert(*t, *v);
                self.watched.insert(*t);
                k += 2;
                continue;
            }
            self.visit_stmt(&stmts[k]);
            k += 1;
        }
        if let Some(t) = tail {
            self.visit_expr(t);
        }
    }
}

fn leaves_of<'e>(e: &'e IrExpr, out: &mut Vec<&'e IrExpr>) {
    match &e.kind {
        IrExprKind::Block { expr: Some(t), .. } => leaves_of(t, out),
        IrExprKind::If { then, else_, .. } => {
            leaves_of(then, out);
            leaves_of(else_, out);
        }
        IrExprKind::Match { arms, .. } => arms.iter().for_each(|a| leaves_of(&a.body, out)),
        _ => out.push(e),
    }
}

impl IrVisitor for Uses<'_> {
    fn visit_expr(&mut self, e: &IrExpr) {
        match &e.kind {
            IrExprKind::Call { target, args, .. } | IrExprKind::TailCall { target, args } => {
                if self.byte_call(target, args) || self.user_call(target, args) || self.lowered_call(target, args, &e.ty) {
                    return;
                }
            }
            IrExprKind::IndexAccess { object, index } if self.watched_var(object).is_some() => {
                self.visit_expr(index);
                return;
            }
            IrExprKind::Block { stmts, expr } => {
                self.block(stmts, expr.as_deref());
                return;
            }
            IrExprKind::Var { id } if self.watched.contains(id) => {
                let at = std::ptr::from_ref(e) as usize;
                let exit = self.writeback.contains(id) && self.exits.contains(&at);
                if !exit && !self.ok.contains(&at) {
                    self.leaked.insert(*id);
                }
            }
            k if crate::cow_hoist::is_opaque(k) && !matches!(k, IrExprKind::Lambda { .. }) => {
                self.leaked.extend(self.watched.iter().copied());
            }
            IrExprKind::Lambda { .. } => {
                let mut seen = Mentions(HashSet::new());
                seen.visit_expr(e);
                let held: Vec<VarId> = self.watched.iter().filter(|v| seen.0.contains(v)).copied().collect();
                self.leaked.extend(held);
                return;
            }
            _ => {}
        }
        walk_expr(self, e);
    }

    fn visit_stmt(&mut self, s: &IrStmt) {
        match &s.kind {
            IrStmtKind::Assign { var, value } if self.watched.contains(var) => {
                if let Some((v, oks)) = self.back_of(value)
                    && v == *var
                {
                    self.ok.extend(oks);
                    self.visit_expr(value);
                    return;
                }
                self.leaked.insert(*var);
            }
            IrStmtKind::IndexAssign { target, index, value } if self.watched.contains(target) => {
                self.visit_expr(index);
                self.visit_expr(value);
                return;
            }
            IrStmtKind::Bind { var, .. } | IrStmtKind::RcInc { var } | IrStmtKind::RcDec { var } if self.watched.contains(var) => {
                self.leaked.insert(*var);
            }
            IrStmtKind::MapInsert { target, .. }
            | IrStmtKind::FieldAssign { target, .. }
            | IrStmtKind::ListSwap { target, .. }
            | IrStmtKind::ListReverse { target, .. }
            | IrStmtKind::ListRotateLeft { target, .. }
                if self.watched.contains(target) =>
            {
                self.leaked.insert(*target);
            }
            IrStmtKind::ListCopySlice { dst, src, .. } => {
                for v in [dst, src] {
                    if self.watched.contains(v) {
                        self.leaked.insert(*v);
                    }
                }
            }
            _ => {}
        }
        walk_stmt(self, s);
    }

    fn visit_pattern(&mut self, p: &IrPattern) {
        if let IrPattern::Bind { var, .. } | IrPattern::As { var, .. } = p
            && self.watched.contains(var)
        {
            self.leaked.insert(*var);
        }
        walk_pattern(self, p);
    }
}
