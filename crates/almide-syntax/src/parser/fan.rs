use crate::lexer::TokenType;
use crate::ast::*;
use crate::ast::ExprKind;
use crate::intern::sym;
use super::Parser;

impl Parser {
    pub(crate) fn parse_fan_primary(&mut self) -> Result<Expr, String> {
        let head_is = |p: &Self, name: &str| {
            p.peek_at(1).is_some_and(|t| t.token_type == TokenType::Dot)
                && p.peek_at(2).is_some_and(|t| t.value == name)
        };
        let head_then = |p: &Self, tt: TokenType| {
            p.peek_at(3).is_some_and(|t| t.token_type == tt)
        };
        if head_is(self, "bounded") {
            return self.parse_fan_bounded_head();
        }
        if head_is(self, "timeout") && head_then(self, TokenType::LParen) {
            return self.parse_fan_timeout_head();
        }
        if head_is(self, "min") {
            return self.parse_fan_race_head("fan.min");
        }
        if head_is(self, "race") && !self.fan_race_is_legacy_thunk_call() {
            self.reject_renamed_fan_head("race");
            return self.parse_fan_race_head("fan.race");
        }
        if head_is(self, "settle") && head_then(self, TokenType::LBrace) {
            return self.parse_fan_settle_head();
        }
        if head_is(self, "any") && head_then(self, TokenType::LBrace) {
            self.reject_renamed_fan_head("any");
            return self.parse_fan_any_block_head();
        }
        if self.peek_at(1).is_some_and(|t| t.token_type == TokenType::Dot) {
            let span = Some(self.current_span());
            self.advance();
            return Ok(Expr::new(self.next_id(), span, ExprKind::Ident { name: sym("fan") }));
        }
        self.advance();
        self.parse_fan_block()
    }

    fn reject_renamed_fan_head(&mut self, head: &str) {
        let (message, hint) = renamed_fan_head_text(head);
        let diagnostic = self.diag_error(message, hint, format!("fan.{head}")).with_code("E027");
        self.errors.push(diagnostic);
    }

    fn fan_race_is_legacy_thunk_call(&self) -> bool {
        if !self.peek_at(3).is_some_and(|t| t.token_type == TokenType::LParen) {
            return false;
        }
        let mut depth = 0usize;
        let mut i = 3;
        while let Some(t) = self.peek_at(i) {
            match t.token_type {
                TokenType::LParen | TokenType::LBracket | TokenType::LBrace => depth += 1,
                TokenType::RParen | TokenType::RBracket | TokenType::RBrace => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                TokenType::EOF => return false,
                _ => {}
            }
            i += 1;
        }
        let mut j = i + 1;
        while self.peek_at(j).is_some_and(|t| t.token_type == TokenType::Newline) {
            j += 1;
        }
        let has_lambda_arg = (3..i).any(|k| self.peek_at(k).is_some_and(|t| t.token_type == TokenType::FatArrow));
        !has_lambda_arg && !self.peek_at(j).is_some_and(|t| t.token_type == TokenType::LBrace)
    }

    fn eat_fan_head(&mut self) -> Option<Span> {
        let span = Some(self.current_span());
        self.advance();
        self.advance();
        self.advance();
        span
    }

    fn legacy_fan_call(&mut self, span: Option<Span>, head: &str, args: Vec<Expr>) -> Expr {
        let fan_ident = Expr::new(self.next_id(), span, ExprKind::Ident { name: sym("fan") });
        let member = Expr::new(self.next_id(), span, ExprKind::Member {
            object: Box::new(fan_ident),
            field: sym(head),
        });
        Expr::new(self.next_id(), span, ExprKind::Call {
            callee: Box::new(member),
            args,
            named_args: Vec::new(),
            type_args: None,
        })
    }

    fn parse_fan_arm_block(&mut self, label: &str, ban_hint: &str) -> Result<Vec<Expr>, String> {
        let open = self.current().clone();
        self.expect(TokenType::LBrace)?;
        let mut arms = Vec::new();
        self.skip_newlines();
        while !self.check(TokenType::RBrace) && !self.check(TokenType::EOF) {
            let tok = self.current().clone();
            if matches!(tok.token_type, TokenType::Let | TokenType::Var | TokenType::For | TokenType::While) {
                return Err(format!("`{}` is not allowed inside {label} at line {}:{}\n  Hint: {ban_hint}", tok.value, tok.line, tok.col));
            }
            arms.push(self.parse_expr()?);
            self.skip_newlines();
            if self.check(TokenType::Semicolon) {
                return Err(self.fan_arm_semicolon_error(label));
            }
            if self.check(TokenType::Comma) {
                self.advance();
                self.skip_newlines();
            }
        }
        self.expect_closing(TokenType::RBrace, open.line, open.col, &format!("{label} block"))?;
        if arms.is_empty() {
            return Err(format!("{label} must contain at least one arm at line {}:{}", open.line, open.col));
        }
        Ok(arms)
    }

    pub(crate) fn fan_arm_semicolon_error(&self, label: &str) -> String {
        let tok = self.current();
        format!(
            "{label} arms are separated by `,` or a newline, not `;`, at line {}:{}\n  Hint: arms run as parallel siblings — `;` is the sequencing separator and stays legal only INSIDE a block arm: {{ let x = f(); g(x) }}",
            tok.line, tok.col
        )
    }

    fn parse_fan_bounded_head(&mut self) -> Result<Expr, String> {
        let span = self.eat_fan_head();
        self.expect(TokenType::LParen)?;
        let budget = self.parse_expr()?;
        if self.check(TokenType::Comma) {
            let (line, col) = (self.current().line, self.current().col);
            if self.extra_head_args_end_in_mapper()? {
                return Err(format!(
                    "fan.bounded has no mapper form — it meters a single BODY, at line {line}:{col}\n  Hint: meter per element by composing: xs |> fan.map((x) => fan.bounded(compute.ms(100)) {{ work(x) }} )"));
            }
            return Err(format!(
                "fan.bounded takes a BLOCK, not a thunk argument, at line {line}:{col}\n  Hint: fan.bounded(compute.ms(100)) {{ work(x) }} — drop the `() =>` wrapper; the braces are the region"));
        }
        self.expect(TokenType::RParen)?;
        self.skip_newlines();
        if !self.check(TokenType::LBrace) {
            return Err(format!(
                "fan.bounded requires a body block at line {}:{}\n  Hint: fan.bounded(compute.ms(100)) {{ work(x) }}",
                self.current().line, self.current().col));
        }
        let body = self.parse_brace_expr()?;
        Ok(Expr::new(self.next_id(), span, ExprKind::FanBounded {
            budget: Box::new(budget),
            body: Box::new(body),
        }))
    }

    fn parse_fan_timeout_head(&mut self) -> Result<Expr, String> {
        let span = self.eat_fan_head();
        self.expect(TokenType::LParen)?;
        let deadline = self.parse_expr()?;
        if self.check(TokenType::Comma) {
            let (line, col) = (self.current().line, self.current().col);
            let mut args = vec![deadline];
            while self.check(TokenType::Comma) {
                self.advance();
                self.skip_newlines();
                args.push(self.parse_expr()?);
            }
            if matches!(&args.last().map(|a| &a.kind),
                Some(ExprKind::Lambda { params, .. }) if params.len() == 1)
            {
                return Err(format!(
                    "fan.timeout has no mapper form — it deadlines a single BODY, at line {line}:{col}\n  Hint: fan.timeout(duration.ms(5000)) {{ work(x) }}"));
            }
            self.expect(TokenType::RParen)?;
            return Ok(self.legacy_fan_call(span, "timeout", args));
        }
        self.expect(TokenType::RParen)?;
        self.skip_newlines();
        if !self.check(TokenType::LBrace) {
            return Ok(self.legacy_fan_call(span, "timeout", vec![deadline]));
        }
        let body = self.parse_brace_expr()?;
        Ok(Expr::new(self.next_id(), span, ExprKind::FanTimeout {
            deadline: Box::new(deadline),
            body: Box::new(body),
        }))
    }

    fn parse_fan_race_head(&mut self, label: &str) -> Result<Expr, String> {
        let span = self.eat_fan_head();
        if label == "fan.min" && !self.check(TokenType::LParen) {
            return Err(format!(
                "fan.min requires a clock argument at line {}:{}\n  Hint: fan.min(compute.ms(5)) {{ a(), b() }} — the clock says what \"least\" is measured on: compute = the least deterministic computation within the budget; without it `fan.min {{ 3, 5 }}` would read as the smallest value",
                self.current().line, self.current().col));
        }
        let budget = if self.check(TokenType::LParen) {
            self.advance();
            let b = self.parse_expr()?;
            if self.check(TokenType::Comma) {
                return self.parse_fan_race_comma_tail(span, b, label);
            }
            self.expect(TokenType::RParen)?;
            Some(b)
        } else {
            None
        };
        self.skip_newlines();
        if !self.check(TokenType::LBrace) {
            if let Some(b) = budget {
                if label == "fan.race" {
                    return Ok(self.legacy_fan_call(span, "race", vec![b]));
                }
            }
            return Err(format!(
                "{label} requires an arm block at line {}:{}\n  Hint: fan.min(compute.ms(5)) {{ a(), b() }}",
                self.current().line, self.current().col));
        }
        let arms = self.parse_fan_arm_block(
            label,
            "arms are expressions — wrap statements in a block arm: { let x = f(); g(x) }",
        )?;
        Ok(Expr::new(self.next_id(), span, ExprKind::FanRace {
            budget: budget.map(Box::new),
            arms,
        }))
    }

    fn parse_fan_race_comma_tail(&mut self, span: Option<Span>, b: Expr, label: &str) -> Result<Expr, String> {
        let (line, col) = (self.current().line, self.current().col);
        let mut rest = Vec::new();
        while self.check(TokenType::Comma) {
            self.advance();
            self.skip_newlines();
            if self.check(TokenType::RParen) {
                break;
            }
            rest.push(self.parse_expr()?);
        }
        let mapper_tail = matches!(
            rest.last().map(|a| &a.kind),
            Some(ExprKind::Lambda { params, .. }) if params.len() == 1
        );
        if mapper_tail && rest.len() <= 2 {
            self.expect(TokenType::RParen)?;
            let Some(mapper) = rest.pop() else {
                unreachable!("mapper_tail implies a last argument")
            };
            let (budget, list) = match rest.pop() {
                Some(xs) => (Some(Box::new(b)), Box::new(xs)),
                None if label == "fan.min" => {
                    return Err(format!(
                        "fan.min requires a clock argument at line {line}:{col}\n  Hint: fan.min(compute.ms(5), xs, (x) => ok(f(x))) — the clock says what \"least\" is measured on"));
                }
                None => (None, Box::new(b)),
            };
            return Ok(Expr::new(self.next_id(), span, ExprKind::FanRaceMap {
                budget,
                list,
                mapper: Box::new(mapper),
            }));
        }
        Err(format!(
            "{label} takes a BLOCK of arms, not thunk arguments, at line {line}:{col}\n  Hint: fan.min(compute.ms(5)) {{ exact(p), heuristic(p) }} — arms are expressions separated by `,` or a newline, no `() =>` wrappers; a dynamic list goes through the mapper form fan.min(xs, (x) => ok(work(x)))"))
    }

    fn parse_fan_settle_head(&mut self) -> Result<Expr, String> {
        let span = self.eat_fan_head();
        let arms = self.parse_fan_arm_block(
            "fan.settle",
            "arms are expressions — wrap statements in a block arm: { let x = f(); g(x) }",
        )?;
        Ok(Expr::new(self.next_id(), span, ExprKind::FanSettle { arms }))
    }

    fn parse_fan_any_block_head(&mut self) -> Result<Expr, String> {
        let span = Some(self.current_span());
        self.advance();
        self.advance();
        let head = self.current().value.clone();
        self.advance();
        let arms = self.parse_fan_arm_block(&format!("fan.{head}"), "arms are expressions")?;
        let thunks: Vec<Expr> = arms
            .into_iter()
            .map(|arm| {
                let arm_span = arm.span.clone();
                Expr::new(self.next_id(), arm_span, ExprKind::Lambda {
                    params: Vec::new(),
                    body: Box::new(arm),
                })
            })
            .collect();
        let list = Expr::new(self.next_id(), span, ExprKind::List { elements: thunks });
        let fan_ident = Expr::new(self.next_id(), span, ExprKind::Ident { name: sym("fan") });
        let member = Expr::new(self.next_id(), span, ExprKind::Member {
            object: Box::new(fan_ident),
            field: sym(&format!("__{head}_block")),
        });
        Ok(Expr::new(self.next_id(), span, ExprKind::Call {
            callee: Box::new(member),
            args: vec![list],
            named_args: Vec::new(),
            type_args: None,
        }))
    }

    fn extra_head_args_end_in_mapper(&mut self) -> Result<bool, String> {
        let mut last_is_mapper = false;
        while self.check(TokenType::Comma) {
            self.advance();
            if self.check(TokenType::RParen) {
                break;
            }
            let arg = self.parse_expr()?;
            last_is_mapper = matches!(&arg.kind, ExprKind::Lambda { params, .. } if params.len() == 1);
        }
        Ok(last_is_mapper)
    }
}

/// The E027 message and hint for a fan head retired in dialect epoch 14
/// (ADR-0028). The checker's call-form tombstones reuse it.
pub fn renamed_fan_head_text(head: &str) -> (&'static str, &'static str) {
    match head {
        "race" => (
            "fan.race was renamed to fan.min, and the clock argument is required",
            "`fan.min(compute.ms(5)) { a(), b() }` picks the branch that spends the LEAST \
             deterministic computation within the budget (ties go to source order); a dynamic \
             list is `fan.min(compute.ms(5), xs, (x) => ok(f(x)))`. The clock says what \
             \"least\" is measured on. For the first candidate that SUCCEEDS in source order, \
             write `a() ?? b()`.",
        ),
        _ => (
            "fan.any was removed: the first Ok in source order is a `??` chain, and over a list it is list.find_map",
            "`a() ?? b() ?? fallback` tries each candidate in source order and runs no later one \
             once one succeeds; over a list, `list.find_map(xs, (x) => f(x)?) ?? fallback` — the \
             `?` turns an element's Err into none, so that element is skipped.",
        ),
    }
}

/// A keyword the parser reads as a plain identifier when a `.` follows it
/// (`fan.map(…)` parses to a member of the identifier `fan`, in
/// `parse_fan_primary`). A printer writes such an identifier bare in that
/// position; anywhere else a name spelled like a keyword needs backticks.
pub fn keyword_reads_as_member_head(name: &str) -> bool {
    crate::lexer::keyword_token(name) == Some(TokenType::Fan)
}
