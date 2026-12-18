use almide_base::diagnostic::Diagnostic;
use almide_lang::ast;
use almide_lang::dialect::{standing, DialectStanding, CURRENT_DIALECT};

pub fn check_dialect_stamp(program: &ast::Program, diagnostics: &mut Vec<Diagnostic>) {
    check_regrouped_coalesce(program, None, diagnostics);
    check_dialect_stamp_in(None, program, diagnostics)
}

/// As [`check_dialect_stamp`], attributing the diagnostic to `module` when the
/// program being checked is an imported module rather than the file the user
/// named. Without the attribution the caret would be drawn against the main
/// file's source, pointing at whatever happens to be on that line.
pub fn check_dialect_stamp_in(
    module: Option<&str>,
    program: &ast::Program,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let Some(stamp) = program.dialect else { return };
    let DialectStanding::Ahead { epoch } = standing(Some(stamp.epoch)) else { return };

    let subject = match module {
        Some(m) => format!("module '{m}' is"),
        None => "this file is".to_string(),
    };
    let mut diag = Diagnostic::error(
        format!(
            "{} stamped for dialect {} but this compiler speaks dialect {}",
            subject, epoch, CURRENT_DIALECT
        ),
        format!(
            "Upgrade the compiler, or lower the stamp to {} if the file really does target this dialect. \
             `@dialect(N)` records the dialect a file was VERIFIED against — a stamp ahead of the compiler \
             means nothing here has checked it.",
            CURRENT_DIALECT
        ),
        format!("@dialect({})", epoch),
    )
    .with_code("E051");
    if let Some(m) = module {
        diag.file = Some(m.to_string());
    } else if let Some(s) = stamp.span {
        diag.line = Some(s.line);
        diag.col = Some(s.col);
    }
    diagnostics.push(diag);
}

/// One E120 per `??` of `program` whose grouping changed at dialect 16, placed
/// at its line and column in `file` (the file the caller is checking when
/// `None`).
pub fn check_regrouped_coalesce(program: &ast::Program, file: Option<&str>, diagnostics: &mut Vec<Diagnostic>) {
    for site in &program.regrouped {
        let mut diag = Diagnostic::error(
            "this `??` groups differently since dialect 16: the same text meant something else before",
            "Since dialect 16 `??` binds looser than `+ - * / % ^ >>`, the ranges and `|>`, and tighter \
             than the comparisons, `and` and `or`: `x ?? 0 - 1` is `x ?? (0 - 1)`, where it was \
             `(x ?? 0) - 1`; `s + b ?? 0` is `(s + b) ?? 0`, where it was `s + (b ?? 0)`; `-x ?? 0` \
             is `(-x) ?? 0`. Add the parentheses for the reading you mean. `almide fix` adds the ones \
             that keep the reading this file was written for. A file stamped `@dialect(16)` is read \
             with the new grouping and is not checked for this.",
            "??",
        )
        .with_code("E120");
        diag.file = file.map(str::to_string);
        diag.line = Some(site.line);
        diag.col = Some(site.col);
        diag.end_col = Some(site.end_col);
        diagnostics.push(diag);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn program_with(stamp: Option<u32>) -> ast::Program {
        let mut p = almide_lang::parse_cached("fn main() -> Unit = println(\"x\")")
            .expect("probe parses")
            .clone();
        p.dialect = stamp.map(|epoch| ast::DialectStamp { epoch, span: None });
        p
    }

    fn diags_for(stamp: Option<u32>) -> Vec<Diagnostic> {
        let mut d = Vec::new();
        check_dialect_stamp(&program_with(stamp), &mut d);
        d
    }

    #[test]
    fn a_future_stamp_is_a_named_error() {
        let d = diags_for(Some(CURRENT_DIALECT + 1));
        assert_eq!(d.len(), 1, "a stamp ahead of the compiler must be rejected");
        assert_eq!(d[0].code.as_deref(), Some("E051"));
    }

    #[test]
    fn unstamped_current_and_stale_are_all_silent() {
        assert!(diags_for(None).is_empty(), "unstamped files must stay silent");
        assert!(diags_for(Some(CURRENT_DIALECT)).is_empty(), "a current stamp must be silent");
        for n in 1..CURRENT_DIALECT {
            assert!(diags_for(Some(n)).is_empty(), "stale stamp {n} must be silent");
        }
    }
}
