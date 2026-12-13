use almide_ir::*;
use almide_lang::types::{Ty, TypeConstructorId};
use almide_base::intern::sym;
use super::pass::{NanoPass, PassResult, Target};
use super::pass_list_pattern_nested::{CaseTable, Cx, is_list_at_top, lower_in_place};

#[derive(Debug)]
pub struct ListPatternLoweringPass;

impl NanoPass for ListPatternLoweringPass {
    fn name(&self) -> &str { "ListPatternLowering" }
    fn targets(&self) -> Option<Vec<Target>> { None }

    fn run_before(&self) -> Vec<&'static str> { vec!["LambdaTypeResolve", "ConcretizeTypes"] }
    fn postconditions(&self) -> Vec<super::pass::Postcondition> {
        vec![super::pass::Postcondition::NoPatternKind("List")]
    }

    fn run(&self, mut program: IrProgram, _target: Target) -> PassResult {
        let mut changed = false;
        let cases = CaseTable::from_program(&program);
        let IrProgram { functions, top_lets, modules, var_table, .. } = &mut program;
        let cx = &mut Cx { vars: var_table, cases: &cases };
        let bodies = functions.iter_mut().map(|f| &mut f.body)
            .chain(top_lets.iter_mut().map(|tl| &mut tl.value))
            .chain(modules.iter_mut().flat_map(|m| m.functions.iter_mut().map(|f| &mut f.body)
                .chain(m.top_lets.iter_mut().map(|tl| &mut tl.value))));
        for body in bodies {
            let (b, c) = rewrite_expr(std::mem::take(body), cx);
            *body = b;
            changed |= c;
        }
        PassResult { program, changed }
    }
}

fn has_list_patterns(arms: &[IrMatchArm]) -> bool {
    arms.iter().any(|arm| pattern_contains_list(&arm.pattern))
}

pub(crate) fn pattern_contains_list(pat: &IrPattern) -> bool {
    match pat {
        IrPattern::List { .. } => true,
        IrPattern::Tuple { elements } => elements.iter().any(pattern_contains_list),
        IrPattern::Some { inner } | IrPattern::Ok { inner } | IrPattern::Err { inner }
        | IrPattern::As { inner, .. } => pattern_contains_list(inner),
        IrPattern::Constructor { args, .. } => args.iter().any(pattern_contains_list),
        IrPattern::RecordPattern { fields, .. } => fields.iter()
            .any(|f| f.pattern.as_ref().is_some_and(pattern_contains_list)),
        _ => false,
    }
}

pub(crate) fn rewrite_expr(expr: IrExpr, vt: &mut Cx<'_>) -> (IrExpr, bool) {
    let mut changed = false;
    let kind = match expr.kind {
        IrExprKind::Match { subject, arms } if has_list_patterns(&arms) => {
            let (subject, c1) = rewrite_expr(*subject, vt);
            changed |= c1;
            let arms: Vec<IrMatchArm> = arms.into_iter().map(|arm| {
                let (body, c) = rewrite_expr(arm.body, vt);
                changed |= c;
                let guard = arm.guard.map(|g| { let (g2, c) = rewrite_expr(g, vt); changed |= c; g2 });
                IrMatchArm { pattern: arm.pattern, guard, body }
            }).collect();
            changed = true;
            if arms.iter().any(|a| is_list_at_top(&a.pattern)) {
                lower_list_match(subject, arms, &expr.ty, vt)
            } else {
                lower_in_place(subject, arms, &expr.ty, vt)
            }
        }
        IrExprKind::Match { subject, arms } => {
            let (subject, c1) = rewrite_expr(*subject, vt);
            changed |= c1;
            let arms: Vec<IrMatchArm> = arms.into_iter().map(|arm| {
                let (body, c) = rewrite_expr(arm.body, vt);
                changed |= c;
                let guard = arm.guard.map(|g| { let (g2, c) = rewrite_expr(g, vt); changed |= c; g2 });
                IrMatchArm { pattern: arm.pattern, guard, body }
            }).collect();
            IrExprKind::Match { subject: Box::new(subject), arms }
        }
        IrExprKind::If { cond, then, else_ } => {
            let (c, c1) = rewrite_expr(*cond, vt); changed |= c1;
            let (t, c2) = rewrite_expr(*then, vt); changed |= c2;
            let (e, c3) = rewrite_expr(*else_, vt); changed |= c3;
            IrExprKind::If { cond: Box::new(c), then: Box::new(t), else_: Box::new(e) }
        }
        IrExprKind::Block { stmts, expr: e } => {
            let stmts = rewrite_stmts(stmts, vt, &mut changed);
            let e = e.map(|e| { let (r, c) = rewrite_expr(*e, vt); changed |= c; Box::new(r) });
            IrExprKind::Block { stmts, expr: e }
        }
        IrExprKind::Lambda { params, body, lambda_id } => {
            let (b, c) = rewrite_expr(*body, vt); changed |= c;
            IrExprKind::Lambda { params, body: Box::new(b), lambda_id }
        }
        IrExprKind::Call { target, args, type_args } => {
            let args = args.into_iter().map(|a| { let (r, c) = rewrite_expr(a, vt); changed |= c; r }).collect();
            IrExprKind::Call { target, args, type_args }
        }
        IrExprKind::ForIn { var, var_tuple, iterable, body } => {
            let (it, c1) = rewrite_expr(*iterable, vt); changed |= c1;
            let body = rewrite_stmts(body, vt, &mut changed);
            IrExprKind::ForIn { var, var_tuple, iterable: Box::new(it), body }
        }
        IrExprKind::While { cond, body } => {
            let (c, c1) = rewrite_expr(*cond, vt); changed |= c1;
            let body = rewrite_stmts(body, vt, &mut changed);
            IrExprKind::While { cond: Box::new(c), body }
        }
        other => {
            let mapped = IrExpr { kind: other, ty: expr.ty, span: expr.span, def_id: None }
                .map_children(&mut |e| { let (r, c) = rewrite_expr(e, vt); changed |= c; r });
            return (mapped, changed);
        }
    };
    (IrExpr { kind, ty: expr.ty, span: expr.span, def_id: None }, changed)
}

fn rewrite_stmts(stmts: Vec<IrStmt>, vt: &mut Cx<'_>, changed: &mut bool) -> Vec<IrStmt> {
    stmts.into_iter().map(|s| {
        let kind = match s.kind {
            IrStmtKind::Bind { var, mutability, ty, value } => {
                let (v, c) = rewrite_expr(value, vt); *changed |= c;
                IrStmtKind::Bind { var, mutability, ty, value: v }
            }
            IrStmtKind::Assign { var, value } => {
                let (v, c) = rewrite_expr(value, vt); *changed |= c;
                IrStmtKind::Assign { var, value: v }
            }
            IrStmtKind::Expr { expr } => {
                let (e, c) = rewrite_expr(expr, vt); *changed |= c;
                IrStmtKind::Expr { expr: e }
            }
            IrStmtKind::Guard { cond, else_ } => {
                let (c, c1) = rewrite_expr(cond, vt); *changed |= c1;
                let (e, c2) = rewrite_expr(else_, vt); *changed |= c2;
                IrStmtKind::Guard { cond: c, else_: e }
            }
            other => return IrStmt { kind: other, span: s.span }
                .map_exprs(&mut |e| { let (r, c) = rewrite_expr(e, vt); *changed |= c; r }),
        };
        IrStmt { kind, span: s.span }
    }).collect()
}

fn lower_list_match(subject: IrExpr, arms: Vec<IrMatchArm>, result_ty: &Ty, _vt: &mut Cx<'_>) -> IrExprKind {
    super::pass_list_pattern_nested::with_subject(subject, _vt,
        |s, vt| build_list_if_chain(&s, &arms, result_ty, vt, 0, usize::MAX)).kind
}

fn build_list_if_chain_list_pattern(
    subject: &IrExpr,
    arm: &IrMatchArm,
    rest: &[IrMatchArm],
    result_ty: &Ty,
    vt: &mut Cx<'_>,
    covered_below: usize,
    rest_from: usize,
) -> IrExpr {
    let IrPattern::List { elements, rest: rest_slot } = &arm.pattern else {
        unreachable!("dispatched on IrPattern::List");
    };
    let elements: &[IrPattern] = elements;
    let rest_pat: Option<&IrPattern> = rest_slot.as_deref();
    let irrefutable_elems = elements.iter().all(elem_is_irrefutable);
    let advances = arm.guard.is_none() && irrefutable_elems;
    let covered_next = if advances && rest_pat.is_none() && elements.len() == covered_below {
        covered_below + 1
    } else {
        covered_below
    };
    let rest_from_next = if advances && rest_pat.is_some() {
        rest_from.min(elements.len())
    } else {
        rest_from
    };
    let terminal = advances
        && ((rest_pat.is_some() && elements.len() <= covered_below)
            || (rest_pat.is_none()
                && elements.len() == covered_below
                && rest_from == covered_below + 1));
    if terminal {
        let mut stmts = terminal_rest_binds(subject, elements, rest_pat, vt);
        return if stmts.is_empty() {
            arm.body.clone()
        } else {
            let _ = &mut stmts;
            IrExpr {
                kind: IrExprKind::Block { stmts, expr: Some(Box::new(arm.body.clone())) },
                ty: result_ty.clone(),
                span: None, def_id: None,
            }
        };
    }
            let len_call = IrExpr {
                kind: IrExprKind::Call {
                    target: CallTarget::Module { module: sym("list"), func: sym("len"), def_id: None },
                    args: vec![subject.clone()],
                    type_args: vec![],
                },
                ty: Ty::Int,
                span: None, def_id: None,
            };
            let expected_len = IrExpr {
                kind: IrExprKind::LitInt { value: elements.len() as i64 },
                ty: Ty::Int,
                span: None, def_id: None,
            };
            let cond = IrExpr {
                kind: IrExprKind::BinOp {
                    op: if rest_pat.is_some() { BinOp::Gte } else { BinOp::Eq },
                    left: Box::new(len_call),
                    right: Box::new(expected_len),
                },
                ty: Ty::Bool,
                span: None, def_id: None,
            };

            let elem_ty = match &subject.ty {
                Ty::Applied(TypeConstructorId::List, args) if !args.is_empty() => args[0].clone(),
                _ => Ty::Unknown,
            };

            let mut stmts = Vec::new();
            let mut extra_conds: Vec<IrExpr> = Vec::new();
            let mut residual = Residual::default();
            for (i, elem_pat) in elements.iter().enumerate() {
                let index_expr = IrExpr {
                    kind: IrExprKind::IndexAccess {
                        object: Box::new(subject.clone()),
                        index: Box::new(IrExpr {
                            kind: IrExprKind::LitInt { value: i as i64 },
                            ty: Ty::Int,
                            span: None, def_id: None,
                        }),
                    },
                    ty: elem_ty.clone(),
                    span: None, def_id: None,
                };
                let (elem_pat, as_bind) = match elem_pat {
                    IrPattern::As { var, inner, .. } => (inner.as_ref(), Some(*var)),
                    p => (p, None),
                };
                if let Some(var) = as_bind {
                    stmts.push(IrStmt {
                        kind: IrStmtKind::Bind {
                            var,
                            mutability: Mutability::Let,
                            ty: elem_ty.clone(),
                            value: index_expr.clone(),
                        },
                        span: None,
                    });
                }
                match elem_pat {
                    p if elem_is_irrefutable(p) => {
                        bind_irrefutable_elem(p, index_expr, &elem_ty, &mut stmts);
                    }
                    IrPattern::Literal { expr: lit_expr } => {
                        extra_conds.push(IrExpr {
                            kind: IrExprKind::BinOp {
                                op: BinOp::Eq,
                                left: Box::new(index_expr),
                                right: Box::new(lit_expr.clone()),
                            },
                            ty: Ty::Bool,
                            span: None, def_id: None,
                        });
                    }
                    p => residual.push(index_expr, p.clone()),
                }
            }

            if let Some(IrPattern::Bind { var, .. }) = rest_pat {
                let drop_call = IrExpr {
                    kind: IrExprKind::Call {
                        target: CallTarget::Module { module: sym("list"), func: sym("drop"), def_id: None },
                        args: vec![
                            subject.clone(),
                            IrExpr {
                                kind: IrExprKind::LitInt { value: elements.len() as i64 },
                                ty: Ty::Int,
                                span: None, def_id: None,
                            },
                        ],
                        type_args: vec![],
                    },
                    ty: subject.ty.clone(),
                    span: None, def_id: None,
                };
                stmts.push(IrStmt {
                    kind: IrStmtKind::Bind {
                        var: *var,
                        mutability: Mutability::Let,
                        ty: subject.ty.clone(),
                        value: drop_call,
                    },
                    span: None,
                });
            }

            let mut combined_cond = cond;
            for ec in extra_conds {
                combined_cond = IrExpr {
                    kind: IrExprKind::BinOp {
                        op: BinOp::And,
                        left: Box::new(combined_cond),
                        right: Box::new(ec),
                    },
                    ty: Ty::Bool,
                    span: None, def_id: None,
                };
            }

            let then_body = if !residual.is_empty() {
                let fallthrough = build_list_if_chain(subject, rest, result_ty, vt, covered_next, rest_from_next);
                let tested = residual.into_match(arm, fallthrough, result_ty, vt);
                if stmts.is_empty() {
                    tested
                } else {
                    IrExpr {
                        kind: IrExprKind::Block { stmts, expr: Some(Box::new(tested)) },
                        ty: result_ty.clone(),
                        span: None, def_id: None,
                    }
                }
            } else if let Some(ref guard) = arm.guard {
                let else_body = build_list_if_chain(subject, rest, result_ty, vt, covered_next, rest_from_next);
                let guarded = IrExpr {
                    kind: IrExprKind::If {
                        cond: Box::new(guard.clone()),
                        then: Box::new(arm.body.clone()),
                        else_: Box::new(else_body),
                    },
                    ty: result_ty.clone(),
                    span: None, def_id: None,
                };
                if stmts.is_empty() {
                    guarded
                } else {
                    IrExpr {
                        kind: IrExprKind::Block {
                            stmts,
                            expr: Some(Box::new(guarded)),
                        },
                        ty: result_ty.clone(),
                        span: None, def_id: None,
                    }
                }
            } else if stmts.is_empty() {
                arm.body.clone()
            } else {
                IrExpr {
                    kind: IrExprKind::Block {
                        stmts,
                        expr: Some(Box::new(arm.body.clone())),
                    },
                    ty: result_ty.clone(),
                    span: None, def_id: None,
                }
            };

    let else_body = build_list_if_chain(subject, rest, result_ty, vt, covered_next, rest_from_next);
    IrExpr {
        kind: IrExprKind::If {
            cond: Box::new(combined_cond),
            then: Box::new(then_body),
            else_: Box::new(else_body),
        },
        ty: result_ty.clone(),
        span: None, def_id: None,
    }
}

fn process_tuple_element_pattern(
    subject: &IrExpr,
    elem_pat: &IrPattern,
    i: usize,
    tuple_tys: &[Ty],
    conds: &mut Vec<IrExpr>,
    stmts: &mut Vec<IrStmt>,
    residual: &mut Residual,
) {
    let elem_access = IrExpr {
        kind: IrExprKind::TupleIndex {
            object: Box::new(subject.clone()),
            index: i,
        },
        ty: tuple_tys.get(i).cloned().unwrap_or(Ty::Unknown),
        span: None, def_id: None,
    };
    match elem_pat {
        IrPattern::List { elements: list_elems, rest: rest_pat } => {
            let len_call = IrExpr {
                kind: IrExprKind::Call {
                    target: CallTarget::Module { module: sym("list"), func: sym("len"), def_id: None },
                    args: vec![elem_access.clone()],
                    type_args: vec![],
                },
                ty: Ty::Int,
                span: None, def_id: None,
            };
            conds.push(IrExpr {
                kind: IrExprKind::BinOp {
                    op: if rest_pat.is_some() { BinOp::Gte } else { BinOp::Eq },
                    left: Box::new(len_call),
                    right: Box::new(IrExpr {
                        kind: IrExprKind::LitInt { value: list_elems.len() as i64 },
                        ty: Ty::Int,
                        span: None, def_id: None,
                    }),
                },
                ty: Ty::Bool,
                span: None, def_id: None,
            });
            let inner_elem_ty = match tuple_tys.get(i) {
                Some(Ty::Applied(TypeConstructorId::List, args)) if !args.is_empty() => args[0].clone(),
                _ => Ty::Unknown,
            };
            for (j, lp) in list_elems.iter().enumerate() {
                let item = IrExpr {
                    kind: IrExprKind::IndexAccess {
                        object: Box::new(elem_access.clone()),
                        index: Box::new(IrExpr {
                            kind: IrExprKind::LitInt { value: j as i64 },
                            ty: Ty::Int,
                            span: None, def_id: None,
                        }),
                    },
                    ty: inner_elem_ty.clone(),
                    span: None, def_id: None,
                };
                if elem_is_irrefutable(lp) {
                    bind_irrefutable_elem(lp, item, &inner_elem_ty, stmts);
                } else {
                    residual.push(item, lp.clone());
                }
            }
            if let Some(r) = rest_pat
                && let IrPattern::Bind { var, .. } = r.as_ref()
            {
                    stmts.push(IrStmt {
                        kind: IrStmtKind::Bind {
                            var: *var,
                            mutability: Mutability::Let,
                            ty: elem_access.ty.clone(),
                            value: IrExpr {
                                kind: IrExprKind::Call {
                                    target: CallTarget::Module { module: sym("list"), func: sym("drop"), def_id: None },
                                    args: vec![
                                        elem_access.clone(),
                                        IrExpr {
                                            kind: IrExprKind::LitInt { value: list_elems.len() as i64 },
                                            ty: Ty::Int,
                                            span: None, def_id: None,
                                        },
                                    ],
                                    type_args: vec![],
                                },
                                ty: elem_access.ty.clone(),
                                span: None, def_id: None,
                            },
                        },
                        span: None,
                    });
            }
        }
        IrPattern::Bind { var, .. } => {
            stmts.push(IrStmt {
                kind: IrStmtKind::Bind {
                    var: *var,
                    mutability: Mutability::Let,
                    ty: tuple_tys.get(i).cloned().unwrap_or(Ty::Unknown),
                    value: elem_access,
                },
                span: None,
            });
        }
        IrPattern::Wildcard => {}
        other => residual.push(elem_access, other.clone()),
    }
}

#[derive(Default)]
struct Residual {
    exprs: Vec<IrExpr>,
    pats: Vec<IrPattern>,
}

impl Residual {
    fn push(&mut self, expr: IrExpr, pat: IrPattern) {
        self.exprs.push(expr);
        self.pats.push(pat);
    }

    fn is_empty(&self) -> bool {
        self.exprs.is_empty()
    }

    fn into_match(mut self, arm: &IrMatchArm, fallthrough: IrExpr, result_ty: &Ty, vt: &mut Cx<'_>) -> IrExpr {
        let (subject, pattern) = if self.exprs.len() == 1 {
            (self.exprs.remove(0), self.pats.remove(0))
        } else {
            let tys = self.exprs.iter().map(|e| e.ty.clone()).collect();
            (
                IrExpr { kind: IrExprKind::Tuple { elements: self.exprs }, ty: Ty::Tuple(tys), span: None, def_id: None },
                IrPattern::Tuple { elements: self.pats },
            )
        };
        let tested = IrExpr {
            kind: IrExprKind::Match {
                subject: Box::new(subject),
                arms: vec![
                    IrMatchArm { pattern, guard: arm.guard.clone(), body: arm.body.clone() },
                    IrMatchArm { pattern: IrPattern::Wildcard, guard: None, body: fallthrough },
                ],
            },
            ty: result_ty.clone(),
            span: None, def_id: None,
        };
        rewrite_expr(tested, vt).0
    }
}

fn build_list_if_chain_tuple_pattern(
    subject: &IrExpr,
    elements: &[IrPattern],
    arm: &IrMatchArm,
    rest: &[IrMatchArm],
    result_ty: &Ty,
    vt: &mut Cx<'_>,
    coverage: (usize, usize),
) -> IrExpr {
    let (covered_next, rest_from_next) = coverage;
            let tuple_tys = match &subject.ty {
                Ty::Tuple(tys) => tys.to_vec(),
                _ => vec![Ty::Unknown; elements.len()],
            };
            let mut conds: Vec<IrExpr> = Vec::new();
            let mut stmts: Vec<IrStmt> = Vec::new();
            let mut residual = Residual::default();

            for (i, elem_pat) in elements.iter().enumerate() {
                process_tuple_element_pattern(subject, elem_pat, i, &tuple_tys, &mut conds, &mut stmts, &mut residual);
            }

            let combined_cond = if conds.is_empty() {
                IrExpr { kind: IrExprKind::LitBool { value: true }, ty: Ty::Bool, span: None, def_id: None }
            } else {
                conds.into_iter().reduce(|a, b| IrExpr {
                    kind: IrExprKind::BinOp { op: BinOp::And, left: Box::new(a), right: Box::new(b) },
                    ty: Ty::Bool,
                    span: None, def_id: None,
                }).unwrap()
            };

    let else_body = build_list_if_chain(subject, rest, result_ty, vt, covered_next, rest_from_next);
            let guarded_body = match &arm.guard {
                _ if !residual.is_empty() => residual.into_match(arm, else_body.clone(), result_ty, vt),
                Some(guard) => IrExpr {
                    kind: IrExprKind::If {
                        cond: Box::new(guard.clone()),
                        then: Box::new(arm.body.clone()),
                        else_: Box::new(else_body.clone()),
                    },
                    ty: result_ty.clone(),
                    span: None, def_id: None,
                },
                None => arm.body.clone(),
            };
            let body = if stmts.is_empty() {
                guarded_body
            } else {
                IrExpr {
                    kind: IrExprKind::Block { stmts, expr: Some(Box::new(guarded_body)) },
                    ty: result_ty.clone(),
                    span: None, def_id: None,
                }
            };

    IrExpr {
        kind: IrExprKind::If {
            cond: Box::new(combined_cond),
            then: Box::new(body),
            else_: Box::new(else_body),
        },
        ty: result_ty.clone(),
        span: None, def_id: None,
    }
}

fn terminal_rest_binds(
    subject: &IrExpr,
    elements: &[IrPattern],
    rest_pat: Option<&IrPattern>,
    _vt: &mut Cx<'_>,
) -> Vec<IrStmt> {
    let elem_ty = match &subject.ty {
        Ty::Applied(TypeConstructorId::List, args) if !args.is_empty() => args[0].clone(),
        _ => Ty::Unknown,
    };
    let mut stmts = Vec::new();
    for (i, elem_pat) in elements.iter().enumerate() {
        let index_expr = IrExpr {
            kind: IrExprKind::IndexAccess {
                object: Box::new(subject.clone()),
                index: Box::new(IrExpr {
                    kind: IrExprKind::LitInt { value: i as i64 },
                    ty: Ty::Int,
                    span: None, def_id: None,
                }),
            },
            ty: elem_ty.clone(),
            span: None, def_id: None,
        };
        bind_irrefutable_elem(elem_pat, index_expr, &elem_ty, &mut stmts);
    }
    if let Some(IrPattern::Bind { var, .. }) = rest_pat {
        stmts.push(IrStmt {
            kind: IrStmtKind::Bind {
                var: *var,
                mutability: Mutability::Let,
                ty: subject.ty.clone(),
                value: IrExpr {
                    kind: IrExprKind::Call {
                        target: CallTarget::Module { module: sym("list"), func: sym("drop"), def_id: None },
                        args: vec![
                            subject.clone(),
                            IrExpr {
                                kind: IrExprKind::LitInt { value: elements.len() as i64 },
                                ty: Ty::Int,
                                span: None, def_id: None,
                            },
                        ],
                        type_args: vec![],
                    },
                    ty: subject.ty.clone(),
                    span: None, def_id: None,
                },
            },
            span: None,
        });
    }
    stmts
}

fn build_list_if_chain(subject: &IrExpr, arms: &[IrMatchArm], result_ty: &Ty, vt: &mut Cx<'_>, covered_below: usize, rest_from: usize) -> IrExpr {
    if arms.is_empty() {
        return fell_through_every_arm(result_ty);
    }

    let arm = &arms[0];
    let rest = &arms[1..];

    match &arm.pattern {
        IrPattern::List { .. } => build_list_if_chain_list_pattern(subject, arm, rest, result_ty, vt, covered_below, rest_from),
        IrPattern::As { var, ty, inner } if matches!(inner.as_ref(), IrPattern::List { .. }) => {
            let inner_arm = IrMatchArm {
                pattern: (**inner).clone(),
                guard: arm.guard.clone(),
                body: arm.body.clone(),
            };
            let desugared = build_list_if_chain_list_pattern(subject, &inner_arm, rest, result_ty, vt, covered_below, rest_from);
            IrExpr {
                kind: IrExprKind::Block {
                    stmts: vec![IrStmt {
                        kind: IrStmtKind::Bind {
                            var: *var,
                            mutability: Mutability::Let,
                            ty: ty.clone(),
                            value: subject.clone(),
                        },
                        span: None,
                    }],
                    expr: Some(Box::new(desugared)),
                },
                ty: result_ty.clone(),
                span: None, def_id: None,
            }
        }
        IrPattern::Tuple { elements } if elements.iter().any(pattern_contains_list) =>
            build_list_if_chain_tuple_pattern(subject, elements, arm, rest, result_ty, vt, (covered_below, rest_from)),
        IrPattern::Wildcard if arm.guard.is_none() => arm.body.clone(),
        IrPattern::Bind { var, .. } if arm.guard.is_none() => {
            let bind_stmt = IrStmt {
                kind: IrStmtKind::Bind {
                    var: *var,
                    mutability: Mutability::Let,
                    ty: subject.ty.clone(),
                    value: subject.clone(),
                },
                span: None,
            };
            IrExpr {
                kind: IrExprKind::Block {
                    stmts: vec![bind_stmt],
                    expr: Some(Box::new(arm.body.clone())),
                },
                ty: result_ty.clone(),
                span: None, def_id: None,
            }
        }
        _ => {
            let remaining_arms: Vec<IrMatchArm> = std::iter::once(arm.clone())
                .chain(rest.iter().cloned())
                .collect();
            let kind = if has_list_patterns(&remaining_arms) {
                lower_in_place(subject.clone(), remaining_arms, result_ty, vt)
            } else {
                IrExprKind::Match { subject: Box::new(subject.clone()), arms: remaining_arms }
            };
            IrExpr { kind, ty: result_ty.clone(), span: None, def_id: None }
        }
    }
}

pub(crate) fn fell_through_every_arm(result_ty: &Ty) -> IrExpr {
    if matches!(result_ty, Ty::Unit) {
        return IrExpr { kind: IrExprKind::Unit, ty: Ty::Unit, span: None, def_id: None };
    }
    let message = IrExpr {
        kind: IrExprKind::LitStr { value: "internal: a list match fell through every arm".into() },
        ty: Ty::String, span: None, def_id: None,
    };
    IrExpr {
        kind: IrExprKind::Call {
            target: CallTarget::Named { name: sym("panic") },
            args: vec![message], type_args: Vec::new(),
        }, ty: Ty::Never, span: None, def_id: None,
    }
}

fn elem_is_irrefutable(p: &IrPattern) -> bool {
    match p {
        IrPattern::Bind { .. } | IrPattern::Wildcard => true,
        IrPattern::Tuple { elements } => elements.iter().all(elem_is_irrefutable),
        IrPattern::As { inner, .. } => elem_is_irrefutable(inner),
        _ => false,
    }
}

fn bind_irrefutable_elem(pat: &IrPattern, value: IrExpr, ty: &Ty, stmts: &mut Vec<IrStmt>) {
    match pat {
        IrPattern::Bind { var, .. } => {
            stmts.push(IrStmt {
                kind: IrStmtKind::Bind {
                    var: *var,
                    mutability: Mutability::Let,
                    ty: ty.clone(),
                    value,
                },
                span: None,
            });
        }
        IrPattern::As { var, inner, .. } => {
            stmts.push(IrStmt {
                kind: IrStmtKind::Bind {
                    var: *var,
                    mutability: Mutability::Let,
                    ty: ty.clone(),
                    value: value.clone(),
                },
                span: None,
            });
            bind_irrefutable_elem(inner, value, ty, stmts);
        }
        IrPattern::Tuple { elements } => {
            let elem_tys: Vec<Ty> = match ty {
                Ty::Tuple(ts) => ts.to_vec(),
                _ => vec![Ty::Unknown; elements.len()],
            };
            for (j, sub) in elements.iter().enumerate() {
                if matches!(sub, IrPattern::Wildcard) {
                    continue;
                }
                let sub_ty = elem_tys.get(j).cloned().unwrap_or(Ty::Unknown);
                let access = IrExpr {
                    kind: IrExprKind::TupleIndex { object: Box::new(value.clone()), index: j },
                    ty: sub_ty.clone(),
                    span: None, def_id: None,
                };
                bind_irrefutable_elem(sub, access, &sub_ty, stmts);
            }
        }
        _ => {}
    }
}
