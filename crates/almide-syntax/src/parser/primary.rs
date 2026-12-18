use crate::lexer::TokenType;
use crate::ast::*;
use crate::ast::ExprKind;
use crate::intern::{sym, Sym};
use super::Parser;

impl Parser {
    pub(crate) fn parse_primary(&mut self) -> Result<Expr, String> {
        let tok = self.current().clone();
        let span = Some(Span { line: tok.line, col: tok.col, end_col: tok.end_col });

        if let Some(r) = self.parse_primary_literal(&tok, span) {
            return r;
        }
        if let Some(r) = self.parse_primary_ctor(&tok, span) {
            return r;
        }
        if let Some(r) = self.parse_primary_control() {
            return r;
        }
        if let Some(r) = self.parse_primary_grouping() {
            return r;
        }
        if let Some(r) = self.parse_primary_return(&tok) {
            return r;
        }
        if let Some(r) = self.parse_primary_triple_equals(&tok) {
            return r;
        }
        if let Some(r) = self.parse_primary_pipe_closure() {
            return r;
        }
        if let Some(result) = self.check_hint(None, super::hints::HintScope::Expression) {
            let msg = result.message.unwrap_or_else(|| format!("'{}' is not valid here", tok.value));
            return Err(format!("{} at line {}:{}\n  Hint: {}", msg, tok.line, tok.col, result.hint));
        }
        if self.check(TokenType::Ident) {
            let name = sym(&tok.value);
            self.advance();
            return Ok(Expr::new(self.next_id(), span, ExprKind::Ident { name }));
        }

        self.parse_primary_error(&tok)
    }

    fn parse_primary_return(&mut self, tok: &crate::lexer::Token) -> Option<Result<Expr, String>> {
        if tok.token_type != TokenType::Ident || tok.value != "return" {
            return None;
        }
        let next = self.tokens.get(self.pos + 1)?;
        let ends = matches!(
            next.token_type,
            TokenType::Newline | TokenType::RBrace | TokenType::RParen | TokenType::RBracket | TokenType::Comma | TokenType::EOF
        );
        if ends || next.line != tok.line {
            return None;
        }
        let hint = self.check_hint(None, super::hints::HintScope::Expression)?;
        let msg = hint.message.unwrap_or_else(|| "'return' is not needed in Almide".to_string());
        let diag = self.diag_error(msg, hint.hint, "return-keyword");
        self.errors.push(diag);
        self.advance();
        Some(self.parse_expr())
    }

    fn parse_primary_pipe_closure(&mut self) -> Option<Result<Expr, String>> {
        let empty = self.check(TokenType::PipePipe);
        let opens = self.check(TokenType::Pipe)
            && self.peek_at(1).is_some_and(|t| matches!(t.token_type, TokenType::Ident | TokenType::Underscore));
        if !empty && !opens { return None; }
        let span = Some(self.current_span());
        let message = if empty { "'||' closure syntax is not valid in Almide".to_string() } else {
            self.check_hint(None, super::hints::HintScope::Expression)
                .and_then(|h| h.message)
                .unwrap_or_else(|| "'|x|' closure syntax is not valid in Almide".to_string())
        };
        let diag = self.diag_error(message, "Write a lambda as `(x) => expr`: list.map(xs, (x) => x + 1).", "lambda")
            .with_try("(x) => x + 1");
        self.errors.push(diag);
        self.advance();
        Some(self.parse_pipe_closure_rest(empty, span))
    }

    fn parse_pipe_closure_rest(&mut self, empty: bool, span: Option<Span>) -> Result<Expr, String> {
        let mut params = Vec::new();
        let mut opened = Vec::new();
        if !empty {
            params.push(self.parse_lambda_param(&mut opened)?);
            while self.check(TokenType::Comma) {
                self.advance();
                params.push(self.parse_lambda_param(&mut opened)?);
            }
            self.expect(TokenType::Pipe)?;
        }
        self.skip_newlines();
        let body = self.parse_lambda_body(opened)?;
        Ok(Expr::new(self.next_id(), span, ExprKind::Lambda { params, body: Box::new(body) }))
    }

    fn parse_primary_triple_equals(&mut self, tok: &crate::lexer::Token) -> Option<Result<Expr, String>> {
        if tok.token_type != TokenType::Eq || self.pos == 0 {
            return None;
        }
        let prev = &self.tokens[self.pos - 1];
        let (js, almide) = match prev.token_type {
            TokenType::EqEq => ("===", "=="),
            TokenType::BangEq => ("!==", "!="),
            _ => return None,
        };
        if prev.line != tok.line || prev.end_col != tok.col {
            return None;
        }
        let diag = self.diag_error(
            format!("'{js}' is not Almide: use '{almide}'"),
            "Almide has one equality, structural `==` (and `!=`) — there is no separate strict form.",
            "equality",
        ).with_try(format!("x {almide} 3"));
        self.errors.push(diag);
        self.advance();
        Some(self.nested(|p| p.parse_primary()))
    }

    fn parse_primary_literal(&mut self, tok: &crate::lexer::Token, span: Option<Span>) -> Option<Result<Expr, String>> {
        let kind = match tok.token_type {
            TokenType::Int => {
                self.advance();
                return Some(Ok(self.parse_int_literal(tok, span)));
            }
            TokenType::Float => {
                let v: f64 = tok.value.replace('_', "").parse().unwrap_or(0.0);
                ExprKind::Float { value: v, raw: Some(tok.value.clone()) }
            }
            TokenType::String => ExprKind::String { value: tok.value.clone(), raw: tok.raw.clone() },
            TokenType::InterpolatedString => {
                self.advance();
                let parts = match self.parse_interpolation_parts(&tok.value, tok.line, tok.col, tok.raw.as_deref()) {
                    Ok(p) => p,
                    Err(e) => return Some(Err(e)),
                };
                return Some(Ok(Expr::new(self.next_id(), span, ExprKind::InterpolatedString { parts, raw: tok.raw.clone() })));
            }
            TokenType::True => ExprKind::Bool { value: true },
            TokenType::False => ExprKind::Bool { value: false },
            TokenType::Underscore => ExprKind::Hole,
            TokenType::Break => ExprKind::Break,
            TokenType::Continue => ExprKind::Continue,
            TokenType::None => ExprKind::None,
            _ => return Option::None,
        };
        self.advance();
        Some(Ok(Expr::new(self.next_id(), span, kind)))
    }

    fn parse_primary_ctor(&mut self, tok: &crate::lexer::Token, span: Option<Span>) -> Option<Result<Expr, String>> {
        match tok.token_type {
            TokenType::Some => Some(self.parse_some_expr(span)),
            TokenType::Ok => Some(self.parse_ok_expr(span)),
            TokenType::Err => Some(self.parse_err_expr(span)),
            TokenType::Todo => Some(self.parse_todo_expr(span)),
            _ => Option::None,
        }
    }

    fn parse_primary_control(&mut self) -> Option<Result<Expr, String>> {
        if self.check(TokenType::If) {
            return Some(self.parse_if_expr());
        }
        if self.check(TokenType::Match) {
            return Some(self.parse_match_expr());
        }
        if self.check(TokenType::While) {
            return Some(self.parse_while_expr());
        }
        if self.check(TokenType::For) {
            return Some(self.parse_for_expr());
        }
        if self.check_ident("do") {
            let span = self.current_span();
            self.advance();
            return Some(Err(format!("`do` blocks have been removed — use `while` for loops or remove `do` from effect fn bodies (line {})", span.line)));
        }
        if self.check(TokenType::Fan) {
            return Some(self.parse_fan_primary());
        }
        if self.at_scoped_block_head() {
            return Some(self.parse_scoped_block());
        }
        Option::None
    }

    fn parse_primary_grouping(&mut self) -> Option<Result<Expr, String>> {
        if self.check(TokenType::LBrace) {
            return Some(self.parse_brace_expr());
        }
        if self.check(TokenType::LBracket) {
            return Some(self.parse_list_expr());
        }
        if self.check(TokenType::LParen) {
            return Some(self.parse_paren_expr());
        }
        if self.check(TokenType::TypeName) {
            return Some(self.parse_type_name_expr());
        }
        Option::None
    }

    fn parse_primary_error(&mut self, tok: &crate::lexer::Token) -> Result<Expr, String> {
        if let Some(error) = self.reject_retired_range(
            "a prefix expression", "Ranges require a start: `start..<end` or `start...end`. Calls do not support argument spread. To combine lists use `xs + [item]`; `..rest` is a list-pattern rest marker in the final slot.")
        {
            return Err(error);
        }
        if tok.token_type == TokenType::Let {
            if self.pos > 0 && self.tokens[self.pos - 1].token_type == TokenType::While {
                let msg = "Almide has no `while let`";
                let hint = "Unwrap inside the loop and leave it when there is nothing more: \
                            `while true { match next { some(x) => ..., none => break } }`.";
                let diag = self.diag_error(msg, hint, "while let");
                self.errors.push(diag);
                return Err(format!("{} at line {}:{}", msg, tok.line, tok.col));
            }
            let msg = "'let' is not an expression in Almide";
            let hint = "A `let` is a statement, and Almide has no `let ... in`. To bind a temporary \
                        where a value is expected, use a block — its last expression is its value: \
                        `{ let x = expr; body }`";
            let diag = self.diag_error(msg, hint, "let-in");
            if let Some(expr) = self.recover_let_in_expr(&diag)? {
                return Ok(expr);
            }
            self.errors.push(diag.with_try("{\n    let x = 1\n    x + 1\n}"));
            return Err(format!("{} at line {}:{}", msg, tok.line, tok.col));
        }

        if tok.token_type == TokenType::In {
            let msg = "`in` does not start an expression: `let ... in <expr>` is OCaml/Haskell syntax";
            let hint = "Almide has no `in`. Bindings are statements — one `let x = expr` per line \
                        inside a block `{ ... }` — and the block's last expression is its value. \
                        Delete the `in` and keep what follows it as the last line.";
            let diag = self.diag_error(msg, hint, "let ... in").with_try("{\n    let x = 1\n    let y = 2\n    x + y\n}");
            self.errors.push(diag);
            return Err(format!("{} at line {}:{}", msg, tok.line, tok.col));
        }

        if let Some(found) = self.foreign_value() {
            return Err(format!("{} at line {}:{}\n  Hint: {}", found.message, tok.line, tok.col, found.hint));
        }

        if tok.token_type == TokenType::Eq {
            if let Some(found) = self.foreign_assignment() {
                let diag = self.diag_error(found.message, &found.hint, "assignment");
                self.errors.push(diag);
                return Err(format!("{} at line {}:{}", found.message, tok.line, tok.col));
            }
            let msg = "Assignments return Unit and can't appear here";
            let hint = "Almide assignment `x = 5` is a statement, not an expression. \
                        Use separate statements: `x = 5; let r = x` — or pick the value \
                        directly: `let r = 5`.";
            let diag = self.diag_error(msg, hint, "assignment-in-expr");
            self.errors.push(diag);
            return Err(format!("{} at line {}:{}", msg, tok.line, tok.col));
        }

        if tok.token_type == TokenType::Unknown {
            return Err(self.unknown_char_error(&tok.value.clone(), tok.line, tok.col));
        }

        Err(format!(
            "Expected expression at line {}:{} (got {:?} '{}')",
            tok.line, tok.col, tok.token_type, tok.value
        ))
    }

    fn parse_int_literal(&mut self, tok: &crate::lexer::Token, span: Option<Span>) -> Expr {
        let clean = tok.value.replace('_', "");
        let parsed: i64 = if clean.starts_with("0x") || clean.starts_with("0X") {
            i64::from_str_radix(&clean[2..], 16).unwrap_or(0)
        } else {
            clean.parse().unwrap_or(0)
        };
        Expr::new(self.next_id(), span, ExprKind::Int {
            value: serde_json::Value::Number(
                serde_json::Number::from_f64(parsed as f64)
                    .unwrap_or_else(|| serde_json::Number::from(0)),
            ),
            raw: tok.value.clone(),
        })
    }

    fn bare_ctor_fn_value(
        &mut self,
        span: Option<Span>,
        make: fn(Box<Expr>) -> ExprKind,
    ) -> Expr {
        let arg = almide_base::intern::sym("__ctor_arg");
        let var = Expr::new(self.next_id(), span, ExprKind::Ident { name: arg });
        let body = Expr::new(self.next_id(), span, make(Box::new(var)));
        Expr::new(self.next_id(), span, ExprKind::Lambda {
            params: vec![crate::ast::LambdaParam { name: arg, tuple_names: None, ty: None }],
            body: Box::new(body),
        })
    }

    fn parse_ctor_arg(&mut self, open: &crate::lexer::Token, ctx: &str) -> Result<Expr, String> {
        self.expect(TokenType::LParen)?;
        let (mut args, named_args) = self.parse_call_args()?;
        self.expect_closing(TokenType::RParen, open.line, open.col, ctx)?;
        if args.len() != 1 || !named_args.is_empty() {
            return Err(format!(
                "{} takes exactly one argument at line {}:{}\n  Hint: Write {}(value) with a single positional value",
                ctx, open.line, open.col, ctx.trim_end_matches("()"),
            ));
        }
        let mut expr = args.pop().expect("one argument");
        if matches!(expr.kind, ExprKind::Placeholder) {
            expr.kind = ExprKind::Hole;
        }
        Ok(expr)
    }

    fn parse_some_expr(&mut self, span: Option<Span>) -> Result<Expr, String> {
        self.advance();
        let open = self.current().clone();
        if open.token_type != TokenType::LParen {
            return Ok(self.bare_ctor_fn_value(span, |e| ExprKind::Some { expr: e }));
        }
        let expr = self.parse_ctor_arg(&open, "some()")?;
        Ok(Expr::new(self.next_id(), span, ExprKind::Some { expr: Box::new(expr) }))
    }

    fn parse_ok_expr(&mut self, span: Option<Span>) -> Result<Expr, String> {
        self.advance();
        let open = self.current().clone();
        if open.token_type != TokenType::LParen {
            return Ok(self.bare_ctor_fn_value(span, |e| ExprKind::Ok { expr: e }));
        }
        let expr = self.parse_ctor_arg(&open, "ok()")?;
        Ok(Expr::new(self.next_id(), span, ExprKind::Ok { expr: Box::new(expr) }))
    }

    fn parse_err_expr(&mut self, span: Option<Span>) -> Result<Expr, String> {
        self.advance();
        let open = self.current().clone();
        if open.token_type != TokenType::LParen {
            return Ok(self.bare_ctor_fn_value(span, |e| ExprKind::Err { expr: e }));
        }
        let expr = self.parse_ctor_arg(&open, "err()")?;
        Ok(Expr::new(self.next_id(), span, ExprKind::Err { expr: Box::new(expr) }))
    }

    fn parse_todo_expr(&mut self, span: Option<Span>) -> Result<Expr, String> {
        self.advance();
        let open = self.current().clone();
        self.expect(TokenType::LParen)?;
        let msg = self.current().value.clone();
        self.expect(TokenType::String)?;
        self.expect_closing(TokenType::RParen, open.line, open.col, "todo()")?;
        Ok(Expr::new(self.next_id(), span, ExprKind::Todo { message: msg }))
    }

    fn parse_paren_expr(&mut self) -> Result<Expr, String> {
        let span = Some(self.current_span());
        if self.peek_paren_lambda() {
            return self.parse_paren_lambda();
        }
        let open = self.current().clone();
        self.advance();
        let pending = self.skip_newlines_collecting();
        if self.check(TokenType::RParen) {
            self.advance();
            return Ok(Expr::new(self.next_id(), span, ExprKind::Unit));
        }
        let first = self.parse_expr()?;
        self.attach_leading_comments(first.id, pending);
        self.skip_newlines();
        if self.check(TokenType::Colon)
            && self.peek_at(1).map(|t| &t.token_type) != Some(&TokenType::Colon)
        {
            let asc_span = first.span;
            self.advance();
            let ty = self.parse_type_expr()?;
            self.expect_closing(TokenType::RParen, open.line, open.col, "type-ascribed expression")?;
            return Ok(Expr::new(self.next_id(), asc_span, ExprKind::TypeAscription {
                expr: Box::new(first),
                ty,
            }));
        }
        if self.check(TokenType::Comma) {
            let mut elements = vec![first];
            while self.check(TokenType::Comma) {
                self.advance();
                let pending = self.skip_newlines_collecting();
                if self.check(TokenType::RParen) { break; }
                let element = self.parse_expr()?;
                self.attach_leading_comments(element.id, pending);
                elements.push(element);
                self.skip_newlines();
            }
            self.expect_closing(TokenType::RParen, open.line, open.col, "tuple")?;
            return Ok(Expr::new(self.next_id(), span, ExprKind::Tuple { elements }));
        }
        self.expect_closing(TokenType::RParen, open.line, open.col, "parenthesized expression")?;
        Ok(Expr::new(self.next_id(), span, ExprKind::Paren { expr: Box::new(first) }))
    }

    fn parse_type_name_expr(&mut self) -> Result<Expr, String> {
        let tok = self.current().clone();
        let span = Some(Span { line: tok.line, col: tok.col, end_col: tok.end_col });
        let name = sym(&tok.value);
        self.advance();

        if self.check(TokenType::LBracket) && self.peek_type_args_call() {
            let ta = self.parse_type_args()?;
            let open_call = self.current().clone();
            self.advance();
            let (args, named_args) = self.parse_call_args()?;
            self.expect_closing(TokenType::RParen, open_call.line, open_call.col, "constructor call")?;
            return Ok(Expr::new(self.next_id(), span, ExprKind::Call {
                callee: Box::new(Expr::new(self.next_id(), span, ExprKind::TypeName { name })),
                args, named_args, type_args: Some(ta),
            }));
        }
        if self.check(TokenType::LParen) {
            let open_call = self.current().clone();
            self.advance();
            let (args, named_args) = self.parse_call_args()?;
            self.expect_closing(TokenType::RParen, open_call.line, open_call.col, "constructor call")?;
            return Ok(Expr::new(self.next_id(), span, ExprKind::Call {
                callee: Box::new(Expr::new(self.next_id(), span, ExprKind::TypeName { name })),
                args, named_args, type_args: None,
            }));
        }
        if self.peek_named_record() {
            self.skip_newlines();
            let open_rec = self.current().clone();
            self.advance();
            let pending = self.skip_newlines_collecting();
            if self.check(TokenType::DotDotDot) {
                return self.parse_spread_record(span, open_rec, pending);
            }
            let mut record = self.parse_record_literal(span, open_rec, pending)?;
            if let ExprKind::Record { name: record_name, .. } = &mut record.kind { *record_name = Some(name); }
            return Ok(record);
        }
        Ok(Expr::new(self.next_id(), span, ExprKind::TypeName { name }))
    }

    fn parse_while_expr(&mut self) -> Result<Expr, String> {
        let span = Some(self.current_span());
        self.advance();
        self.skip_newlines();
        let cond = self.parse_block_head(|p| p.parse_expr())?;
        self.skip_newlines();
        if self.check(TokenType::Ident) && self.current().value == "do" {
            let tok = self.current().clone();
            let diag = self.diag_error(
                "`while ... do ... done` is Pascal/Ruby syntax",
                "Almide uses `while cond { ... }` (curly braces). But `while` requires a `var` accumulator — pure/effect fns usually want recursion instead.",
                "while body",
            ).with_try(
                "// Almide `while` needs braces (not `do ... done`):\n\
                 var i = 0\n\
                 while cond(i) { i = i + 1 }\n\
                 \n\
                 // For pure fn, prefer recursion over `var` + while:\n\
                 fn loop(i: Int, acc: T) -> T =\n\
                   if !cond(i) then acc else loop(i + 1, next(acc, i))"
            );
            self.errors.push(diag);
            return Err(format!("`while ... do` is not valid in Almide at line {}:{}", tok.line, tok.col));
        }
        let open = self.current().clone();
        self.expect(TokenType::LBrace)?;
        let mut stmts = Vec::new();
        self.skip_newlines_into_stmts(&mut stmts);
        while !self.check(TokenType::RBrace) {
            stmts.push(self.parse_stmt()?);
            self.skip_newlines_into_stmts(&mut stmts);
            if self.check(TokenType::Semicolon) {
                self.advance();
                self.skip_newlines_into_stmts(&mut stmts);
            }
        }
        self.expect_closing(TokenType::RBrace, open.line, open.col, "while body")?;
        Ok(Expr::new(self.next_id(), span, ExprKind::While {
            cond: Box::new(cond), body: stmts,
        }))
    }

    pub(crate) fn parse_tuple_slot(&mut self, at: usize, opened: &mut Vec<Stmt>) -> Result<Sym, String> {
        if !self.check(TokenType::LParen) {
            return self.expect_ident_or_underscore();
        }
        let span = Some(self.current_span());
        let pattern = self.nested(|p| p.parse_destructure_tuple())?;
        let slot = sym(&format!("{TUPLE_SLOT}{at}"));
        let value = Expr::new(self.next_id(), span, ExprKind::Ident { name: slot });
        opened.push(Stmt::LetDestructure { pattern, value, mutable: false, span });
        Ok(slot)
    }

    fn parse_for_expr(&mut self) -> Result<Expr, String> {
        let span = Some(self.current_span());
        self.advance();
        let mut stmts = Vec::new();
        let (var_name, var_tuple) = if self.check(TokenType::LParen) {
            self.advance();
            let mut names = vec![self.parse_tuple_slot(0, &mut stmts)?];
            while self.check(TokenType::Comma) {
                self.advance();
                let slot = self.parse_tuple_slot(stmts.len(), &mut stmts)?;
                names.push(slot);
            }
            self.expect(TokenType::RParen)?;
            (names[0], Some(names))
        } else if self.check(TokenType::Underscore) {
            self.advance();
            (sym("_"), None)
        } else {
            (self.expect_ident()?, None)
        };
        self.expect(TokenType::In)?;
        let iterable = self.parse_block_head(|p| p.parse_expr())?;
        let open_for = self.current().clone();
        self.expect(TokenType::LBrace)?;
        self.skip_newlines_into_stmts(&mut stmts);
        while !self.check(TokenType::RBrace) {
            stmts.push(self.parse_stmt()?);
            self.skip_newlines_into_stmts(&mut stmts);
            if self.check(TokenType::Semicolon) {
                self.advance();
                self.skip_newlines_into_stmts(&mut stmts);
            }
        }
        self.expect_closing(TokenType::RBrace, open_for.line, open_for.col, "for body")?;
        Ok(Expr::new(self.next_id(), span, ExprKind::ForIn {
            var: var_name, var_tuple, iterable: Box::new(iterable), body: stmts,
        }))
    }

    fn parse_interpolation_parts(&mut self, template: &str, str_line: usize, str_col: usize, raw: Option<&str>) -> Result<Vec<StringPart>, String> {
        let mut parts = Vec::new();
        let mut lit = String::new();
        let chars: Vec<char> = template.chars().collect();
        let mut i = 0;
        let mut col_offset = 0usize;
        let raw_chars: Option<Vec<char>> = raw.map(|r| r.chars().collect());
        let mut origin = LiteralOrigin { line: str_line, col: str_col, raw: raw_chars.as_deref(), cursor: 0, newlines: 0, last_newline: None };

        while i < chars.len() {
            if chars[i] == '\\' && i + 1 < chars.len() && (chars[i + 1] == '\\' || chars[i + 1] == '$') {
                lit.push(chars[i + 1]);
                i += 2;
                col_offset += 2;
            } else if chars[i] == '$' && i + 1 < chars.len() && chars[i + 1] == '{' {
                if !lit.is_empty() {
                    parts.push(StringPart::Lit { value: std::mem::take(&mut lit) });
                }
                let part = self.parse_interpolation_expr_part(&chars, &mut i, &mut col_offset, &mut origin);
                parts.push(part);
            } else {
                col_offset += 1;
                lit.push(chars[i]);
                i += 1;
            }
        }
        if !lit.is_empty() {
            parts.push(StringPart::Lit { value: lit });
        }
        Ok(parts)
    }

    fn parse_interpolation_expr_part(
        &mut self,
        chars: &[char],
        i: &mut usize,
        col_offset: &mut usize,
        origin: &mut LiteralOrigin<'_>,
    ) -> StringPart {
        let (str_line, str_col) = (origin.line, origin.col);
        let raw_chars = origin.raw;
        let expr_col_start = *col_offset + 2;
        *i += 2;
        *col_offset += 2;
        let mut depth = 1;
        let mut expr_str = String::new();
        while *i < chars.len() && depth > 0 {
            if chars[*i] == '"' || chars[*i] == '\'' {
                let start = *i;
                *i = crate::lexer::scan_nested_string_literal(chars, *i, &mut expr_str);
                *col_offset += *i - start;
                continue;
            }
            if chars[*i] == '{' { depth += 1; }
            if chars[*i] == '}' { depth -= 1; if depth == 0 { break; } }
            expr_str.push(chars[*i]);
            *i += 1;
            *col_offset += 1;
        }
        *i += 1;
        *col_offset += 1;
        let hole_text: Vec<char> = "${".chars().chain(expr_str.chars()).chain(std::iter::once('}')).collect();
        let anchor = origin.locate(&hole_text);
        let mut tokens = crate::lexer::Lexer::tokenize(&expr_str);
        let to_parent = |c: usize| str_col + 1 + expr_col_start + (c - 1);
        for t in &mut tokens {
            match anchor {
                Some((idx, hole_line, hole_col)) => {
                    if t.line == 1 {
                        t.line = hole_line;
                        t.col = hole_col + 2 + (t.col - 1);
                        t.end_col = hole_col + 2 + (t.end_col - 1);
                    } else {
                        let shift = continuation_shift(raw_chars.unwrap_or(&[]), idx, &expr_str, t.line);
                        t.line = hole_line + t.line - 1;
                        t.col += shift;
                        t.end_col += shift;
                    }
                }
                Option::None => {
                    t.line = str_line;
                    t.col = to_parent(t.col);
                    t.end_col = to_parent(t.end_col);
                }
            }
        }
        let id_offset = self.expr_id_counter();
        let mut sub_parser = super::Parser::new_with_id_offset(tokens, id_offset)
            .with_caseless_type_names(&self.caseless_type_names)
            .with_legacy_grouping(self.legacy_grouping);
        sub_parser.depth = self.depth;
        match sub_parser.parse_single_expr() {
            Ok(parsed) => {
                self.next_expr_id = sub_parser.expr_id_counter();
                self.peak = self.peak.max(sub_parser.peak);
                for mut d in std::mem::take(&mut sub_parser.errors) {
                    if d.file.is_none() {
                        d.file = self.file.clone();
                    }
                    self.errors.push(d);
                }
                self.idents.extend(std::mem::take(&mut sub_parser.idents));
                StringPart::Expr { expr: Box::new(parsed) }
            }
            Err(e) => {
                let (reason, hint) = match e.split_once("\n  Hint: ") {
                    Some((reason, hint)) => (reason.to_string(), hint.to_string()),
                    None => {
                        let hint = sub_parser.errors.last().map(|d| d.hint.clone()).filter(|h| !h.is_empty());
                        (e, hint.unwrap_or_else(|| "Check the expression syntax inside ${...}".to_string()))
                    }
                };
                let mut diag = crate::diagnostic::Diagnostic::error(
                    format!("invalid expression in interpolation: {}", reason),
                    hint,
                    format!("${{{}}}", expr_str),
                );
                diag.file = self.file.clone();
                let (line, col) = match anchor {
                    Some((_, hole_line, hole_col)) => (hole_line, hole_col + 2),
                    Option::None => (str_line, str_col + 1 + expr_col_start),
                };
                diag.line = Some(line);
                diag.col = Some(col);
                self.errors.push(diag);
                StringPart::Lit { value: format!("${{{}}}", expr_str) }
            }
        }
    }
}

pub(crate) struct LiteralOrigin<'a> {
    pub line: usize,
    pub col: usize,
    pub raw: Option<&'a [char]>,
    pub cursor: usize,
    pub newlines: usize,
    pub last_newline: Option<usize>,
}

impl LiteralOrigin<'_> {
    fn advance_to(&mut self, raw: &[char], to: usize) {
        for (offset, c) in raw[self.cursor..to].iter().enumerate() {
            if *c == '\n' {
                self.newlines += 1;
                self.last_newline = Some(self.cursor + offset);
            }
        }
        self.cursor = to;
    }

    fn locate(&mut self, hole: &[char]) -> Option<(usize, usize, usize)> {
        let raw = self.raw?;
        let idx = find_hole(raw, self.cursor, hole)?;
        self.advance_to(raw, idx);
        let col = match self.last_newline {
            Option::None => self.col + idx,
            Some(nl) => idx - nl,
        };
        let found = (idx, self.line + self.newlines, col);
        self.advance_to(raw, idx + hole.len());
        Some(found)
    }
}

fn find_hole(raw: &[char], from: usize, hole: &[char]) -> Option<usize> {
    if hole.is_empty() || from >= raw.len() { return None; }
    (from..raw.len().checked_sub(hole.len())? + 1).find(|&j| raw[j..j + hole.len()] == *hole)
}

fn continuation_shift(raw: &[char], hole_idx: usize, expr_str: &str, sub_line: usize) -> usize {
    let raw_line_no = raw[..hole_idx.min(raw.len())].iter().filter(|c| **c == '\n').count() + sub_line - 1;
    let raw_line = raw.split(|c| *c == '\n').nth(raw_line_no);
    let decoded_line = expr_str.split('\n').nth(sub_line - 1);
    match (raw_line, decoded_line) {
        (Some(r), Some(d)) => {
            let raw_ws = r.iter().take_while(|c| c.is_whitespace()).count();
            let decoded_ws = d.chars().take_while(|c| c.is_whitespace()).count();
            raw_ws.saturating_sub(decoded_ws)
        }
        _ => 0,
    }
}
