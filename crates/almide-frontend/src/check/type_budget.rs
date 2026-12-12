use almide_base::budget::{self, BudgetId};

use super::types::{take_type_budget_hit, type_size_capped};
use super::{err, Checker};
use crate::types::Ty;

impl Checker {
    pub(crate) fn within_type_budget(&mut self, ty: Ty, span: Option<crate::ast::Span>) -> Ty {
        let cap = budget::limit(BudgetId::TypeSize);
        let n = type_size_capped(&ty, cap);
        budget::add_work(BudgetId::TypeSize, n);
        if n <= cap {
            budget::observe(BudgetId::TypeSize, n);
            return ty;
        }
        self.report_type_budget_at(span, Some(n));
        Ty::Unknown
    }

    pub(crate) fn report_type_budget_hit(&mut self, span: Option<crate::ast::Span>) {
        if take_type_budget_hit() {
            self.report_type_budget_at(span, None);
        }
    }

    pub(crate) fn report_type_budget_at(&mut self, span: Option<crate::ast::Span>, counted: Option<u64>) {
        let key = span.map(|s| (s.line, s.col)).unwrap_or((0, 0));
        if !self.type_budget_sites.insert(key) {
            return;
        }
        let cap = budget::limit(BudgetId::TypeSize);
        let figure = counted.unwrap_or(cap + 1);
        let mut diag = err(
            format!("type too large ({figure}+ nodes, max {cap})"),
            "A value's type grows with every copy of a type inside it — `(t, t)` doubles `t`, and so does a \
             generic that returns its argument twice. Name the intermediate type, or hold the data in a record \
             or a list whose type does not grow with each step. The budget is the compiler's, not the program's: \
             the source cannot raise it (ADR-0030); `--budget type_size=N` on the command line can.",
            "inferred type",
        )
        .with_code("E111");
        diag.file = self.source_file.clone();
        if let Some(s) = span {
            diag.line = Some(s.line);
            diag.col = Some(s.col);
        }
        self.diagnostics.push(diag);
    }
}
