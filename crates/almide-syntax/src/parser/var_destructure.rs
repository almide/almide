use crate::ast::*;
use crate::intern::sym;
use crate::lexer::TokenType;
use super::Parser;

impl Parser {
    pub(crate) fn at_var_destructure(&self) -> bool {
        matches!(
            self.peek_at(1).map(|t| &t.token_type),
            Some(TokenType::LParen | TokenType::LBrace)
        )
    }

    pub(crate) fn parse_var_destructure(&mut self) -> Result<Stmt, String> {
        let span = self.current_span();
        self.expect(TokenType::Var)?;
        let pattern = if self.check(TokenType::LParen) {
            self.parse_destructure_tuple()?
        } else {
            self.parse_destructure_record()?
        };
        self.expect(TokenType::Eq)?;
        self.skip_newlines();
        let value = self.parse_expr()?;
        Ok(Stmt::LetDestructure { pattern, value, mutable: true, span: Some(span) })
    }

    pub(crate) fn parse_destructure_record(&mut self) -> Result<Pattern, String> {
        self.expect(TokenType::LBrace)?;
        let mut names = Vec::new();
        while !self.check(TokenType::RBrace) {
            names.push(self.expect_ident()?);
            if self.check(TokenType::Comma) { self.advance(); self.skip_newlines(); }
        }
        self.expect(TokenType::RBrace)?;
        let fields = names.into_iter().map(|n| FieldPattern { name: n, pattern: None }).collect();
        Ok(Pattern::RecordPattern { name: sym(""), fields, rest: false })
    }
}
