use super::operand_rules::is_int;
use super::{err, mentions_unresolved, resolve_ty, Checker};
use crate::ast::{Expr, ExprKind, Span};
use crate::types::Ty;
use almide_lang::types::constructor::TypeConstructorId;

#[derive(Debug, Clone)]
pub(crate) struct IndexSite {
    container: Ty,
    index: Ty,
    slice: bool,
    written: bool,
    span: Option<Span>,
}

impl Checker {
    pub(super) fn record_index(&mut self, container: &Ty, index: &Expr, written: bool) {
        self.deferred_index_checks.push(IndexSite {
            container: container.clone(),
            index: self.type_map.get(&index.id).cloned().unwrap_or(Ty::Unknown),
            slice: matches!(index.kind, ExprKind::Range { .. }),
            written,
            span: index.span,
        });
    }

    pub(super) fn validate_indexes(&mut self) {
        for site in std::mem::take(&mut self.deferred_index_checks) {
            let container = resolve_ty(&site.container, &self.uf);
            let index = resolve_ty(&site.index, &self.uf);
            if matches!(container, Ty::Unknown | Ty::Never) || mentions_unresolved(&container) {
                continue;
            }
            let Some((message, hint)) = self.index_fault(&site, &container, &index) else { continue };
            let mut diag = err(message, hint, "index").with_code("E131");
            if let Some(span) = site.span {
                diag.file = self.source_file.clone();
                diag.line = Some(span.line);
                diag.col = Some(span.col);
            }
            self.diagnostics.push(diag);
        }
    }

    fn index_fault(&self, site: &IndexSite, container: &Ty, index: &Ty) -> Option<(String, String)> {
        let shown = container.display();
        let shape = self.env.resolve_named(container);
        if site.slice {
            return match shape {
                _ if site.written => Some((
                    format!("a slice of {shown} cannot be assigned"),
                    "Write one element at a time, or build the new value: `xs = xs[0..<a] + ys + xs[b..<list.len(xs)]`".to_string(),
                )),
                Ty::Applied(TypeConstructorId::List, _) | Ty::Bytes | Ty::String => None,
                _ => Some((
                    format!("{shown} cannot be sliced"),
                    "A slice `x[a..<b]` takes a `List`, `Bytes` or a `String`".to_string(),
                )),
            };
        }
        match shape {
            Ty::Applied(TypeConstructorId::Map, _) => None,
            Ty::Span if site.written => Some((
                "a Span is read-only".to_string(),
                "Write through the Buf the Span was lent from".to_string(),
            )),
            Ty::Bytes if site.written => Some((
                "Bytes cannot be written in place".to_string(),
                "Only a Buf is written in place: make the variable a Buf (`bytes.buf(n)`, `bytes.thaw(x)`)".to_string(),
            )),
            Ty::Applied(TypeConstructorId::List, _) | Ty::Bytes | Ty::Buf | Ty::Span => {
                if is_int(index) || matches!(index, Ty::Unknown | Ty::Never) || mentions_unresolved(index) {
                    return None;
                }
                Some((
                    format!("{shown} is indexed by an Int but got {}", index.display()),
                    "An index is a position counted from 0. To look a value up by a key, use a `Map`".to_string(),
                ))
            }
            Ty::String if site.written => Some((
                "a character of a String cannot be assigned".to_string(),
                "Build the new String: `s = string.slice(s, 0, i) + new + string.slice(s, i + 1)`".to_string(),
            )),
            Ty::String => None,
            Ty::Tuple(_) => Some((
                format!("{shown} is a tuple, which has no `[...]` index"),
                "Read an element by its position: `t.0`, `t.1`".to_string(),
            )),
            Ty::Applied(TypeConstructorId::Option, _) => Some((
                format!("{shown} has no `[...]` index"),
                "Take the value out first: `(o ?? [])[0]`, or `match o { some(xs) => ..., none => ... }`".to_string(),
            )),
            _ => Some((
                format!("{shown} has no `[...]` index"),
                "`x[i]` takes a `List`, `Bytes` or a `Map`. Read a record's field as `x.name`".to_string(),
            )),
        }
    }
}
