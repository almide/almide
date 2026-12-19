use crate::lexer::TokenType;
use crate::ast::*;
use crate::ast::ExprKind;
use super::Parser;

impl Parser {
    pub(crate) fn parse_brace_expr(&mut self) -> Result<Expr, String> {
        let span = Some(self.current_span());
        let open = self.current().clone();
        self.expect(TokenType::LBrace)?;
        let mut initial_comments = Vec::new();
        self.skip_newlines_into_stmts(&mut initial_comments);
        if self.check(TokenType::RBrace) {
            self.advance();
            return Ok(Expr::new(self.next_id(), span, ExprKind::Block {
                stmts: Vec::new(), expr: None,
            }));
        }
        if self.check(TokenType::DotDotDot) {
            let pending = initial_comments.into_iter().filter_map(|s| match s {
                Stmt::Comment { text } => Some(text), _ => None,
            }).collect();
            return self.parse_spread_record(span, open, pending);
        }
        if (self.check(TokenType::Ident) || self.is_soft_keyword_name())
            && self.peek_at(1).map(|t| &t.token_type) == Some(&TokenType::Colon)
            && self.foreign_statement().is_none()
        {
            let pending = initial_comments.into_iter().filter_map(|s| match s {
                Stmt::Comment { text } => Some(text), _ => None,
            }).collect();
            return self.parse_record_literal(span, open, pending);
        }
        self.parse_block_body(initial_comments, span, open)
    }

    pub(crate) fn at_scoped_block_head(&self) -> bool {
        self.check_ident("scoped")
            && self.peek_at(1).map(|t| t.token_type) == Some(TokenType::LBrace)
            && self.block_head_depth != Some(self.delim_depth)
    }

    pub(crate) fn parse_scoped_block(&mut self) -> Result<Expr, String> {
        let span = Some(self.current_span());
        self.advance();
        let body_span = Some(self.current_span());
        let open = self.current().clone();
        self.expect(TokenType::LBrace)?;
        let mut initial_comments = Vec::new();
        self.skip_newlines_into_stmts(&mut initial_comments);
        let body = if self.check(TokenType::RBrace) {
            self.advance();
            Expr::new(self.next_id(), body_span, ExprKind::Block { stmts: initial_comments, expr: None })
        } else {
            self.parse_block_body(initial_comments, body_span, open)?
        };
        let end = self.pos.checked_sub(1).map(|i| {
            let t = &self.tokens[i];
            Span { line: t.line, col: t.col, end_col: t.end_col }
        });
        Ok(Expr::new(self.next_id(), span, ExprKind::Scoped { body: Box::new(body), end }))
    }

    pub(crate) fn parse_block_head(
        &mut self,
        parse: impl FnOnce(&mut Self) -> Result<Expr, String>,
    ) -> Result<Expr, String> {
        let saved = self.block_head_depth.replace(self.delim_depth);
        let head = parse(self);
        self.block_head_depth = saved;
        head
    }

    pub(crate) fn parse_spread_record(&mut self, span: Option<Span>, open: crate::lexer::Token, pending: Vec<String>) -> Result<Expr, String> {
        self.advance();
        let base = self.parse_expr()?;
        self.attach_leading_comments(base.id, pending);
        let gap = self.walk_newline_run();
        self.attach_gap_comments(base.id, gap);
        let fields = if self.check(TokenType::Comma) {
            self.advance();
            let pending = self.skip_newlines_collecting();
            if self.check(TokenType::RBrace) {
                self.expr_comments.entry(base.id).or_default().line_between.extend(pending);
                Vec::new()
            } else { self.parse_record_fields(pending)? }
        } else { Vec::new() };
        self.expect_closing(TokenType::RBrace, open.line, open.col, "spread record")?;
        Ok(Expr::new(self.next_id(), span, ExprKind::SpreadRecord { base: Box::new(base), fields }))
    }

    pub(crate) fn parse_record_literal(&mut self, span: Option<Span>, open: crate::lexer::Token, pending: Vec<String>) -> Result<Expr, String> {
        let fields = self.parse_record_fields(pending)?;
        self.expect_closing(TokenType::RBrace, open.line, open.col, "record literal")?;
        Ok(Expr::new(self.next_id(), span, ExprKind::Record { name: None, fields }))
    }

    fn parse_record_fields(&mut self, mut pending: Vec<String>) -> Result<Vec<FieldInit>, String> {
        let mut fields: Vec<FieldInit> = Vec::new();
        while !self.check(TokenType::RBrace) {
            pending.extend(self.skip_newlines_collecting());
            if self.check(TokenType::RBrace) { break; }
            let field_name = self.expect_any_name()?;
            let value = if self.check(TokenType::Colon) {
                self.advance();
                pending.extend(self.skip_newlines_collecting());
                self.parse_expr()?
            } else {
                Expr::new(self.next_id(), None, ExprKind::Ident { name: field_name })
            };
            self.attach_leading_comments(value.id, std::mem::take(&mut pending));
            let gap = self.walk_newline_run();
            self.attach_gap_comments(value.id, gap);
            let id = value.id;
            fields.push(FieldInit { name: field_name, value });
            if self.check(TokenType::Comma) { self.advance(); pending.extend(self.comments_after_separator(id)); }
        }
        if let Some(last) = fields.last() {
            self.expr_comments.entry(last.value.id).or_default().line_between.extend(pending);
        }
        Ok(fields)
    }

    fn parse_block_body(&mut self, initial_comments: Vec<Stmt>, span: Option<Span>, open: crate::lexer::Token) -> Result<Expr, String> {
        let mut stmts = initial_comments;
        let mut final_expr: Option<Box<Expr>> = None;
        while !self.check(TokenType::RBrace) && !self.check(TokenType::EOF) {
            if self.check(TokenType::Fn)
                || (self.check(TokenType::Effect)
                    && self.peek_at(1).map(|t| &t.token_type) == Some(&TokenType::Fn))
                || self.at_scoped_fn_head()
            {
                let err_span = Some(self.current_span());
                self.nested_fn_decl_error();
                stmts.push(Stmt::Error { span: err_span });
                self.skip_newlines();
                continue;
            }
            let pre_err_len = self.errors.len();
            let start = self.pos;
            match self.parse_stmt() {
                Ok(stmt) => {
                    let mut trailing = Vec::new();
                    self.skip_newlines_into_stmts(&mut trailing);
                    if self.check(TokenType::Semicolon) {
                        self.advance();
                        self.skip_newlines_into_stmts(&mut trailing);
                    }
                    if self.check(TokenType::RBrace) {
                        if let Stmt::Expr { expr, .. } = stmt {
                            final_expr = Some(Box::new(expr));
                        } else {
                            stmts.push(stmt);
                        }
                        stmts.extend(trailing);
                    } else {
                        stmts.push(stmt);
                        stmts.extend(trailing);
                    }
                }
                Err(msg) => {
                    let err_span = Some(self.current_span());
                    if self.errors.len() == pre_err_len {
                        self.errors.push(self.string_to_diagnostic(&msg));
                    }
                    self.recover_to_sync_point(true);
                    let failed = self.failed_statement(start, err_span);
                    stmts.push(failed);
                }
            }
        }
        self.expect_closing(TokenType::RBrace, open.line, open.col, "block")?;
        Ok(Expr::new(self.next_id(), span, ExprKind::Block {
            stmts, expr: final_expr,
        }))
    }

    pub(crate) fn parse_braceless_block(&mut self) -> Result<Expr, String> {
        let span = Some(self.current_span());
        let mut stmts = Vec::new();
        let mut final_expr: Option<Box<Expr>> = None;

        loop {
            let pre_err_len = self.errors.len();
            let start = self.pos;
            match self.parse_stmt() {
                Ok(stmt) => {
                    self.skip_newlines();
                    if self.check(TokenType::Semicolon) {
                        self.advance();
                        self.skip_newlines();
                    }
                    if self.is_at_braceless_block_end() {
                        if let Stmt::Expr { expr, .. } = stmt {
                            final_expr = Some(Box::new(expr));
                        } else {
                            stmts.push(stmt);
                        }
                        break;
                    } else {
                        stmts.push(stmt);
                    }
                }
                Err(msg) => {
                    let err_span = Some(self.current_span());
                    if self.errors.len() == pre_err_len {
                        self.errors.push(self.string_to_diagnostic(&msg));
                    }
                    self.recover_to_sync_point(false);
                    let failed = self.failed_statement(start, err_span);
                    stmts.push(failed);
                    if self.is_at_braceless_block_end() {
                        break;
                    }
                }
            }
        }

        Ok(Expr::new(self.next_id(), span, ExprKind::Block {
            stmts, expr: final_expr,
        }))
    }

    fn is_at_braceless_block_end(&self) -> bool {
        matches!(self.current().token_type,
            TokenType::EOF
            | TokenType::Fn | TokenType::Effect
            | TokenType::Pub | TokenType::Local | TokenType::Mod
            | TokenType::Type | TokenType::Protocol
            | TokenType::Test | TokenType::At
            | TokenType::RBrace
        ) || self.at_scoped_fn_head()
    }

    pub(crate) fn parse_list_expr(&mut self) -> Result<Expr, String> {
        let span = Some(self.current_span());
        let open = self.current().clone();
        self.expect(TokenType::LBracket)?;
        let pending = self.skip_newlines_collecting();

        if self.check(TokenType::RBracket) {
            self.advance();
            return Ok(Expr::new(self.next_id(), span, ExprKind::List { elements: vec![] }));
        }
        if self.check(TokenType::Colon) {
            self.advance();
            self.expect_closing(TokenType::RBracket, open.line, open.col, "empty map")?;
            return Ok(Expr::new(self.next_id(), span, ExprKind::EmptyMap));
        }

        let first = self.parse_expr()?;
        self.attach_leading_comments(first.id, pending);
        self.skip_newlines();

        if self.check(TokenType::Colon) {
            return self.parse_map_literal(first, span, open);
        }

        let mut elements = vec![first];
        while self.check(TokenType::Comma) {
            self.advance();
            let pending = self.skip_newlines_collecting();
            if self.check(TokenType::RBracket) { break; }
            let e = self.parse_expr()?;
            self.attach_leading_comments(e.id, pending);
            elements.push(e);
            self.skip_newlines();
        }
        if !self.check(TokenType::RBracket) && !self.check(TokenType::EOF) {
            if let Some(result) = self.check_hint(None, super::hints::HintScope::ListLiteral) {
                let tok = self.current();
                let msg = result.message.as_deref().unwrap_or("Unexpected token in list");
                return Err(format!("{} at line {}:{}\n  Hint: {}", msg, tok.line, tok.col, result.hint));
            }
        }
        self.expect_closing(TokenType::RBracket, open.line, open.col, "list literal")?;
        Ok(Expr::new(self.next_id(), span, ExprKind::List { elements }))
    }

    fn parse_map_literal(&mut self, first_key: Expr, span: Option<Span>, open: crate::lexer::Token) -> Result<Expr, String> {
        self.advance();
        self.skip_newlines();
        let first_value = self.parse_expr()?;
        self.skip_newlines();
        let mut entries = vec![(first_key, first_value)];
        while self.check(TokenType::Comma) {
            self.advance();
            let pending = self.skip_newlines_collecting();
            if self.check(TokenType::RBracket) { break; }
            let key = self.parse_expr()?;
            self.attach_leading_comments(key.id, pending);
            self.skip_newlines();
            self.expect(TokenType::Colon)?;
            self.skip_newlines();
            let value = self.parse_expr()?;
            self.skip_newlines();
            entries.push((key, value));
        }
        if !self.check(TokenType::RBracket) && !self.check(TokenType::EOF) {
            if let Some(result) = self.check_hint(None, super::hints::HintScope::MapLiteral) {
                let tok = self.current();
                let msg = result.message.as_deref().unwrap_or("Unexpected token in map");
                return Err(format!("{} at line {}:{}\n  Hint: {}", msg, tok.line, tok.col, result.hint));
            }
        }
        self.expect_closing(TokenType::RBracket, open.line, open.col, "map literal")?;
        Ok(Expr::new(self.next_id(), span, ExprKind::MapLiteral { entries }))
    }
}
