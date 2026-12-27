use almide_base::intern::sym;
use almide_ir::visit_mut::{walk_expr_mut, walk_stmt_mut, IrMutVisitor};
use almide_ir::{CallTarget, IrExpr, IrExprKind, IrProgram, IrStmt, IrStmtKind, IrTypeDeclKind, Mutability, VarTable};
use almide_types::types::constructor::TypeConstructorId;
use almide_types::types::Ty;

pub(crate) fn bind_native_temporaries(ir: IrProgram) -> IrProgram {
    let mut out = crate::arg_rebind::bind_reads_before_rebinds(&ir).unwrap_or(ir);
    let yielders = address_yielder_names(&out);
    let yielders = &yielders;
    let ctors = variant_case_names(&out);
    let ctors = &ctors;
    let mut changed = false;
    {
        let mut v = Binder { vars: &mut out.var_table, changed: &mut changed, tail: false, yielders, ctors };
        for f in out.functions.iter_mut() {
            v.visit_with_tail(&mut f.body, true);
        }
        for tl in out.top_lets.iter_mut() {
            v.visit_expr_mut(&mut tl.value);
        }
    }
    for m in out.modules.iter_mut() {
        let mut v = Binder { vars: &mut m.var_table, changed: &mut changed, tail: false, yielders, ctors };
        for f in m.functions.iter_mut() {
            v.visit_with_tail(&mut f.body, true);
        }
        for tl in m.top_lets.iter_mut() {
            v.visit_expr_mut(&mut tl.value);
        }
    }
    out
}

fn address_yielder_names(ir: &IrProgram) -> std::collections::HashSet<almide_base::intern::Sym> {
    let fns: Vec<&almide_ir::IrFunction> =
        ir.functions.iter().chain(ir.modules.iter().flat_map(|m| m.functions.iter())).collect();
    let mut out = std::collections::HashSet::new();
    loop {
        let before = out.len();
        for f in &fns {
            if matches!(f.ret_ty, Ty::Int | Ty::RawPtr) && !out.contains(&f.name) && calls_address_source(&f.body, &out) {
                out.insert(f.name);
            }
        }
        if out.len() == before {
            return out;
        }
    }
}

fn variant_case_names(ir: &IrProgram) -> std::collections::HashSet<almide_base::intern::Sym> {
    let decls = ir.type_decls.iter().chain(ir.modules.iter().flat_map(|m| m.type_decls.iter()));
    let cases = decls.filter_map(|d| match &d.kind {
        IrTypeDeclKind::Variant { cases, .. } => Some(cases),
        _ => None,
    });
    cases.flatten().map(|c| c.name).collect()
}

fn is_address_source(t: &CallTarget, yielders: &std::collections::HashSet<almide_base::intern::Sym>) -> bool {
    crate::exit_plan::is_raw_address_op(t) || matches!(t, CallTarget::Named { name } if yielders.contains(name))
}

fn calls_address_source(e: &IrExpr, yielders: &std::collections::HashSet<almide_base::intern::Sym>) -> bool {
    struct Scan<'y>(bool, &'y std::collections::HashSet<almide_base::intern::Sym>);
    impl almide_ir::visit::IrVisitor for Scan<'_> {
        fn visit_expr(&mut self, e: &IrExpr) {
            if let IrExprKind::Call { target, .. } | IrExprKind::TailCall { target, .. } = &e.kind
                && is_address_source(target, self.1)
            {
                self.0 = true;
            }
            if !self.0 {
                almide_ir::visit::walk_expr(self, e);
            }
        }
    }
    let mut s = Scan(false, yielders);
    almide_ir::visit::IrVisitor::visit_expr(&mut s, e);
    s.0
}

pub(crate) fn droppable_ty(t: &Ty) -> bool {
    match t {
        Ty::String | Ty::Bytes => true,
        Ty::Applied(TypeConstructorId::List, _) => true,
        Ty::Applied(TypeConstructorId::Option | TypeConstructorId::Result, _) => true,
        Ty::Tuple(_) => true,
        Ty::Applied(TypeConstructorId::UserDefined(_), _) => true,
        Ty::Applied(TypeConstructorId::Map | TypeConstructorId::Set, _) => true,
        Ty::Named(name, args) if args.is_empty() && name.as_str() == "Value" => true,
        Ty::Matrix | Ty::Applied(TypeConstructorId::Matrix, _) => true,
        _ => false,
    }
}

pub(crate) fn bindable_ty(t: &Ty) -> bool {
    droppable_ty(t) || matches!(t, Ty::Named(..) | Ty::Record { .. } | Ty::Variant { .. })
}

fn is_produced_by_call(e: &IrExpr, extraction: bool) -> bool {
    match &e.kind {
        IrExprKind::Call { target: CallTarget::Named { .. } | CallTarget::Module { .. }, .. } => true,
        IrExprKind::Call { target: CallTarget::Computed { .. }, .. } => !extraction,
        IrExprKind::MapAccess { .. } => true,
        _ => false,
    }
}

pub(crate) fn leaves_this_frame(e: &IrExpr) -> bool {
    struct Scan(bool);
    impl almide_ir::visit::IrVisitor for Scan {
        fn visit_expr(&mut self, e: &IrExpr) {
            match e.kind {
                _ if self.0 => {}
                IrExprKind::Lambda { .. } => {}
                IrExprKind::Try { .. } | IrExprKind::Unwrap { .. } => self.0 = true,
                IrExprKind::RuntimeCall { .. } if crate::cut_points::is_cut_check(e) => self.0 = true,
                _ => almide_ir::visit::walk_expr(self, e),
            }
        }

        fn visit_stmt(&mut self, s: &IrStmt) {
            self.0 |= matches!(s.kind, IrStmtKind::Guard { .. });
            almide_ir::visit::walk_stmt(self, s);
        }
    }
    let mut s = Scan(false);
    almide_ir::visit::IrVisitor::visit_expr(&mut s, e);
    s.0
}

fn is_literal(e: &IrExpr) -> bool {
    matches!(
        e.kind,
        IrExprKind::LitInt { .. }
            | IrExprKind::LitFloat { .. }
            | IrExprKind::LitBool { .. }
            | IrExprKind::LitStr { .. }
            | IrExprKind::Unit
    )
}

fn is_plain_read(e: &IrExpr) -> bool {
    match &e.kind {
        IrExprKind::Var { .. } => true,
        IrExprKind::Member { object, .. } | IrExprKind::TupleIndex { object, .. } => is_plain_read(object),
        _ => is_literal(e),
    }
}

fn tail_of(e: &IrExpr) -> &IrExpr {
    match &e.kind {
        IrExprKind::Block { expr: Some(t), .. } => tail_of(t),
        _ => e,
    }
}

struct Binder<'a> {
    vars: &'a mut VarTable,
    changed: &'a mut bool,
    tail: bool,
    yielders: &'a std::collections::HashSet<almide_base::intern::Sym>,
    ctors: &'a std::collections::HashSet<almide_base::intern::Sym>,
}

impl Binder<'_> {
    fn visit_with_tail(&mut self, e: &mut IrExpr, tail: bool) {
        let saved = self.tail;
        self.tail = tail;
        self.visit_expr_mut(e);
        self.tail = saved;
    }

    fn name_destructure_subjects(&mut self, stmts: &mut Vec<IrStmt>) {
        let named = |s: &IrStmt| {
            matches!(&s.kind, IrStmtKind::BindDestructure { value, .. }
                if (droppable_ty(&value.ty) || matches!(value.ty, Ty::Named(..) | Ty::Record { .. }))
                    && !matches!(value.kind, IrExprKind::Var { .. }))
        };
        if !stmts.iter().any(named) {
            return;
        }
        *self.changed = true;
        let mut out = Vec::with_capacity(stmts.len() + 1);
        for mut s in std::mem::take(stmts) {
            if named(&s)
                && let IrStmtKind::BindDestructure { value, .. } = &mut s.kind
            {
                let ty = value.ty.clone();
                let span = value.span;
                let id = self.vars.alloc(sym("__destructure_subject"), ty.clone(), Mutability::Let, span);
                let subject = std::mem::replace(
                    value,
                    IrExpr { kind: IrExprKind::Var { id }, ty: ty.clone(), span, def_id: None },
                );
                out.push(IrStmt {
                    kind: IrStmtKind::Bind { var: id, mutability: Mutability::Let, ty, value: subject },
                    span: s.span,
                });
            }
            out.push(s);
        }
        *stmts = out;
    }

    fn hoist_propagating_map_values(&mut self, stmts: &mut Vec<IrStmt>) {
        let leaves = |s: &IrStmt| matches!(&s.kind, IrStmtKind::MapInsert { value, .. } if leaves_this_frame(value));
        if !stmts.iter().any(leaves) {
            return;
        }
        *self.changed = true;
        let mut out = Vec::with_capacity(stmts.len() + 2);
        for mut s in std::mem::take(stmts) {
            if leaves(&s)
                && let IrStmtKind::MapInsert { key, value, .. } = &mut s.kind
            {
                for a in [key, value] {
                    if is_plain_read(a) {
                        continue;
                    }
                    let (ty, span) = (a.ty.clone(), a.span);
                    let id = self.vars.alloc(sym("__map_write_tmp"), ty.clone(), Mutability::Let, span);
                    let value =
                        std::mem::replace(a, IrExpr { kind: IrExprKind::Var { id }, ty: ty.clone(), span, def_id: None });
                    out.push(IrStmt { kind: IrStmtKind::Bind { var: id, mutability: Mutability::Let, ty, value }, span });
                }
            }
            out.push(s);
        }
        *stmts = out;
    }

    fn hoist_propagating_elements(&mut self, e: &mut IrExpr) -> bool {
        let operands: Vec<&mut IrExpr> = match &mut e.kind {
            IrExprKind::List { elements } | IrExprKind::Tuple { elements } => elements.iter_mut().collect(),
            IrExprKind::Record { fields, .. } => fields.iter_mut().map(|(_, v)| v).collect(),
            IrExprKind::SpreadRecord { base, fields } => {
                std::iter::once(base.as_mut()).chain(fields.iter_mut().map(|(_, v)| v)).collect()
            }
            IrExprKind::Call { target: CallTarget::Named { name }, args, .. } if self.ctors.contains(name) => args.iter_mut().collect(),
            IrExprKind::MapLiteral { entries } => entries.iter_mut().flat_map(|(k, v)| [k, v]).collect(),
            _ => return false,
        };
        if !operands.iter().any(|a| crate::fs_meta::expr_leaves_frame(a)) {
            return false;
        }
        let mut binds = Vec::new();
        for a in operands {
            if is_literal(a) {
                continue;
            }
            let (ty, span) = (a.ty.clone(), a.span);
            let id = self.vars.alloc(sym("__elem_tmp"), ty.clone(), Mutability::Let, span);
            let value =
                std::mem::replace(a, IrExpr { kind: IrExprKind::Var { id }, ty: ty.clone(), span, def_id: None });
            binds.push(IrStmt { kind: IrStmtKind::Bind { var: id, mutability: Mutability::Let, ty, value }, span });
        }
        *self.changed = true;
        let (ty, span) = (e.ty.clone(), e.span);
        let lit = std::mem::take(e);
        *e = IrExpr { kind: IrExprKind::Block { stmts: binds, expr: Some(Box::new(lit)) }, ty, span, def_id: None };
        true
    }

    fn hoist_args_before_propagation(&mut self, e: &mut IrExpr) -> bool {
        let boxed = matches!(&e.kind, IrExprKind::Call { target: CallTarget::Named { name }, .. } if self.ctors.contains(name));
        let operands: Vec<&mut IrExpr> = match &mut e.kind {
            IrExprKind::Call { target, args, .. } => {
                let head = match target {
                    CallTarget::Method { object, .. } => Some(object.as_mut()),
                    _ => None,
                };
                head.into_iter().chain(args.iter_mut()).collect()
            }
            IrExprKind::RuntimeCall { args, .. } => args.iter_mut().collect(),
            _ => return false,
        };
        let Some(last) = operands.iter().rposition(|a| leaves_this_frame(a)) else { return false };
        let stays = |a: &IrExpr| {
            is_plain_read(a)
                || matches!(
                    a.kind,
                    IrExprKind::OptionNone
                        | IrExprKind::EmptyMap
                        | IrExprKind::FnRef { .. }
                        | IrExprKind::Lambda { .. }
                        | IrExprKind::ClosureCreate { .. }
                )
        };
        if !boxed && !operands[..last].iter().any(|a| bindable_ty(&a.ty)) {
            return false;
        }
        let mut binds = Vec::new();
        for a in operands.into_iter().take(last + 1) {
            if stays(a) {
                continue;
            }
            let (ty, span) = (a.ty.clone(), a.span);
            let id = self.vars.alloc(sym("__arg_tmp"), ty.clone(), Mutability::Let, span);
            let value =
                std::mem::replace(a, IrExpr { kind: IrExprKind::Var { id }, ty: ty.clone(), span, def_id: None });
            binds.push(IrStmt { kind: IrStmtKind::Bind { var: id, mutability: Mutability::Let, ty, value }, span });
        }
        *self.changed = true;
        let (ty, span) = (e.ty.clone(), e.span);
        let call = std::mem::take(e);
        *e = IrExpr { kind: IrExprKind::Block { stmts: binds, expr: Some(Box::new(call)) }, ty, span, def_id: None };
        true
    }

    fn walk_with_tail(&mut self, e: &mut IrExpr, tail: bool) {
        match &mut e.kind {
            IrExprKind::Lambda { body, .. } => self.visit_with_tail(body, true),
            IrExprKind::ResultOk { expr } => self.visit_with_tail(expr, tail),
            IrExprKind::Block { stmts, expr } => {
                for stmt in stmts { self.visit_stmt_mut(stmt); }
                if let Some(expr) = expr { self.visit_with_tail(expr, tail); }
            }
            IrExprKind::If { cond, then, else_ } => {
                self.visit_expr_mut(cond);
                self.visit_with_tail(then, tail);
                self.visit_with_tail(else_, tail);
            }
            IrExprKind::Match { subject, arms } => {
                self.visit_expr_mut(subject);
                for arm in arms {
                    self.visit_pattern_mut(&mut arm.pattern);
                    if let Some(guard) = &mut arm.guard { self.visit_expr_mut(guard); }
                    self.visit_with_tail(&mut arm.body, tail);
                }
            }
            _ => walk_expr_mut(self, e),
        }
    }
}

fn unwrap_operand_unnamed(e: &IrExpr) -> bool {
    let (IrExprKind::Try { expr } | IrExprKind::Unwrap { expr }) = &e.kind else {
        return false;
    };
    match &expr.kind {
        IrExprKind::Var { .. }
        | IrExprKind::Call { .. }
        | IrExprKind::ResultErr { .. }
        | IrExprKind::ResultOk { .. }
        | IrExprKind::OptionSome { .. } => false,
        IrExprKind::If { .. } | IrExprKind::Match { .. } | IrExprKind::Block { .. } => {
            !crate::witness_unwrap::owned_carrier_leaves(expr)
        }
        _ => true,
    }
}

fn is_born_here(e: &IrExpr) -> bool {
    matches!(
        &e.kind,
        IrExprKind::List { .. } | IrExprKind::StringInterp { .. } | IrExprKind::BinOp { .. }
    ) || is_constructed_here(e)
        || unwrap_or_joins_owned(e)
        || matches!(&e.kind, IrExprKind::ToOption { .. })
        || matches!(&e.kind, IrExprKind::Match { .. } | IrExprKind::If { .. })
}

fn is_constructed_here(e: &IrExpr) -> bool {
    matches!(
        &e.kind,
        IrExprKind::Tuple { .. }
            | IrExprKind::Fan { .. }
            | IrExprKind::Record { .. }
            | IrExprKind::SpreadRecord { .. }
            | IrExprKind::OptionSome { .. }
            | IrExprKind::ResultOk { .. }
            | IrExprKind::ResultErr { .. }
            | IrExprKind::MapLiteral { .. }
            | IrExprKind::EmptyMap
    )
}

pub(crate) fn unwrap_or_joins_owned(e: &IrExpr) -> bool {
    match &e.kind {
        IrExprKind::UnwrapOr { fallback, .. } => {
            !matches!(fallback.kind, IrExprKind::Var { .. } | IrExprKind::LitStr { .. })
        }
        _ => false,
    }
}

fn fold_int_display_parts(parts: &mut [almide_ir::IrStringPart], changed: &mut bool) {
    for p in parts.iter_mut() {
        let almide_ir::IrStringPart::Expr { expr } = p else { continue };
        let IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. } = &mut expr.kind else {
            continue;
        };
        if module.as_str() == "int" && func.as_str() == "to_string" && args.len() == 1 && args[0].ty == Ty::Int {
            let x = args.pop().expect("one arg");
            *expr = x;
            *changed = true;
        }
    }
}

fn fold_step_call(value: &IrExpr, var: almide_ir::VarId) -> Option<()> {
    let expr = match &value.kind {
        IrExprKind::Try { expr } | IrExprKind::Unwrap { expr } => expr,
        IrExprKind::UnwrapOr { expr, fallback }
            if matches!(expr.ty, Ty::Applied(TypeConstructorId::Result, _))
                && !crate::rc_ownership::rc_mentions_var(fallback, var) =>
        {
            expr
        }
        _ => return None,
    };
    let IrExprKind::Call { args, .. } = &expr.kind else { return None };
    args.iter().any(|a| matches!(a.kind, IrExprKind::Var { id } if id == var)).then_some(())
}

impl IrMutVisitor for Binder<'_> {
    fn visit_stmt_mut(&mut self, s: &mut IrStmt) {
        if let IrStmtKind::Assign { var, value } = &mut s.kind
            && fold_step_call(value, *var).is_some()
        {
            match &mut value.kind {
                IrExprKind::Try { expr } | IrExprKind::Unwrap { expr } => self.visit_expr_mut(expr),
                IrExprKind::UnwrapOr { expr, fallback } => {
                    self.visit_expr_mut(expr);
                    self.visit_expr_mut(fallback);
                }
                _ => unreachable!("fold_step_call matched an extraction"),
            }
            return;
        }
        walk_stmt_mut(self, s);
    }

    fn visit_expr_mut(&mut self, e: &mut IrExpr) {
        let tail = self.tail;
        self.tail = false;
        self.walk_with_tail(e, tail);
        self.tail = tail;
        let unnamed_carrier = unwrap_operand_unnamed(e);
        if tail && matches!(e.kind, IrExprKind::Try { .. } | IrExprKind::Unwrap { .. }) && !unnamed_carrier {
            return;
        }
        if self.hoist_propagating_elements(e) {
            return;
        }
        if self.hoist_args_before_propagation(e) {
            return;
        }
        match &mut e.kind {
            IrExprKind::Block { stmts, .. } | IrExprKind::While { body: stmts, .. } => {
                self.name_destructure_subjects(stmts);
                self.hoist_propagating_map_values(stmts);
                return;
            }
            IrExprKind::ForIn { body, .. } => {
                self.name_destructure_subjects(body);
                self.hoist_propagating_map_values(body);
            }
            _ => {}
        }
        if let IrExprKind::StringInterp { parts } = &mut e.kind {
            fold_int_display_parts(parts, self.changed);
        }
        let projection = matches!(
            e.kind,
            IrExprKind::Member { .. } | IrExprKind::TupleIndex { .. } | IrExprKind::OptionalChain { .. }
        );
        let unboxes = matches!(e.kind, IrExprKind::Try { .. } | IrExprKind::Unwrap { .. });
        let rootless = matches!(e.kind, IrExprKind::Member { .. } | IrExprKind::TupleIndex { .. })
            && !crate::witness_unwrap::slot_read_of_var(e);
        let operands: Vec<&mut IrExpr> = match &mut e.kind {
            IrExprKind::BinOp { left, right, .. } => vec![left.as_mut(), right.as_mut()],
            IrExprKind::ForIn { iterable, .. } => vec![iterable.as_mut()],
            IrExprKind::Match { subject, .. } => vec![subject.as_mut()],
            IrExprKind::Try { expr } | IrExprKind::Unwrap { expr }
            | IrExprKind::UnwrapOr { expr, .. }
                if matches!(expr.ty, Ty::Applied(TypeConstructorId::Result | TypeConstructorId::Option, _)) =>
            {
                vec![expr.as_mut()]
            }
            IrExprKind::IndexAccess { object, .. } => vec![object.as_mut()],
            IrExprKind::Member { object, .. } | IrExprKind::TupleIndex { object, .. } => vec![object.as_mut()],
            IrExprKind::OptionalChain { expr, .. } => vec![expr.as_mut()],
            IrExprKind::Call { target, args, .. } if is_address_source(target, self.yielders) => {
                args.iter_mut().collect()
            }
            IrExprKind::StringInterp { parts } => parts
                .iter_mut()
                .filter_map(|p| match p {
                    almide_ir::IrStringPart::Expr { expr } => Some(expr),
                    almide_ir::IrStringPart::Lit { .. } => None,
                })
                .collect(),
            _ => return,
        };
        let mut named: Vec<bool> = operands
            .iter()
            .map(|a| {
                let core = tail_of(a);
                let produced = if projection {
                    rootless
                        || unwrap_or_joins_owned(core)
                        || is_produced_by_call(core, false)
                        || is_constructed_here(core)
                } else {
                    unnamed_carrier
                        || is_produced_by_call(core, unboxes)
                        || (is_born_here(core) && !(unboxes && is_constructed_here(core)))
                };
                bindable_ty(&a.ty) && produced
            })
            .collect();
        if !projection
            && let Some(last) = operands.iter().rposition(|a| {
                bindable_ty(&a.ty) && matches!(tail_of(a).kind, IrExprKind::Try { .. } | IrExprKind::Unwrap { .. })
            })
        {
            named[last] = true;
            for (i, a) in operands.iter().enumerate().take(last) {
                if !is_literal(a) {
                    named[i] = true;
                }
            }
        }
        if !projection && let Some(last) = named.iter().rposition(|n| *n) {
            for (i, a) in operands.iter().enumerate().take(last) {
                if !is_plain_read(a) {
                    named[i] = true;
                }
            }
        }
        let mut binds: Vec<IrStmt> = Vec::new();
        for (a, name) in operands.into_iter().zip(named) {
            if !name {
                continue;
            }
            let ty = a.ty.clone();
            let span = a.span;
            let id = self.vars.alloc(sym("__arg_tmp"), ty.clone(), Mutability::Let, span);
            let value = std::mem::replace(
                a,
                IrExpr { kind: IrExprKind::Var { id }, ty: ty.clone(), span, def_id: None },
            );
            binds.push(IrStmt {
                kind: IrStmtKind::Bind { var: id, mutability: Mutability::Let, ty, value },
                span,
            });
        }
        if binds.is_empty() {
            return;
        }
        *self.changed = true;
        let ty = e.ty.clone();
        let span = e.span;
        let call = std::mem::take(e);
        *e = IrExpr {
            kind: IrExprKind::Block { stmts: binds, expr: Some(Box::new(call)) },
            ty,
            span,
            def_id: None,
        };
    }
}
