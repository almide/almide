use crate::lexer::TokenType;
use crate::ast::*;
use crate::intern::{sym, Sym};
use super::Parser;

impl Parser {
    pub(crate) fn parse_stmt(&mut self) -> Result<Stmt, String> {
        if self.check(TokenType::Let) || self.respell_local_const() { return self.parse_let_stmt(); }
        if self.check(TokenType::Var) { return self.parse_var_stmt(); }
        if self.check(TokenType::Guard) { return self.parse_guard_stmt(); }

        let assign_target = self.check(TokenType::Ident) || self.check(TokenType::TypeName);
        if assign_target
            && self.peek_at(1).map(|t| &t.token_type) == Some(&TokenType::Eq)
            && self.peek_at(2).map(|t| &t.token_type) != Some(&TokenType::Eq)
        {
            return self.parse_assign_stmt();
        }

        if assign_target
            && matches!(self.peek_at(1).map(|t| &t.token_type), Some(TokenType::LBracket | TokenType::Dot))
        {
            if let Some(stmt) = self.try_parse_place_assign()? {
                return Ok(stmt);
            }
        }

        let span = self.current_span();
        let expr = self.parse_expr()?;
        Ok(Stmt::Expr { expr, span: Some(span) })
    }

    fn parse_let_stmt(&mut self) -> Result<Stmt, String> {
        let span = self.current_span();
        self.expect(TokenType::Let)?;

        if self.check(TokenType::Mut) && self.peek_at(1).is_some_and(|t| t.token_type == TokenType::Ident) {
            let diag = self.diag_error(
                "'let mut' is not valid in Almide",
                "Use 'var' for mutable variables. Example: var x = 0",
                "let mut",
            ).with_try("var x = 0");
            self.errors.push(diag);
            self.advance();
            return self.parse_var_rest(span);
        }

        if self.check(TokenType::Newline) {
            let tok = self.current().clone();
            let diag = self.diag_error(
                "`let` must be followed by the name it binds; a `let` block closed by `in` is Haskell/OCaml layout",
                "In Almide each binding is its own statement — `let x = expr`, one per line inside a block `{ ... }` — and the block's last expression is its value. There is no `in`.",
                "let ... in",
            ).with_try("{\n    let a = 1\n    let b = 2\n    a + b\n}");
            self.errors.push(diag);
            return Err(format!("'let' without a binding name at line {}:{}", tok.line, tok.col));
        }

        let names_after = self.peek_at(1).is_some_and(|t| t.token_type == TokenType::Ident);
        if self.check(TokenType::Ident) && self.current().value == "rec" && names_after {
            let tok = self.current().clone();
            let diag = self.diag_error(
                "`let rec` is OCaml/SML syntax; Almide functions are recursive by default",
                "Define recursive functions at top level: `fn name(args) -> ReturnType = body`. Almide has no `let rec` — call the fn directly, including from its own body.",
                "let rec",
            ).with_try("fn fact(n: Int) -> Int =\n    if n == 0 then 1 else n * fact(n - 1)");
            self.errors.push(diag);
            return Err(format!("'let rec' is not valid in Almide at line {}:{}", tok.line, tok.col));
        }

        if self.check(TokenType::LBrace) {
            let pattern = self.parse_destructure_record()?;
            self.expect(TokenType::Eq)?;
            self.skip_newlines();
            let value = self.parse_expr()?;
            return Ok(Stmt::LetDestructure { pattern, value, mutable: false, span: Some(span) });
        }

        if self.check(TokenType::LParen) {
            let pattern = self.parse_destructure_tuple()?;
            self.expect(TokenType::Eq)?;
            self.skip_newlines();
            let value = self.parse_expr()?;
            return Ok(Stmt::LetDestructure { pattern, value, mutable: false, span: Some(span) });
        }

        if self.check(TokenType::Mut) {
            return Err(self.check_hint_or_err(
                Some(TokenType::Mut), super::hints::HintScope::Block,
                "'let mut' is not valid in Almide",
            ));
        }

        let name = if self.check(TokenType::Underscore) {
            self.advance();
            sym("_")
        } else {
            self.expect_ident()?
        };
        let ty = if self.check(TokenType::Colon) {
            self.advance();
            Some(self.parse_type_expr()?)
        } else {
            None
        };
        self.expect(TokenType::Eq)?;
        self.skip_newlines();
        let value = self.parse_expr()?;
        self.skip_newlines_if_followed_by(TokenType::In);
        if self.check(TokenType::In) {
            let diag = self.diag_error(
                "`let ... in <expr>` is OCaml/Haskell syntax",
                "In Almide, multiple lets chain by newlines inside a block — no `in` keyword.",
                "let ... in",
            ).with_code("E049");
            let diag = match self.letin_deletion_span() {
                Some((line, col, end_col)) => diag.with_machine_fix(line, col, end_col, ""),
                None => diag.with_try("let x = 1\nlet y = 2\nx + y"),
            };
            self.errors.push(diag);
            self.advance();
            self.skip_newlines();
            let _orphan = self.parse_expr();
        }
        Ok(Stmt::Let { name, ty, value, span: Some(span) })
    }

    fn parse_var_stmt(&mut self) -> Result<Stmt, String> {
        if self.at_var_destructure() {
            return self.parse_var_destructure();
        }
        let span = self.current_span();
        self.expect(TokenType::Var)?;
        self.parse_var_rest(span)
    }

    fn parse_var_rest(&mut self, span: Span) -> Result<Stmt, String> {
        let name = self.expect_ident()?;
        let ty = if self.check(TokenType::Colon) {
            self.advance();
            Some(self.parse_type_expr()?)
        } else {
            None
        };
        self.expect(TokenType::Eq)?;
        self.skip_newlines();
        let value = self.parse_expr()?;
        Ok(Stmt::Var { name, ty, value, span: Some(span) })
    }

    fn parse_guard_stmt(&mut self) -> Result<Stmt, String> {
        let span = self.current_span();
        self.expect(TokenType::Guard)?;
        if self.check(TokenType::Let) || self.check(TokenType::Var) {
            return self.parse_guard_let_rest(span);
        }
        let cond = self.parse_expr()?;
        self.expect(TokenType::Else)?;
        self.skip_newlines();
        let else_ = self.parse_expr()?;
        Ok(Stmt::Guard { cond, else_, span: Some(span) })
    }

    fn parse_assign_stmt(&mut self) -> Result<Stmt, String> {
        let span = self.current_span();
        let name = sym(&self.current().value);
        self.advance();
        self.expect(TokenType::Eq)?;
        self.skip_newlines();
        let value = self.parse_expr_ascribed()?;
        Ok(Stmt::Assign { name, value, span: Some(span) })
    }

    fn try_parse_place_assign(&mut self) -> Result<Option<Stmt>, String> {
        let saved = self.pos;
        let saved_errors = self.errors.len();
        let span = self.current_span();
        let target = sym(&self.current().value);
        self.advance();
        let mut fields: Vec<Sym> = Vec::new();
        let mut index: Option<Expr> = None;
        let mut misplaced_index: Option<usize> = None;
        loop {
            if self.check(TokenType::Dot)
                && self.peek_at(1).map(|t| Self::is_name_token(&t.token_type)).unwrap_or(false)
            {
                if index.is_some() && misplaced_index.is_none() {
                    misplaced_index = Some(saved);
                }
                self.advance();
                fields.push(self.expect_any_name()?);
            } else if self.check(TokenType::LBracket) {
                if index.is_some() && misplaced_index.is_none() {
                    misplaced_index = Some(saved);
                }
                self.advance();
                let Ok(e) = self.parse_expr() else { break };
                if !self.check(TokenType::RBracket) { break; }
                self.advance();
                index = Some(e);
            } else {
                break;
            }
        }
        let is_assign = self.check(TokenType::Eq)
            && self.peek_at(1).map(|t| &t.token_type) != Some(&TokenType::Eq);
        if !is_assign {
            self.pos = saved;
            self.errors.truncate(saved_errors);
            return Ok(None);
        }
        if let Some(at) = misplaced_index {
            self.pos = at;
            let msg = "an index can only be the last step of an assignment target";
            let hint = "Almide writes a container slot, or a field of a record, in place — not a \
                        field of a slot. Read the element into a `var`, assign to it, and store \
                        it back: `var e = xs[i]` then `e.f = v` then `xs[i] = e`.";
            let diag = self.diag_error(msg, hint, "nested-index-assign");
            self.errors.push(diag);
            let tok = self.current().clone();
            return Err(format!("{} at line {}:{}", msg, tok.line, tok.col));
        }
        self.advance();
        self.skip_newlines();
        let value = self.parse_expr_ascribed()?;
        let span = Some(span);
        Ok(Some(match index {
            Some(index) => Stmt::IndexAssign { target, path: fields, index: Box::new(index), value, span },
            None => {
                let field = fields.pop().expect("a field target has at least one field");
                Stmt::FieldAssign { target, path: fields, field, value, span }
            }
        }))
    }

    pub(crate) fn parse_destructure_tuple(&mut self) -> Result<Pattern, String> {
        self.expect(TokenType::LParen)?;
        let mut elements = Vec::new();
        while !self.check(TokenType::RParen) {
            if self.check(TokenType::LParen) {
                elements.push(self.nested(|p| p.parse_destructure_tuple())?);
            } else if self.check(TokenType::Underscore) {
                self.advance();
                elements.push(Pattern::Wildcard);
            } else {
                let name = self.expect_ident()?;
                elements.push(Pattern::Ident { name });
            }
            if self.check(TokenType::Comma) { self.advance(); self.skip_newlines(); }
        }
        self.expect(TokenType::RParen)?;
        Ok(Pattern::Tuple { elements })
    }

    fn respell_local_const(&mut self) -> bool {
        let tok = self.current();
        if tok.token_type != TokenType::Ident || !matches!(tok.value.as_str(), "const" | "val") { return false; }
        let named = self.peek_at(1).is_some_and(|n| n.line == tok.line && n.token_type == TokenType::Ident);
        let bound = self.peek_at(2).is_some_and(|n| matches!(n.token_type, TokenType::Eq | TokenType::Colon));
        if !named || !bound { return false; }
        let kw = tok.value.clone();
        let diag = self.diag_error(
            format!("'{kw}' is not Almide: use 'let'"),
            "Bind with `let name = value` (`var` for one you reassign).",
            "let",
        ).with_try("let y = x + 1");
        self.errors.push(diag);
        let tok = &mut self.tokens[self.pos];
        tok.token_type = TokenType::Let;
        tok.value = "let".to_string();
        true
    }
}
