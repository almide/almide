use crate::lexer::TokenType;
use crate::ast::*;
use crate::ast::ExprKind;
use crate::intern::{Sym, sym};
use super::Parser;

impl Parser {
    pub(crate) fn parse_expr(&mut self) -> Result<Expr, String> {
        self.enter_depth()?;
        let result = self.parse_expr_bp(0).and_then(|cond| self.parse_ternary_rest(cond));
        self.exit_depth();
        result
    }

    fn rust_macro_bang(&mut self, callee: &Expr) -> bool {
        let ExprKind::Ident { name } = &callee.kind else { return false };
        let name = name.as_str();
        if !matches!(name, "println" | "eprintln" | "panic" | "assert" | "assert_eq") {
            return false;
        }
        let bang = self.current();
        let adjacent = |a: &crate::lexer::Token, b: &crate::lexer::Token| a.line == b.line && a.end_col == b.col;
        let opens = self.peek_at(1).is_some_and(|n| n.token_type == TokenType::LParen && adjacent(bang, n));
        if bang.token_type != TokenType::Bang || self.pos == 0 || !adjacent(&self.tokens[self.pos - 1], bang) || !opens {
            return false;
        }
        let diag = self.diag_error(
            format!("'{name}!' is a Rust macro, not Almide: write {name}(…)"),
            "Almide has no macros: call the function directly. `!` after a call propagates an error in an `effect fn`.",
            "call",
        ).with_try("println(\"hi\")");
        self.errors.push(diag);
        self.advance();
        true
    }

    fn parse_ternary_rest(&mut self, cond: Expr) -> Result<Expr, String> {
        if !self.ternary_follows() { return Ok(cond); }
        if let Some(found) = self.foreign_optional_index() {
            let diag = self.diag_error(found.message, found.hint, "index");
            self.errors.push(diag);
            self.advance();
            self.parse_expr()?;
            return Ok(Expr::new(self.next_id(), cond.span, ExprKind::Error));
        }
        let span = cond.span;
        let diag = self.diag_error(
            "'c ? a : b' is not Almide: use 'if c then a else b'",
            "Almide's conditional is an expression: `if c then a else b`. A postfix `?` converts a Result to an Option.",
            "if",
        ).with_try("if x > 0 then 1 else 2");
        self.errors.push(diag);
        self.advance();
        let then = self.parse_expr_bp(0)?;
        self.expect(TokenType::Colon)?;
        let else_ = self.parse_expr()?;
        Ok(Expr::new(self.next_id(), span, ExprKind::If {
            cond: Box::new(cond), then: Box::new(then), else_: Box::new(else_),
        }))
    }

    pub(crate) fn ternary_follows(&self) -> bool {
        if !self.check(TokenType::Question) || self.newline_before_current() { return false; }
        let q = self.current();
        self.peek_at(1).is_some_and(|t| t.line == q.line && matches!(t.token_type,
            TokenType::Int | TokenType::Float | TokenType::String | TokenType::InterpolatedString
            | TokenType::Ident | TokenType::TypeName | TokenType::True | TokenType::False
            | TokenType::LParen | TokenType::LBracket))
    }

    pub(crate) fn parse_or(&mut self) -> Result<Expr, String> {
        self.parse_expr_bp(0)
    }

    pub(crate) fn infix_bp(tt: &TokenType) -> Option<(u8, u8)> {
        match tt {
            TokenType::Or               => Some((2,  3)),
            TokenType::And              => Some((4,  5)),
            TokenType::EqEq  | TokenType::BangEq
            | TokenType::LAngle | TokenType::RAngle
            | TokenType::LtEq  | TokenType::GtEq
                                        => Some((6,  7)),
            TokenType::QuestionQuestion => Some((9,  8)),
            TokenType::PipeArrow        => Some((10, 25)),
            TokenType::DotDotLt         => Some((12, 12)),
            TokenType::DotDotDot        => Some((12, 12)),
            TokenType::DotDot           => Some((12, 12)),
            TokenType::DotDotEq         => Some((12, 12)),
            TokenType::Plus | TokenType::Minus
            | TokenType::PlusPlus       => Some((14, 15)),
            TokenType::Star | TokenType::Slash
            | TokenType::Percent        => Some((16, 17)),
            TokenType::Caret            => Some((19, 18)),
            TokenType::ComposeArrow     => Some((25, 26)),
            _ => None,
        }
    }

    pub(crate) fn legacy_infix_bp(tt: &TokenType) -> Option<(u8, u8)> {
        match tt {
            TokenType::Or               => Some((2,  3)),
            TokenType::And              => Some((4,  5)),
            TokenType::EqEq  | TokenType::BangEq
            | TokenType::LAngle | TokenType::RAngle
            | TokenType::LtEq  | TokenType::GtEq
                                        => Some((6,  7)),
            TokenType::PipeArrow        => Some((8,  25)),
            TokenType::DotDotLt | TokenType::DotDotDot
            | TokenType::DotDot | TokenType::DotDotEq
                                        => Some((10, 10)),
            TokenType::Plus | TokenType::Minus
            | TokenType::PlusPlus       => Some((12, 13)),
            TokenType::Star | TokenType::Slash
            | TokenType::Percent        => Some((14, 15)),
            TokenType::Caret            => Some((17, 16)),
            TokenType::ComposeArrow     => Some((25, 26)),
            _ => None,
        }
    }

    fn bp(&self, tt: &TokenType) -> Option<(u8, u8)> {
        if self.legacy_grouping { Self::legacy_infix_bp(tt) } else { Self::infix_bp(tt) }
    }

    pub(crate) const INFIX_TOKENS: &'static [TokenType] = &[
        TokenType::Or, TokenType::And,
        TokenType::PipePipe, TokenType::AmpAmp,
        TokenType::EqEq, TokenType::BangEq, TokenType::LtEq, TokenType::GtEq,
        TokenType::LAngle, TokenType::RAngle,
        TokenType::QuestionQuestion,
        TokenType::PipeArrow, TokenType::ComposeArrow,
        TokenType::DotDot, TokenType::DotDotEq, TokenType::DotDotLt,
        TokenType::Plus, TokenType::Minus, TokenType::PlusPlus,
        TokenType::Star, TokenType::Slash, TokenType::Percent,
        TokenType::Caret,
    ];

    const LEGACY_INFIX_TOKENS: &'static [TokenType] = &[
        TokenType::Or, TokenType::And,
        TokenType::PipePipe, TokenType::AmpAmp,
        TokenType::EqEq, TokenType::BangEq, TokenType::LtEq, TokenType::GtEq,
        TokenType::LAngle, TokenType::RAngle,
        TokenType::PipeArrow, TokenType::ComposeArrow,
        TokenType::DotDot, TokenType::DotDotEq, TokenType::DotDotLt,
        TokenType::Plus, TokenType::Minus, TokenType::PlusPlus,
        TokenType::Star, TokenType::Slash, TokenType::Percent,
        TokenType::Caret,
    ];

    fn skip_infix_continuation_newlines(&mut self) -> Vec<super::GapComment> {
        let saved_before_skip = self.pos;
        let infix_tokens = if self.legacy_grouping { Self::LEGACY_INFIX_TOKENS } else { Self::INFIX_TOKENS };
        let gap = self.skip_newlines_if_followed_by_any(infix_tokens);
        if self.pos != saved_before_skip
            && self.check(TokenType::Minus)
            && self.minus_attached_to_operand()
        {
            self.pos = saved_before_skip;
            return Vec::new();
        }
        gap
    }

    fn respell_c_style_boolean_operator(&mut self) {
        let (word, tt) = match self.current().token_type {
            TokenType::PipePipe => ("or", TokenType::Or),
            TokenType::AmpAmp => ("and", TokenType::And),
            TokenType::Bang => ("not", TokenType::Not),
            _ => return,
        };
        let op = self.current().value.clone();
        let hint = self.check_hint(None, super::hints::HintScope::Expression);
        let (message, hint) = match hint {
            Some(h) => (h.message.unwrap_or_else(|| format!("'{op}' is not valid in Almide")), h.hint),
            None => (format!("'{op}' is not valid in Almide"), format!("Use '{word}'.")),
        };
        let diag = self.diag_error(message, hint, "operator").with_try(format!("a {word} b"));
        self.errors.push(diag);
        let tok = &mut self.tokens[self.pos];
        tok.token_type = tt;
        tok.value = word.to_string();
    }

    fn reject_chained_comparison(&mut self, tt: &TokenType) -> Result<(), String> {
        let is_cmp = |t: &TokenType| matches!(t, TokenType::EqEq | TokenType::BangEq
            | TokenType::LAngle | TokenType::RAngle
            | TokenType::LtEq | TokenType::GtEq);
        if !is_cmp(tt) || !is_cmp(&self.current().token_type) {
            return Ok(());
        }
        let tok = self.current();
        Err(format!(
            "Chained comparison operators are not allowed at line {}:{}\n  Hint: Use 'and' to combine comparisons. Write: a < b and b < c",
            tok.line, tok.col
        ))
    }

    fn parse_expr_bp(&mut self, min_bp: u8) -> Result<Expr, String> {
        self.run_scope(|p| p.parse_infix_run(min_bp))
    }

    fn parse_infix_run(&mut self, min_bp: u8) -> Result<Expr, String> {
        let mut left = self.parse_unary()?;

        loop {
            let gap = self.skip_infix_continuation_newlines();
            if !gap.is_empty() {
                self.pending_gap = Some((self.pos, gap));
            }
            if matches!(self.current().token_type, TokenType::PipePipe | TokenType::AmpAmp) {
                self.respell_c_style_boolean_operator();
            }

            let tt = self.current().token_type.clone();
            let Some((l_bp, r_bp)) = self.bp(&tt) else { break };
            if l_bp < min_bp { break; }

            let mut gap = match self.pending_gap.take() {
                Some((at, gap)) if at == self.pos => gap,
                other => {
                    self.pending_gap = other;
                    Vec::new()
                }
            };
            let op_on_new_line = self.newline_before_current();
            let span = Some(self.current_span());
            let op_tok = self.current().clone();
            self.advance();
            for c in self.walk_newline_run() {
                gap.push(super::GapComment { own_line: c.own_line || op_on_new_line, ..c });
            }
            self.attach_gap_comments(left.id, gap);
            let below = self.peak;

            if tt == TokenType::PipeArrow
                && self.check(TokenType::Match)
                && self.peek_at(1).map(|t| &t.token_type) == Some(&TokenType::LBrace)
            {
                left = self.parse_pipe_match(left, span)?;
                self.reach(below + 1)?;
                continue;
            }

            if tt == TokenType::QuestionQuestion && !self.coalesce_fallback_follows(&op_tok) {
                continue;
            }

            let right = self.nested(|p| p.parse_expr_bp(r_bp))?;

            left = self.build_infix_node(tt, span, &op_tok, left, right);
            self.reach(below + 1)?;

            self.reject_chained_comparison(&tt)?;
            reject_chained_range(&left)?;
        }

        Ok(left)
    }

    fn minus_attached_to_operand(&self) -> bool {
        if !self.check(TokenType::Minus) { return false; }
        let cur = self.current();
        let Some(next) = self.peek_at(1) else { return false; };
        next.line == cur.line && next.col == cur.end_col
    }

    fn parse_pipe_match(&mut self, left: Expr, span: Option<Span>) -> Result<Expr, String> {
        self.advance();
        self.skip_newlines();
        self.expect(TokenType::LBrace)?;
        self.skip_newlines();
        let mut arms = Vec::new();
        while !self.check(TokenType::RBrace) {
            arms.push(self.parse_match_arm()?);
            self.skip_newlines();
            if self.check(TokenType::Comma) { self.advance(); self.skip_newlines(); }
        }
        self.expect(TokenType::RBrace)?;
        Ok(Expr::new(self.next_id(), span, ExprKind::Match {
            subject: Box::new(left), arms,
        }))
    }

    fn build_infix_node(
        &mut self,
        tt: TokenType,
        span: Option<Span>,
        op_tok: &crate::lexer::Token,
        left: Expr,
        right: Expr,
    ) -> Expr {
        match tt {
            TokenType::PipeArrow => Expr::new(self.next_id(), span, ExprKind::Pipe {
                left: Box::new(left), right: Box::new(right),
            }),
            TokenType::ComposeArrow => Expr::new(self.next_id(), span, ExprKind::Compose {
                left: Box::new(left), right: Box::new(right),
            }),
            TokenType::QuestionQuestion => Expr::new(self.next_id(), span, ExprKind::UnwrapOr {
                expr: Box::new(left), fallback: Box::new(right),
            }),
            TokenType::DotDotLt => Expr::new(self.next_id(), span, ExprKind::Range {
                start: Box::new(left), end: Box::new(right), inclusive: false,
            }),
            TokenType::DotDotDot => Expr::new(self.next_id(), span, ExprKind::Range {
                start: Box::new(left), end: Box::new(right), inclusive: true,
            }),
            TokenType::DotDot | TokenType::DotDotEq => {
                let (op_line, op_col, op_end_col) = (op_tok.line, op_tok.col, op_tok.end_col);
                let inclusive = tt == TokenType::DotDotEq;
                let new_spelling = if inclusive { "..." } else { "..<" };
                let mut d = crate::diagnostic::Diagnostic::error(
                    format!(
                        "'{}' was retired: {} ranges are written '{}'",
                        op_tok.value,
                        if inclusive { "end-inclusive" } else { "end-exclusive" },
                        new_spelling,
                    ),
                    "run `almide fix` on this file to migrate every range mechanically",
                    "range expression",
                ).with_code("E031")
                 .with_machine_fix(op_line, op_col, op_end_col, new_spelling);
                if let Some(f) = &self.file { d.file = Some(f.clone()); }
                d.line = Some(op_line);
                d.col = Some(op_col);
                d.end_col = Some(op_end_col);
                self.errors.push(d);
                Expr::new(self.next_id(), span, ExprKind::Range {
                    start: Box::new(left), end: Box::new(right), inclusive,
                })
            }
            _ => Expr::new(self.next_id(), span, ExprKind::Binary {
                op: sym(&op_tok.value), left: Box::new(left), right: Box::new(right),
            }),
        }
    }

    fn parse_unary(&mut self) -> Result<Expr, String> {
        if self.check(TokenType::Minus) {
            let span = Some(self.current_span());
            self.advance();
            let operand = self.nested(|p| p.parse_unary())?;
            return Ok(Expr::new(self.next_id(), span, ExprKind::Unary {
                op: sym("-"), operand: Box::new(operand),
            }));
        }
        if self.check(TokenType::Not) {
            let span = Some(self.current_span());
            self.advance();
            let operand = self.nested(|p| p.parse_unary())?;
            return Ok(Expr::new(self.next_id(), span, ExprKind::Unary {
                op: sym("not"), operand: Box::new(operand),
            }));
        }
        if self.check(TokenType::Bang) {
            self.respell_c_style_boolean_operator();
            return self.parse_unary();
        }
        self.parse_postfix()
    }

    pub(crate) fn parse_postfix(&mut self) -> Result<Expr, String> {
        self.run_scope(|p| p.parse_postfix_run())
    }

    fn parse_postfix_run(&mut self) -> Result<Expr, String> {
        let leading = self.take_inline_comments(self.pos, crate::parser::CommentSide::Leading);
        let mut expr = self.parse_primary()?;
        loop {
            let mut gap = self.skip_newlines_if_method_chain();
            if self.legacy_grouping {
                gap.extend(self.skip_newlines_if_followed_by_any(&[TokenType::QuestionQuestion]));
            }
            self.attach_gap_comments(expr.id, gap);
            let below = self.peak;
            let (next, consumed) = self.parse_one_postfix(expr)?;
            expr = next;
            if !consumed { break; }
            self.reach(below + 1)?;
        }
        let trailing = self.take_inline_comments(self.pos, crate::parser::CommentSide::Trailing);
        self.attach_comments(expr.id, leading, trailing);
        Ok(expr)
    }

    fn take_inline_comments(&mut self, at: usize, side: crate::parser::CommentSide) -> Vec<String> {
        let Some(slot) = self.inline_comments.get_mut(&at) else { return Vec::new() };
        let mut taken = Vec::new();
        slot.retain(|(text, s)| {
            if *s == side {
                taken.push(text.clone());
                false
            } else {
                true
            }
        });
        if slot.is_empty() {
            self.inline_comments.remove(&at);
        }
        taken
    }

    fn attach_comments(&mut self, id: ExprId, leading: Vec<String>, trailing: Vec<String>) {
        if leading.is_empty() && trailing.is_empty() {
            return;
        }
        let slot = self.expr_comments.entry(id).or_default();
        slot.leading.extend(leading);
        slot.trailing.extend(trailing);
    }

    fn parse_one_postfix(&mut self, expr: Expr) -> Result<(Expr, bool), String> {
        if self.check(TokenType::Dot) {
            return Ok((self.parse_postfix_dot(expr)?, true));
        }
        if self.check(TokenType::LBracket) && self.peek_type_args_call() {
            return Ok((self.parse_postfix_type_args_call(expr)?, true));
        }
        if self.check(TokenType::LBracket) && !self.newline_before_current() {
            return Ok((self.parse_postfix_index(expr)?, true));
        }
        if self.check(TokenType::LParen) && !self.newline_before_current() {
            return Ok((self.parse_postfix_call(expr)?, true));
        }
        self.parse_postfix_unwrap_op(expr)
    }

    fn parse_postfix_type_args_call(&mut self, expr: Expr) -> Result<Expr, String> {
        let span = Some(self.current_span());
        let ta = self.parse_type_args()?;
        self.expect(TokenType::LParen)?;
        let (args, named_args) = self.parse_call_args()?;
        self.expect(TokenType::RParen)?;
        Ok(Expr::new(self.next_id(), span, ExprKind::Call {
            callee: Box::new(expr), args, named_args, type_args: Some(ta),
        }))
    }

    fn parse_postfix_index(&mut self, expr: Expr) -> Result<Expr, String> {
        let span = Some(self.current_span());
        let open = self.current().clone();
        self.advance();
        let index = self.parse_expr()?;
        self.expect_closing(TokenType::RBracket, open.line, open.col, "index access")?;
        Ok(Expr::new(self.next_id(), span, ExprKind::IndexAccess {
            object: Box::new(expr), index: Box::new(index),
        }))
    }

    fn coalesce_fallback_follows(&mut self, qq: &crate::lexer::Token) -> bool {
        let qq_tok = (qq.line, qq.col, qq.end_col);
        let terminal = matches!(self.current().token_type, TokenType::RBrace | TokenType::EOF);
        let crosses_line = !terminal && self.delim_depth == 0 && self.current().line != qq_tok.0;
        if !terminal && !crosses_line {
            return true;
        }
        let mut d = if terminal {
            crate::diagnostic::Diagnostic::error(
                "`??` is missing its fallback operand",
                "Write the default after ??: `expr ?? fallback`",
                "?? fallback",
            )
        } else {
            crate::diagnostic::Diagnostic::error(
                "the ?? fallback is not on this line",
                "Write the fallback on the same line as `??`; for a multiline \
                 fallback wrap the whole expression in parentheses with `??` \
                 trailing:\n        (expr ??\n          fallback)",
                "?? fallback",
            )
        }
        .with_code("E038");
        if let Some(f) = &self.file { d.file = Some(f.clone()); }
        d.line = Some(qq_tok.0);
        d.col = Some(qq_tok.1);
        d.end_col = Some(qq_tok.2);
        self.errors.push(d);
        !terminal
    }

    fn parse_unwrap_or_postfix(&mut self, expr: Expr) -> Result<(Expr, bool), String> {
        let span = Some(self.current_span());
        let qq = self.current().clone();
        self.advance();
        self.skip_newlines();
        if !self.coalesce_fallback_follows(&qq) {
            return Ok((expr, true));
        }
        let fallback = self.parse_unary()?;
        Ok((Expr::new(self.next_id(), span, ExprKind::UnwrapOr {
            expr: Box::new(expr), fallback: Box::new(fallback),
        }), true))
    }

    fn parse_postfix_unwrap_op(&mut self, expr: Expr) -> Result<(Expr, bool), String> {
        if self.rust_macro_bang(&expr) {
            return Ok((expr, true));
        }
        if self.check(TokenType::Bang) && !self.newline_before_current() {
            let span = Some(self.current_span());
            self.advance();
            return Ok((Expr::new(self.next_id(), span, ExprKind::Unwrap {
                expr: Box::new(expr),
            }), true));
        }
        if self.legacy_grouping && self.check(TokenType::QuestionQuestion) {
            return self.parse_unwrap_or_postfix(expr);
        }
        if self.check(TokenType::QuestionDot) && !self.newline_before_current() {
            let span = Some(self.current_span());
            self.advance();
            let field = self.expect_any_name()?;
            return Ok((Expr::new(self.next_id(), span, ExprKind::OptionalChain {
                expr: Box::new(expr), field,
            }), true));
        }
        if self.check(TokenType::Question) && !self.newline_before_current() && !self.ternary_follows() {
            let span = Some(self.current_span());
            self.advance();
            return Ok((Expr::new(self.next_id(), span, ExprKind::ToOption {
                expr: Box::new(expr),
            }), true));
        }
        Ok((expr, false))
    }

    fn parse_postfix_dot(&mut self, expr: Expr) -> Result<Expr, String> {
        let dot_span = self.current_span();
        self.advance();
        self.skip_newlines();
        if self.check(TokenType::Int) {
            let idx_str = self.current().value.clone();
            self.advance();
            let index = idx_str.parse::<usize>().map_err(|_| {
                format!("invalid tuple index '{}' at line {:?}", idx_str, dot_span)
            })?;
            return Ok(Expr::new(self.next_id(), Some(dot_span), ExprKind::TupleIndex {
                object: Box::new(expr), index,
            }));
        }
        if self.check(TokenType::Float) {
            let tok = self.current();
            let (a, b) = tok.value.split_once('.').unwrap_or((tok.value.as_str(), ""));
            if !a.is_empty() && !b.is_empty() && a.bytes().all(|c| c.is_ascii_digit()) && b.bytes().all(|c| c.is_ascii_digit()) {
                return Err(format!(
                    "Chained tuple index at line {}:{}: `.{}` lexes as the float literal '{}', not two projections.\n  Hint: parenthesize the first projection — `(x.{}).{}`",
                    tok.line, tok.col, tok.value, tok.value, a, b
                ));
            }
        }
        let field_span = self.current_span();
        let field = self.expect_any_name()?;
        let full_span = match expr.span {
            Some(obj_span) if obj_span.line == field_span.line => Span {
                line: field_span.line,
                col: obj_span.col,
                end_col: field_span.end_col,
            },
            _ => field_span,
        };
        let is_qualified_record = (field.as_str().starts_with(char::is_uppercase)
            || super::caseless::is_caseless_name(field.as_str()))
            && matches!(&expr.kind, ExprKind::Ident { .. })
            && self.peek_named_record();
        if is_qualified_record {
            return self.parse_postfix_qualified_record(expr, field, full_span);
        }
        Ok(Expr::new(self.next_id(), Some(full_span), ExprKind::Member {
            object: Box::new(expr), field,
        }))
    }

    fn parse_postfix_qualified_record(&mut self, expr: Expr, field: Sym, full_span: Span) -> Result<Expr, String> {
        let module_name = match &expr.kind {
            ExprKind::Ident { name } => name.as_str().to_string(),
            _ => String::new(),
        };
        let qualified = sym(&format!("{}.{}", module_name, field));
        let open_rec = self.current().clone();
        self.advance();
        self.skip_newlines();
        if self.check(TokenType::DotDotDot) {
            self.advance();
            let base = self.parse_expr()?;
            let mut fields = Vec::new();
            while self.check(TokenType::Comma) {
                self.advance(); self.skip_newlines();
                if self.check(TokenType::RBrace) { break; }
                let fname = self.expect_any_name()?;
                self.expect(TokenType::Colon)?;
                self.skip_newlines();
                let fval = self.parse_expr()?;
                fields.push(FieldInit { name: fname, value: fval });
            }
            self.skip_newlines();
            self.expect_closing(TokenType::RBrace, open_rec.line, open_rec.col, "spread record")?;
            Ok(Expr::new(self.next_id(), Some(full_span), ExprKind::SpreadRecord {
                base: Box::new(base), fields,
            }))
        } else {
            let mut fields = Vec::new();
            while !self.check(TokenType::RBrace) {
                self.skip_newlines();
                let fname = self.expect_any_name()?;
                if self.check(TokenType::Colon) {
                    self.advance(); self.skip_newlines();
                    let fval = self.parse_expr()?;
                    fields.push(FieldInit { name: fname, value: fval });
                } else {
                    fields.push(FieldInit {
                        name: fname.clone(),
                        value: Expr::new(self.next_id(), None, ExprKind::Ident { name: fname }),
                    });
                }
                self.skip_newlines();
                if self.check(TokenType::Comma) { self.advance(); self.skip_newlines(); }
            }
            self.expect_closing(TokenType::RBrace, open_rec.line, open_rec.col, "record construction")?;
            Ok(Expr::new(self.next_id(), Some(full_span), ExprKind::Record { name: Some(qualified), fields }))
        }
    }

    fn parse_postfix_call(&mut self, expr: Expr) -> Result<Expr, String> {
        let open = self.current().clone();
        let open_span = self.current_span();
        self.advance();
        let (args, named_args) = self.parse_call_args()?;
        let close_span = self.current_span();
        self.expect_closing(TokenType::RParen, open.line, open.col, "function call")?;
        let full_span = match (expr.span, close_span.line == open_span.line) {
            (Some(callee_span), true) if callee_span.line == open_span.line => Some(Span {
                line: callee_span.line,
                col: callee_span.col,
                end_col: close_span.end_col,
            }),
            _ => Some(open_span),
        };
        Ok(Expr::new(self.next_id(), full_span, ExprKind::Call {
            callee: Box::new(expr), args, named_args, type_args: None,
        }))
    }

    pub(crate) fn parse_call_args(&mut self) -> Result<(Vec<Expr>, Vec<(Sym, Expr)>), String> {
        let mut args = Vec::new();
        let mut named_args = Vec::new();
        let pending = self.skip_newlines_collecting();
        if self.check(TokenType::RParen) { return Ok((args, named_args)); }
        self.parse_one_call_arg(&mut args, &mut named_args)?;
        if let Some(last) = named_args.last().map(|(_, e)| e).or_else(|| args.last()) {
            self.attach_leading_comments(last.id, pending);
        }
        while self.check(TokenType::Comma) {
            self.advance();
            let pending = self.skip_newlines_collecting();
            if self.check(TokenType::RParen) { break; }
            self.parse_one_call_arg(&mut args, &mut named_args)?;
            if let Some(last) = named_args.last().map(|(_, e)| e).or_else(|| args.last()) {
                self.attach_leading_comments(last.id, pending);
            }
        }
        self.skip_newlines();
        if !self.check(TokenType::RParen) && !self.check(TokenType::EOF) {
            if let Some(result) = self.check_hint(None, super::hints::HintScope::CallArgs) {
                let tok = self.current();
                let msg = result.message.as_deref().unwrap_or("Unexpected token in arguments");
                return Err(format!("{} at line {}:{}\n  Hint: {}", msg, tok.line, tok.col, result.hint));
            }
        }
        Ok((args, named_args))
    }

    fn parse_one_call_arg(&mut self, args: &mut Vec<Expr>, named_args: &mut Vec<(Sym, Expr)>) -> Result<(), String> {
        if self.check(TokenType::Underscore) {
            let span = Some(self.current_span());
            self.advance();
            args.push(Expr::new(self.next_id(), span, ExprKind::Placeholder));
            return Ok(());
        }
        if self.check(TokenType::Ident)
            && self.peek_at(1).map(|t| &t.token_type) == Some(&TokenType::Colon)
            && self.peek_at(2).map(|t| &t.token_type) != Some(&TokenType::Colon)
        {
            let name = self.advance_and_get_sym();
            self.advance();
            self.skip_newlines();
            let value = self.parse_expr()?;
            named_args.push((name, value));
        } else {
            if !named_args.is_empty() {
                let tok = self.current();
                return Err(format!("positional argument after named argument at line {}:{}", tok.line, tok.col));
            }
            let expr = self.parse_expr()?;
            if self.check(TokenType::Colon) && self.peek_at(1).map(|t| &t.token_type) != Some(&TokenType::Colon) {
                let span = expr.span;
                self.advance();
                let ty = self.parse_type_expr()?;
                args.push(Expr::new(self.next_id(), span, ExprKind::TypeAscription {
                    expr: Box::new(expr), ty,
                }));
            } else {
                args.push(expr);
            }
        }
        Ok(())
    }
}

fn reject_chained_range(left: &Expr) -> Result<(), String> {
    let ExprKind::Range { start, end, .. } = &left.kind else { return Ok(()) };
    if !matches!(start.kind, ExprKind::Range { .. })
        && !matches!(end.kind, ExprKind::Range { .. })
    {
        return Ok(());
    }
    let (line, col) = left.span.map(|s| (s.line, s.col)).unwrap_or((0, 0));
    Err(format!(
        "Chained range operators are not allowed at line {}:{}\n  Hint: A range has one start and one end. Write: 0..<2",
        line, col
    ))
}
