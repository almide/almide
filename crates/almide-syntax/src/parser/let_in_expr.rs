use crate::ast::*;
use crate::ast::ExprKind;
use crate::intern::sym;
use crate::lexer::TokenType;
use crate::diagnostic::Diagnostic;
use super::Parser;

const GENERIC: &str = "{\n    let x = 1\n    x + 1\n}";

impl Parser {
    pub(crate) fn recover_let_in_expr(&mut self, diag: &Diagnostic) -> Result<Option<Expr>, String> {
        let name = match self.peek_at(1) {
            Some(t) if t.token_type == TokenType::Ident => sym(&t.value),
            Some(t) if t.token_type == TokenType::Underscore => sym("_"),
            _ => return Ok(None),
        };
        let at_binding = matches!(
            self.peek_at(2).map(|t| t.token_type),
            Some(TokenType::Eq) | Some(TokenType::Colon)
        );
        if !at_binding {
            return Ok(None);
        }
        let let_idx = self.pos;
        let first_error = self.errors.len();
        let span = Some(self.current_span());
        self.advance();
        self.advance();
        let committed = |p: &mut Parser, e: String| -> Result<Option<Expr>, String> {
            p.errors.insert(first_error, diag.clone().with_try(GENERIC));
            Err(e)
        };
        let ty = if self.check(TokenType::Colon) {
            self.advance();
            match self.parse_type_expr() {
                Ok(t) => Some(t),
                Err(e) => return committed(self, e),
            }
        } else {
            None
        };
        let eq = self.expect(TokenType::Eq).map(|_| ());
        if let Err(e) = eq {
            return committed(self, e);
        }
        self.skip_newlines();
        let value = match self.parse_expr() {
            Ok(v) => v,
            Err(e) => return committed(self, e),
        };
        let head_end = self.pos;
        self.skip_newlines_if_followed_by(TokenType::In);
        let stmt = Stmt::Let { name, ty, value, span };
        if !self.check(TokenType::In) {
            self.errors.insert(first_error, diag.clone().with_try(GENERIC));
            return Ok(Some(Expr::new(self.next_id(), span, ExprKind::Block { stmts: vec![stmt], expr: None })));
        }
        self.advance();
        self.skip_newlines();
        let body_start = self.pos;
        let body = match self.parse_expr() {
            Ok(b) => b,
            Err(e) => return committed(self, e),
        };
        let snippet = format!(
            "{{\n{}\n{}\n}}",
            indented(&self.tokens_text(let_idx, head_end)),
            indented(&self.tokens_text(body_start, self.pos)),
        );
        self.errors.insert(first_error, diag.clone().with_try(snippet));
        Ok(Some(Expr::new(self.next_id(), span, ExprKind::Block { stmts: vec![stmt], expr: Some(Box::new(body)) })))
    }

    pub(crate) fn tokens_text(&self, from: usize, to: usize) -> String {
        let toks: Vec<_> = self.tokens[from..to.min(self.tokens.len())]
            .iter()
            .filter(|t| !matches!(t.token_type, TokenType::Newline | TokenType::EOF))
            .collect();
        let Some(first) = toks.first() else { return String::new() };
        let base = first.col;
        let mut out = String::new();
        let mut line = first.line;
        let mut end = first.col;
        for (i, t) in toks.iter().enumerate() {
            if i > 0 {
                if t.line != line {
                    out.push('\n');
                    out.push_str(&" ".repeat(t.col.saturating_sub(base)));
                    line = t.line;
                } else {
                    out.push_str(&" ".repeat(t.col.saturating_sub(end)));
                }
            }
            out.push_str(t.raw.as_deref().unwrap_or(&t.value));
            end = t.end_col;
        }
        out
    }
}

fn indented(text: &str) -> String {
    text.lines().map(|l| format!("    {l}")).collect::<Vec<_>>().join("\n")
}
