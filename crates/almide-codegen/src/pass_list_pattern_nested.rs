use std::collections::{HashMap, HashSet};
use almide_ir::*;
use almide_lang::types::{Ty, TypeConstructorId, VariantPayload};
use almide_base::intern::Sym;

pub(crate) fn with_subject(
    subject: IrExpr,
    cx: &mut Cx<'_>,
    lower: impl FnOnce(IrExpr, &mut Cx<'_>) -> IrExpr,
) -> IrExpr {
    if matches!(subject.kind, IrExprKind::Var { .. }) { return lower(subject, cx); }
    let ty = subject.ty.clone();
    let span = subject.span;
    let var = cx.vars.alloc_fresh("list_pattern_subject", ty.clone(), Mutability::Let, None);
    let body = lower(IrExpr { kind: IrExprKind::Var { id: var }, ty: ty.clone(), span, def_id: None }, cx);
    let result_ty = body.ty.clone();
    IrExpr {
        kind: IrExprKind::Block {
            stmts: vec![IrStmt { kind: IrStmtKind::Bind { var, mutability: Mutability::Let, ty, value: subject }, span }],
            expr: Some(Box::new(body)),
        },
        ty: result_ty, span, def_id: None,
    }
}

#[derive(Clone)]
struct CaseDecl {
    enum_name: String,
    generics: Vec<Sym>,
    payload: CasePayload,
}

#[derive(Clone)]
enum CasePayload {
    Tuple(Vec<Ty>),
    Record(Vec<(String, Ty)>),
    Unit,
}

#[derive(Default)]
pub(crate) struct CaseTable {
    by_ctor: HashMap<String, Vec<CaseDecl>>,
    enum_cases: HashMap<String, Vec<String>>,
}

fn bare(name: &str) -> &str {
    name.rsplit('.').next().unwrap_or(name)
}

fn instantiate(ty: &Ty, bindings: &HashMap<Sym, Ty>) -> Ty {
    match ty {
        Ty::TypeVar(name) => bindings.get(name).cloned().unwrap_or_else(|| ty.clone()),
        Ty::Named(name, args) if args.is_empty() => bindings.get(name).cloned().unwrap_or_else(|| ty.clone()),
        _ => ty.map_children(&|child| instantiate(child, bindings)),
    }
}

impl CaseTable {
    pub(crate) fn from_program(program: &IrProgram) -> Self {
        let mut t = CaseTable::default();
        let decls = program.type_decls.iter().chain(program.modules.iter().flat_map(|m| m.type_decls.iter()));
        for td in decls {
            let enum_name = bare(td.name.as_str()).to_string();
            let generics: Vec<Sym> = td.generics.iter().flatten().map(|g| g.name).collect();
            if let IrTypeDeclKind::Record { fields } = &td.kind {
                t.enum_cases.insert(enum_name.clone(), vec![enum_name.clone()]);
                let payload = CasePayload::Record(fields.iter().map(|f| (f.name.as_str().to_string(), f.ty.clone())).collect());
                t.by_ctor.entry(enum_name.clone()).or_default().push(CaseDecl { enum_name, generics, payload });
                continue;
            }
            let IrTypeDeclKind::Variant { cases, .. } = &td.kind else { continue };
            t.enum_cases.insert(enum_name.clone(), cases.iter().map(|c| c.name.as_str().to_string()).collect());
            for c in cases {
                let payload = match &c.kind {
                    IrVariantKind::Unit => CasePayload::Unit,
                    IrVariantKind::Tuple { fields } => CasePayload::Tuple(fields.clone()),
                    IrVariantKind::Record { fields } => CasePayload::Record(
                        fields.iter().map(|f| (f.name.as_str().to_string(), f.ty.clone())).collect()),
                };
                t.by_ctor.entry(c.name.as_str().to_string()).or_default()
                    .push(CaseDecl { enum_name: enum_name.clone(), generics: generics.clone(), payload });
            }
        }
        t
    }

    fn case(&self, ty: &Ty, ctor: &str) -> Option<(&CaseDecl, Vec<Ty>)> {
        let found = self.by_ctor.get(bare(ctor))?;
        match ty {
            Ty::Named(n, args) => found.iter()
                .find(|c| c.enum_name == bare(n.as_str()))
                .or_else(|| (found.len() == 1).then(|| &found[0]))
                .map(|c| (c, args.to_vec())),
            _ => (found.len() == 1).then(|| (&found[0], Vec::new())),
        }
    }

    fn field_ty(&self, ty: &Ty, ctor: &str, field: &str) -> Option<Ty> {
        if let Ty::Variant { cases, .. } = ty {
            let case = cases.iter().find(|c| c.name.as_str() == bare(ctor))?;
            return match &case.payload {
                VariantPayload::Tuple(fs) => field.parse::<usize>().ok().and_then(|i| fs.get(i).cloned()),
                VariantPayload::Record(fs) => fs.iter().find(|(n, _)| n.as_str() == field).map(|(_, t)| t.clone()),
                VariantPayload::Unit => None,
            };
        }
        if let Ty::Record { fields } | Ty::OpenRecord { fields } = ty {
            return fields.iter().find(|(n, _)| n.as_str() == field).map(|(_, t)| t.clone());
        }
        let (case, args) = self.case(ty, ctor)?;
        let declared = match &case.payload {
            CasePayload::Tuple(fs) => field.parse::<usize>().ok().and_then(|i| fs.get(i).cloned()),
            CasePayload::Record(fs) => fs.iter().find(|(n, _)| n == field).map(|(_, t)| t.clone()),
            CasePayload::Unit => None,
        }?;
        let bindings: HashMap<Sym, Ty> = case.generics.iter().copied().zip(args).collect();
        Some(instantiate(&declared, &bindings))
    }

    fn is_sole_case(&self, ctor: &str) -> bool {
        self.by_ctor.get(bare(ctor)).is_some_and(|found| found.len() == 1
            && self.enum_cases.get(&found[0].enum_name).is_some_and(|cs| cs.len() == 1))
    }
}

pub(crate) struct Cx<'a> {
    pub(crate) vars: &'a mut VarTable,
    pub(crate) cases: &'a CaseTable,
}

pub(crate) fn is_list_at_top(p: &IrPattern) -> bool {
    match p {
        IrPattern::List { .. } => true,
        IrPattern::As { inner, .. } => matches!(inner.as_ref(), IrPattern::List { .. }),
        IrPattern::Tuple { elements } => elements.iter().any(|e| matches!(e, IrPattern::List { .. })),
        _ => false,
    }
}

fn applied_arg(ty: &Ty, i: usize) -> Ty {
    match ty {
        Ty::Applied(_, args) => args.get(i).cloned().unwrap_or(Ty::Unknown),
        Ty::Tuple(elems) => elems.get(i).cloned().unwrap_or(Ty::Unknown),
        _ => Ty::Unknown,
    }
}

fn list_ty_from_binders(elements: &[IrPattern], rest: Option<&IrPattern>) -> Ty {
    if let Some(IrPattern::Bind { ty, .. }) = rest {
        return ty.clone();
    }
    elements.iter().find_map(|e| match e {
        IrPattern::Bind { ty, .. } | IrPattern::As { ty, .. } => Some(ty.clone()),
        _ => None,
    }).map_or(Ty::Unknown, |t| Ty::Applied(TypeConstructorId::List, vec![t].into()))
}

#[derive(Default)]
struct Pulled {
    reads: Vec<IrExpr>,
    lists: Vec<IrPattern>,
}

fn pull_lists(pat: &IrPattern, ty: &Ty, cx: &mut Cx, out: &mut Pulled) -> IrPattern {
    if !super::pass_list_pattern::pattern_contains_list(pat) {
        return pat.clone();
    }
    match pat {
        IrPattern::List { elements, rest } => {
            let list_ty = match ty {
                Ty::Applied(TypeConstructorId::List, _) => ty.clone(),
                _ => list_ty_from_binders(elements, rest.as_deref()),
            };
            let var = cx.vars.alloc_fresh("__lp", list_ty.clone(), Mutability::Let, None);
            out.reads.push(IrExpr { kind: IrExprKind::Var { id: var }, ty: list_ty.clone(), span: None, def_id: None });
            out.lists.push(pat.clone());
            IrPattern::Bind { var, ty: list_ty }
        }
        IrPattern::As { var, ty: as_ty, inner } => IrPattern::As {
            var: *var, ty: as_ty.clone(), inner: Box::new(pull_lists(inner, ty, cx, out)),
        },
        IrPattern::Some { inner } => IrPattern::Some { inner: Box::new(pull_lists(inner, &applied_arg(ty, 0), cx, out)) },
        IrPattern::Ok { inner } => IrPattern::Ok { inner: Box::new(pull_lists(inner, &applied_arg(ty, 0), cx, out)) },
        IrPattern::Err { inner } => IrPattern::Err { inner: Box::new(pull_lists(inner, &applied_arg(ty, 1), cx, out)) },
        IrPattern::Tuple { elements } => IrPattern::Tuple {
            elements: elements.iter().enumerate().map(|(i, e)| pull_lists(e, &applied_arg(ty, i), cx, out)).collect(),
        },
        IrPattern::Constructor { name, args } => IrPattern::Constructor {
            name: name.clone(),
            args: args.iter().enumerate().map(|(i, a)| {
                let fty = cx.cases.field_ty(ty, name, &i.to_string()).unwrap_or(Ty::Unknown);
                pull_lists(a, &fty, cx, out)
            }).collect(),
        },
        IrPattern::RecordPattern { name, fields, rest } => IrPattern::RecordPattern {
            name: name.clone(),
            rest: *rest,
            fields: fields.iter().map(|f| IrFieldPattern {
                name: f.name.clone(),
                pattern: f.pattern.as_ref().map(|p| {
                    let fty = cx.cases.field_ty(ty, name, &f.name).unwrap_or(Ty::Unknown);
                    pull_lists(p, &fty, cx, out)
                }),
            }).collect(),
        },
        other => other.clone(),
    }
}

fn keep_binders(pat: &IrPattern, keep: &HashSet<VarId>) -> IrPattern {
    let k = |p: &IrPattern| keep_binders(p, keep);
    match pat {
        IrPattern::Bind { var, .. } if !keep.contains(var) => IrPattern::Wildcard,
        IrPattern::As { var, inner, .. } if !keep.contains(var) => k(inner),
        IrPattern::As { var, ty, inner } => IrPattern::As { var: *var, ty: ty.clone(), inner: Box::new(k(inner)) },
        IrPattern::Some { inner } => IrPattern::Some { inner: Box::new(k(inner)) },
        IrPattern::Ok { inner } => IrPattern::Ok { inner: Box::new(k(inner)) },
        IrPattern::Err { inner } => IrPattern::Err { inner: Box::new(k(inner)) },
        IrPattern::Tuple { elements } => IrPattern::Tuple { elements: elements.iter().map(k).collect() },
        IrPattern::Constructor { name, args } => IrPattern::Constructor { name: name.clone(), args: args.iter().map(k).collect() },
        IrPattern::List { elements, rest } => IrPattern::List {
            elements: elements.iter().map(k).collect(),
            rest: rest.as_ref().map(|r| Box::new(k(r))),
        },
        IrPattern::RecordPattern { name, fields, rest } => IrPattern::RecordPattern {
            name: name.clone(),
            rest: *rest,
            fields: fields.iter().map(|f| IrFieldPattern {
                name: f.name.clone(),
                pattern: f.pattern.as_ref().map(k),
            }).collect(),
        },
        other => other.clone(),
    }
}

fn bool_lit(value: bool) -> IrExpr {
    IrExpr { kind: IrExprKind::LitBool { value }, ty: Ty::Bool, span: None, def_id: None }
}

fn two_arm_match(subject: IrExpr, first: IrMatchArm, rest: IrExpr, ty: &Ty) -> IrExpr {
    IrExpr {
        kind: IrExprKind::Match {
            subject: Box::new(subject),
            arms: vec![first, IrMatchArm { pattern: IrPattern::Wildcard, guard: None, body: rest }],
        },
        ty: ty.clone(),
        span: None, def_id: None,
    }
}

fn simplify_bool(e: IrExpr) -> IrExpr {
    let lit = |e: &IrExpr, v: bool| matches!(e.kind, IrExprKind::LitBool { value } if value == v);
    match e.kind {
        IrExprKind::If { cond, then, else_ } if lit(&then, true) && lit(&else_, false) => *cond,
        IrExprKind::Block { stmts, expr: Some(tail) } => IrExpr {
            kind: IrExprKind::Block { stmts, expr: Some(Box::new(simplify_bool(*tail))) },
            ..e
        },
        kind => IrExpr { kind, ..e },
    }
}

fn rewrite_arm(arm: IrMatchArm, subject_ty: &Ty, result_ty: &Ty, cx: &mut Cx) -> IrMatchArm {
    let mut pulled = Pulled::default();
    let outer = pull_lists(&arm.pattern, subject_ty, cx, &mut pulled);
    let (test_subject, test_pat) = if pulled.reads.len() == 1 {
        (pulled.reads.remove(0), pulled.lists.remove(0))
    } else {
        let tys = pulled.reads.iter().map(|e| e.ty.clone()).collect();
        (
            IrExpr { kind: IrExprKind::Tuple { elements: pulled.reads }, ty: Ty::Tuple(tys), span: None, def_id: None },
            IrPattern::Tuple { elements: pulled.lists },
        )
    };
    let read: HashSet<VarId> = arm.guard.as_ref()
        .map(|g| almide_ir::free_vars::free_vars(g, &HashSet::new()).into_iter().collect())
        .unwrap_or_default();
    let shape = IrMatchArm { pattern: keep_binders(&test_pat, &read), guard: arm.guard, body: bool_lit(true) };
    let guard = two_arm_match(test_subject.clone(), shape, bool_lit(false), &Ty::Bool);
    let taken = IrMatchArm { pattern: test_pat, guard: None, body: arm.body };
    let body = two_arm_match(test_subject, taken, super::pass_list_pattern::fell_through_every_arm(result_ty), result_ty);
    IrMatchArm {
        pattern: outer,
        guard: Some(simplify_bool(super::pass_list_pattern::rewrite_expr(guard, cx).0)),
        body: super::pass_list_pattern::rewrite_expr(body, cx).0,
    }
}

fn irrefutable(p: &IrPattern, cases: &CaseTable) -> bool {
    match p {
        IrPattern::Wildcard | IrPattern::Bind { .. } => true,
        IrPattern::As { inner, .. } => irrefutable(inner, cases),
        IrPattern::Tuple { elements } => elements.iter().all(|e| irrefutable(e, cases)),
        IrPattern::Constructor { name, args } => cases.is_sole_case(name) && args.iter().all(|a| irrefutable(a, cases)),
        IrPattern::RecordPattern { name, fields, .. } => cases.is_sole_case(name)
            && fields.iter().all(|f| f.pattern.as_ref().is_none_or(|p| irrefutable(p, cases))),
        _ => false,
    }
}

fn unguarded_cover(arms: &[IrMatchArm], cases: &CaseTable) -> bool {
    let rows: Vec<&IrPattern> = arms.iter().filter(|a| a.guard.is_none()).map(|a| &a.pattern).collect();
    if rows.iter().any(|p| irrefutable(p, cases)) {
        return true;
    }
    let mut seen: HashSet<String> = HashSet::new();
    for p in &rows {
        let tag = match p {
            IrPattern::Constructor { name, args } if args.iter().all(|a| irrefutable(a, cases)) => bare(name).to_string(),
            IrPattern::RecordPattern { name, fields, .. }
                if fields.iter().all(|f| f.pattern.as_ref().is_none_or(|p| irrefutable(p, cases))) => bare(name).to_string(),
            IrPattern::Some { inner } if irrefutable(inner, cases) => "some".into(),
            IrPattern::None => "none".into(),
            IrPattern::Ok { inner } if irrefutable(inner, cases) => "ok".into(),
            IrPattern::Err { inner } if irrefutable(inner, cases) => "err".into(),
            IrPattern::Literal { expr } => match expr.kind {
                IrExprKind::LitBool { value } => value.to_string(),
                _ => continue,
            },
            _ => continue,
        };
        seen.insert(tag);
    }
    let all = |tags: &[&str]| tags.iter().all(|t| seen.contains(*t));
    if all(&["some", "none"]) || all(&["ok", "err"]) || all(&["true", "false"]) {
        return true;
    }
    seen.iter().next().and_then(|t| cases.by_ctor.get(t)).is_some_and(|found| found.iter().any(|c| {
        cases.enum_cases.get(&c.enum_name).is_some_and(|all_cases| all_cases.iter().all(|n| seen.contains(n)))
    }))
}

pub(crate) fn lower_in_place(subject: IrExpr, arms: Vec<IrMatchArm>, result_ty: &Ty, cx: &mut Cx) -> IrExprKind {
    let subject_ty = subject.ty.clone();
    let rewrote = arms.iter().any(|a| super::pass_list_pattern::pattern_contains_list(&a.pattern));
    let mut arms: Vec<IrMatchArm> = arms.into_iter().map(|arm| {
        if super::pass_list_pattern::pattern_contains_list(&arm.pattern) {
            rewrite_arm(arm, &subject_ty, result_ty, cx)
        } else {
            arm
        }
    }).collect();
    if rewrote && !unguarded_cover(&arms, cx.cases) {
        arms.push(IrMatchArm {
            pattern: IrPattern::Wildcard,
            guard: None,
            body: super::pass_list_pattern::fell_through_every_arm(result_ty),
        });
    }
    IrExprKind::Match { subject: Box::new(subject), arms }
}
