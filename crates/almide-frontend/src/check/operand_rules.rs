use super::{err, is_literal_numeric_ast, mentions_rigid_generic, mentions_unresolved, propagate_reqs, resolve_ty};
use super::infer::time_clock_of;
use super::{Checker, InterpLoc, InterpReq};
use crate::ast::{Expr, Span};
use crate::canonicalize::protocols::{type_requires, OPERATOR_REQUIREMENTS, ORDER_REQUIREMENT};
use crate::types::{Ty, TypeEnv};
use almide_base::intern::{sym, Sym};
use almide_lang::types::constructor::TypeConstructorId;

const RANGE: &str = "..";

#[derive(Debug, Clone)]
pub(crate) struct OperandSite {
    pub op: Sym,
    pub left: (Ty, bool),
    pub right: (Ty, bool),
    pub span: Option<Span>,
    pub in_fn: Option<Sym>,
}

pub(super) fn is_int(t: &Ty) -> bool {
    matches!(
        t,
        Ty::Int | Ty::Int8 | Ty::Int16 | Ty::Int32 | Ty::Int64 | Ty::UInt8 | Ty::UInt16 | Ty::UInt32 | Ty::UInt64
    )
}

fn is_number(t: &Ty) -> bool {
    is_int(t) || matches!(t, Ty::Float | Ty::Float32 | Ty::Float64)
}

fn is_list(t: &Ty) -> bool {
    matches!(t, Ty::Applied(TypeConstructorId::List, _))
}

fn is_matrix(t: &Ty) -> bool {
    matches!(t, Ty::Matrix | Ty::Applied(TypeConstructorId::Matrix, _))
}

fn is_ordering(op: &str) -> bool {
    matches!(op, "<" | ">" | "<=" | ">=")
}

fn required_method(op: &str) -> Option<&'static str> {
    if is_ordering(op) {
        return Some(ORDER_REQUIREMENT);
    }
    OPERATOR_REQUIREMENTS.iter().find(|(o, _)| *o == op).map(|(_, m)| *m)
}

fn underlying(env: &TypeEnv, t: &Ty) -> Ty {
    let mut current = t.clone();
    for _ in 0..64 {
        let next = env.resolve_named(&current);
        if next == current {
            break;
        }
        current = next;
    }
    current
}

fn undecided(t: &Ty) -> bool {
    matches!(t, Ty::Unknown | Ty::Never | Ty::TypeVar(_)) || time_clock_of(t).is_some()
}

fn undecided_operand(t: &Ty) -> bool {
    matches!(t, Ty::Unknown | Ty::Never) || super::types::is_inference_var(t).is_some()
}

fn same_number(a: &(Ty, bool), b: &(Ty, bool)) -> bool {
    a.0 == b.0 || (b.1 && a.0.compatible(&b.0)) || (a.1 && b.0.compatible(&a.0))
}

fn is_word_pair(a: &Ty, b: &Ty) -> bool {
    matches!((a, b), (Ty::Int, Ty::Int64) | (Ty::Int64, Ty::Int))
}

pub(crate) fn operator_defined(env: &TypeEnv, op: &str, left: &(Ty, bool), right: &(Ty, bool)) -> bool {
    if undecided(&left.0) || undecided(&right.0) {
        return true;
    }
    if let (Ty::Named(a, _), Ty::Named(b, _), Some(method)) = (&left.0, &right.0, required_method(op))
        && a == b
        && type_requires(env, a.as_str(), method)
    {
        return true;
    }
    let l = (underlying(env, &left.0), left.1);
    let r = (underlying(env, &right.0), right.1);
    if undecided(&l.0) || undecided(&r.0) || matches!(l.0, Ty::Named(..)) || matches!(r.0, Ty::Named(..)) {
        return true;
    }
    match op {
        RANGE => is_int(&l.0) && is_int(&r.0) && (same_number(&l, &r) || is_word_pair(&l.0, &r.0)),
        _ if is_ordering(op) => is_number(&l.0) || env.is_ord(&left.0),
        _ if is_matrix(&l.0) || is_matrix(&r.0) => true,
        // Any two of Bytes, Buf and Span join into new Bytes (#5509).
        "+" if matches!(l.0, Ty::Bytes | Ty::Buf | Ty::Span) => matches!(r.0, Ty::Bytes | Ty::Buf | Ty::Span),
        "+" if l.0 == Ty::String => l.0 == r.0,
        "+" if is_list(&l.0) => is_list(&r.0),
        _ => is_number(&l.0) && is_number(&r.0) && same_number(&l, &r),
    }
}

fn numeric_hint(a: &Ty, b: &Ty) -> &'static str {
    if is_number(a) && is_number(b) {
        "Both operands have one numeric type, and nothing converts a side implicitly: write the literal in that type (`x * 2.0`), or convert the value (`float.from(n)`, `<type>.from(x)`)"
    } else {
        "Arithmetic takes two numbers of one type; `+` also joins two Strings, two Lists or two Bytes. Use the fields or the value inside"
    }
}

impl Checker {
    pub(super) fn note_operands(&mut self, op: &str, left: (&Expr, Ty), right: (&Expr, Ty)) {
        let in_fn = self.generic_fn_key();
        self.deferred_operand_checks.push(OperandSite {
            op: sym(op),
            left: (left.1, is_literal_numeric_ast(left.0)),
            right: (right.1, is_literal_numeric_ast(right.0)),
            span: left.0.span,
            in_fn,
        });
    }

    pub(super) fn join_operands_found_late(&mut self) {
        for (left, right) in std::mem::take(&mut self.open_operands) {
            self.join_number_literals(&left, &right);
        }
        self.open_operands.clear();
    }

    pub(super) fn validate_operands(&mut self) {
        for site in std::mem::take(&mut self.deferred_operand_checks) {
            let left = (resolve_ty(&site.left.0, &self.uf), site.left.1);
            let right = (resolve_ty(&site.right.0, &self.uf), site.right.1);
            self.require_operands_of_callers(&site, &left.0, &right.0);
            let mixes_parameter = left.0 != right.0
                && [&left.0, &right.0].iter().any(|t| matches!(t, Ty::TypeVar(n) if !n.as_str().starts_with('?')))
                && !undecided_operand(&left.0)
                && !undecided_operand(&right.0);
            if !mixes_parameter && (is_ordering(site.op.as_str()) || operator_defined(&self.env, site.op.as_str(), &left, &right)) {
                continue;
            }
            let (message, hint) = if site.op.as_str() == RANGE {
                (
                    format!("a range needs two integers of one type but got {} and {}", left.0.display(), right.0.display()),
                    "A range counts in steps of one, so both ends are Int (or one sized integer type)",
                )
            } else {
                (
                    format!("operator '{}' is not defined for {} and {}", site.op, left.0.display(), right.0.display()),
                    numeric_hint(&left.0, &right.0),
                )
            };
            let mut diag = err(message, hint, format!("operator {}", site.op)).with_code("E126");
            if let Some(s) = site.span {
                diag.line = Some(s.line);
                diag.col = Some(s.col);
            }
            self.diagnostics.push(diag);
        }
        self.validate_operand_instantiations();
    }

    fn require_operands_of_callers(&mut self, site: &OperandSite, left: &Ty, right: &Ty) {
        let Some(owner) = site.in_fn else { return };
        if !mentions_rigid_generic(left) || !mentions_rigid_generic(right) {
            return;
        }
        let origin = InterpLoc { file: self.source_file.clone(), span: site.span, label: format!("`{}`", owner.as_str()) };
        let ty = Ty::Tuple(vec![left.clone(), right.clone()].into());
        self.operand_reqs.entry(site.op).or_default().entry(owner).or_default().push(InterpReq { ty, origin, via: Vec::new() });
    }

    fn validate_operand_instantiations(&mut self) {
        let mut found = Vec::new();
        for (op, reqs) in &mut self.operand_reqs {
            propagate_reqs(&self.generic_calls, reqs);
            for call in &self.generic_calls {
                for req in reqs.get(&call.callee).into_iter().flatten() {
                    let concrete = crate::types::substitute(&req.ty, &call.bindings);
                    if mentions_rigid_generic(&concrete) || mentions_unresolved(&concrete) {
                        continue;
                    }
                    let Ty::Tuple(pair) = &concrete else { continue };
                    let [left, right] = &pair[..] else { continue };
                    if !operator_defined(&self.env, op.as_str(), &(left.clone(), false), &(right.clone(), false)) {
                        found.push((*op, call.site.clone(), left.clone()));
                    }
                }
            }
        }
        found.sort_by_key(|(op, site, _)| (site.file.clone(), site.span.map(|s| (s.line, s.col)), op.as_str().to_string()));
        for (op, site, ty) in found {
            let at = site.span.map_or((0, 0), |s| (s.line, s.col));
            if !self.operand_reported.insert((site.file.clone(), at.0, at.1, op)) {
                continue;
            }
            let (code, hint) = if is_ordering(op.as_str()) {
                ("E030", "Ordering needs Int, Bool, String or Float, a tuple, list or Option of those, or a type that declares it: `type T: Ord = { ... }`")
            } else {
                ("E126", "The function applies the operator to its type parameter. Call it with a numeric type, or pass the operation as a function argument")
            };
            let mut diag = err(
                format!("{} uses operator '{}' on its type parameter, and {} does not define it", site.label, op, ty.display()),
                hint,
                format!("call to {}", site.label),
            )
            .with_code(code);
            diag.file = site.file.clone();
            if let Some(s) = site.span {
                diag.line = Some(s.line);
                diag.col = Some(s.col);
            }
            self.diagnostics.push(diag);
        }
    }
}
