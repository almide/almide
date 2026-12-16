use crate::lexer::TokenType;
use crate::ast::*;
use crate::ast::ExprKind;
use crate::intern::sym;
use super::Parser;

impl Parser {
    pub(crate) fn parse_if_expr(&mut self) -> Result<Expr, String> {
        let span = Some(self.current_span());
        self.expect(TokenType::If)?;
        self.skip_newlines();
        if self.check(TokenType::Let) {
            self.expect(TokenType::Let)?;
            self.skip_newlines();
            let name = self.expect_ident()?;
            self.skip_newlines();
            self.expect(TokenType::Eq)?;
            self.skip_newlines();
            let scrutinee = self.parse_or()?;
            self.skip_newlines();
            let then = self.parse_brace_expr()?;
            self.skip_newlines();
            self.expect(TokenType::Else)?;
            self.skip_newlines();
            let else_ = self.parse_brace_expr()?;
            return Ok(Expr::new(self.next_id(), span, ExprKind::IfLet {
                name,
                scrutinee: Box::new(scrutinee),
                then: Box::new(then),
                else_: Box::new(else_),
            }));
        }
        self.parse_if_rest(span)
    }

    fn parse_if_rest(&mut self, span: Option<crate::ast::Span>) -> Result<Expr, String> {
        let cond = self.parse_expr()?;
        let branch_on_next_line = self.check(TokenType::Newline);
        self.skip_newlines();
        if self.check(TokenType::LBrace) {
            let diag = self.diag_error(
                "if requires 'then', not a brace block",
                "Write `if cond then a else b`. Braces make a block value: `if cond then { … } else { … }`.",
                "if",
            ).with_try("if x > 0 then 1 else 2");
            self.errors.push(diag);
        } else if branch_on_next_line && !self.check(TokenType::Then) {
            let diag = self.diag_error(
                "if requires 'then' before its branch",
                "Write `if cond then a else b`; the branch may go on the next line after `then`.",
                "if",
            ).with_try("if x > 0 then 1 else 2");
            self.errors.push(diag);
        } else {
            self.expect(TokenType::Then)?;
        }
        self.skip_newlines();
        let then = self.parse_if_branch()?;
        self.skip_newlines();
        let else_ = if self.check(TokenType::Else) {
            self.advance();
            self.skip_newlines();
            self.parse_if_branch()?
        } else if let Some(guide) = self.elif_guide() {
            let diag = self.diag_error(guide.message.unwrap_or_default(), guide.hint, "if")
                .with_try("if x > 0 then 1 else if x < 0 then 2 else 3");
            self.errors.push(diag);
            let elif_span = Some(self.current_span());
            self.advance();
            self.skip_newlines();
            self.nested(|p| p.parse_if_rest(elif_span))?
        } else {
            Expr::new(self.next_id(), span.clone(), ExprKind::Unit)
        };
        Ok(Expr::new(self.next_id(), span, ExprKind::If {
            cond: Box::new(cond), then: Box::new(then), else_: Box::new(else_),
        }))
    }

    fn elif_guide(&self) -> Option<super::hints::HintResult> {
        let tok = self.current();
        if tok.token_type != TokenType::Ident || !matches!(tok.value.as_str(), "elif" | "elsif" | "elseif") {
            return None;
        }
        super::hints::syntax_guide::check_rejected_ident(tok.value.as_str())
    }

    fn parse_if_branch(&mut self) -> Result<Expr, String> {
        let named = self.check(TokenType::Ident) || self.check(TokenType::TypeName);
        let place = matches!(
            self.peek_at(1).map(|t| &t.token_type),
            Some(TokenType::Eq | TokenType::LBracket | TokenType::Dot)
        );
        if !(named && place) {
            return self.parse_expr();
        }
        let span = Some(self.current_span());
        match self.parse_stmt()? {
            Stmt::Expr { expr, .. } => Ok(expr),
            stmt => Ok(Expr::new(self.next_id(), span, ExprKind::Block { stmts: vec![stmt], expr: None })),
        }
    }

    pub(crate) fn parse_match_expr(&mut self) -> Result<Expr, String> {
        let span = Some(self.current_span());
        self.expect(TokenType::Match)?;
        self.skip_newlines();
        let subject = self.parse_block_head(|p| p.parse_or())?;
        self.skip_newlines();
        if self.check_ident("with") {
            let tok = self.current().clone();
            let diag = self.diag_error(
                "`match ... with` is OCaml/F# syntax: Almide wraps the arms in braces",
                "Write `match x { pattern => expr, ... }` — `{` after the subject, `=>` after each pattern, `}` at the end. There is no `with` and no leading `|`.",
                "match",
            ).with_try("match x { 1 => 2, _ => 3 }");
            self.errors.push(diag);
            return Err(format!("'match ... with' is not valid in Almide at line {}:{}", tok.line, tok.col));
        }
        let open = self.current().clone();
        self.expect(TokenType::LBrace)?;
        let (mut leading, _) = self.skip_newlines_collect_comments();
        let mut arms = Vec::new();
        while !self.check(TokenType::RBrace) {
            let mut arm = self.parse_match_arm()?;
            arm.comments = std::mem::take(&mut leading);
            arms.push(arm);
            let (l, _) = self.skip_newlines_collect_comments();
            leading = l;
            if self.check(TokenType::Comma) {
                self.advance();
                let (more, _) = self.skip_newlines_collect_comments();
                leading.extend(more);
            }
        }
        self.expect_closing(TokenType::RBrace, open.line, open.col, "match block")?;
        Ok(Expr::new(self.next_id(), span, ExprKind::Match {
            subject: Box::new(subject), arms,
        }))
    }

    pub(crate) fn parse_match_arm(&mut self) -> Result<MatchArm, String> {
        self.skip_leading_bar();
        self.skip_case_prefix();
        let pattern = self.parse_pattern()?;
        let pattern = if self.check(TokenType::Pipe) {
            let mut alts = vec![pattern];
            while self.check(TokenType::Pipe) {
                self.advance();
                self.skip_newlines();
                alts.push(self.parse_pattern()?);
            }
            crate::ast::Pattern::Or { alts }
        } else {
            pattern
        };
        let guard = if self.check(TokenType::If) {
            self.advance();
            Some(self.parse_expr()?)
        } else {
            None
        };
        self.expect_arm_arrow()?;
        self.skip_newlines();
        let body = self.parse_expr()?;
        Ok(MatchArm { pattern, guard, body, comments: Vec::new() })
    }

    fn skip_leading_bar(&mut self) {
        if !self.check(TokenType::Pipe) { return; }
        let diag = self.diag_error(
            "a match arm does not start with '|': it is 'pattern => expr'",
            "Drop the leading `|` (OCaml / Haskell / F#): `match x { 1 => \"one\", _ => \"other\" }`. Inside ONE arm, `a | b => expr` matches either pattern.",
            "match",
        ).with_try("match x { 1 => 2, _ => 3 }");
        self.errors.push(diag);
        self.advance();
    }

    fn skip_case_prefix(&mut self) {
        if !self.check_ident("case") { return; }
        let binds_case = self.peek_at(1).is_some_and(|t| matches!(t.token_type,
            TokenType::FatArrow | TokenType::If | TokenType::Pipe | TokenType::Comma | TokenType::Newline));
        if binds_case { return; }
        let diag = self.diag_error(
            "'case' is not Almide: a match arm is 'pattern => expr'",
            "Drop the `case`: `match x { 1 => \"one\", _ => \"other\" }`.",
            "match",
        ).with_try("match x { 1 => 2, _ => 3 }");
        self.errors.push(diag);
        self.advance();
    }

    fn expect_arm_arrow(&mut self) -> Result<(), String> {
        let cons = self.peek_at(1).is_some_and(|t| t.token_type == TokenType::Colon);
        let got = match self.current().token_type {
            TokenType::Arrow => "->",
            TokenType::Colon if !cons => ":",
            _ => return self.expect(TokenType::FatArrow).map(|_| ()),
        };
        let diag = self.diag_error(
            format!("'{got}' is not a match arm arrow: use '=>'"),
            "A match arm is `pattern => expr`. `->` is the return type arrow in `fn f(x: Int) -> Int`.",
            "match",
        ).with_try("match x { 1 => 2, _ => 3 }");
        self.errors.push(diag);
        self.advance();
        Ok(())
    }

    pub(crate) fn parse_paren_lambda(&mut self) -> Result<Expr, String> {
        let span = Some(self.current_span());
        let open = self.current().clone();
        self.expect(TokenType::LParen)?;
        let mut params = Vec::new();
        let mut opened = Vec::new();
        if !self.check(TokenType::RParen) {
            params.push(self.parse_lambda_param(&mut opened)?);
            while self.check(TokenType::Comma) {
                self.advance();
                params.push(self.parse_lambda_param(&mut opened)?);
            }
        }
        self.expect_closing(TokenType::RParen, open.line, open.col, "lambda parameters")?;
        self.expect(TokenType::FatArrow)?;
        self.skip_newlines();
        let body = self.parse_lambda_body(opened)?;
        Ok(Expr::new(self.next_id(), span, ExprKind::Lambda {
            params, body: Box::new(body),
        }))
    }


    pub(crate) fn parse_lambda_body(&mut self, opened: Vec<Stmt>) -> Result<Expr, String> {
        let body = self.parse_expr()?;
        if opened.is_empty() {
            return Ok(body);
        }
        let span = body.span;
        Ok(Expr::new(self.next_id(), span, ExprKind::Block { stmts: opened, expr: Some(Box::new(body)) }))
    }

    pub(crate) fn parse_lambda_param(&mut self, opened: &mut Vec<Stmt>) -> Result<LambdaParam, String> {
        if self.check(TokenType::LParen) {
            self.advance();
            let mut names = Vec::new();
            while !self.check(TokenType::RParen) {
                let slot = self.parse_tuple_slot(opened.len(), opened)?;
                names.push(slot);
                if self.check(TokenType::Comma) { self.advance(); }
            }
            self.expect(TokenType::RParen)?;
            let first = names.first().copied().unwrap_or_else(|| sym(""));
            return Ok(LambdaParam { name: first, tuple_names: Some(names), ty: None });
        }
        let name = self.expect_ident_or_underscore()?;
        let ty = if self.check(TokenType::Colon) {
            self.advance();
            Some(self.parse_type_expr()?)
        } else {
            None
        };
        Ok(LambdaParam { name, tuple_names: None, ty })
    }

    pub(crate) fn parse_fan_block(&mut self) -> Result<Expr, String> {
        let span = Some(self.current_span());
        let open = self.current().clone();
        self.expect(TokenType::LBrace)?;
        let mut exprs = Vec::new();
        self.skip_newlines();
        if self.at_record_field_head() {
            return self.parse_fan_record_fields(span, open);
        }
        while !self.check(TokenType::RBrace) && !self.check(TokenType::EOF) {
            let tok = self.current().clone();
            match tok.token_type {
                TokenType::Let | TokenType::Var => {
                    return Err(format!("`{}` is not allowed inside fan block at line {}:{}\n  Hint: fan blocks only contain expressions, not statements", tok.value, tok.line, tok.col));
                }
                TokenType::For | TokenType::While => {
                    return Err(format!("`{}` is not allowed inside fan block at line {}:{}\n  Hint: fan blocks only contain expressions, not loops", tok.value, tok.line, tok.col));
                }
                _ => {}
            }
            let expr = self.parse_expr()?;
            exprs.push(expr);
            self.skip_newlines();
            if self.check(TokenType::Semicolon) {
                return Err(self.fan_arm_semicolon_error("fan block"));
            }
            if self.check(TokenType::Comma) {
                self.advance();
                self.skip_newlines();
            }
        }
        self.expect_closing(TokenType::RBrace, open.line, open.col, "fan block")?;
        if exprs.is_empty() {
            return Err(format!("fan block must contain at least one expression at line {}:{}", open.line, open.col));
        }
        Ok(Expr::new(self.next_id(), span, ExprKind::Fan {
            exprs,
            names: Vec::new(),
        }))
    }

    fn at_record_field_head(&self) -> bool {
        (self.check(TokenType::Ident) || self.is_soft_keyword_name())
            && self.peek_at(1).map(|t| &t.token_type) == Some(&TokenType::Colon)
    }

    fn parse_fan_record_fields(&mut self, span: Option<Span>, open: crate::lexer::Token) -> Result<Expr, String> {
        let mut exprs = Vec::new();
        let mut names: Vec<crate::intern::Sym> = Vec::new();
        while !self.check(TokenType::RBrace) && !self.check(TokenType::EOF) {
            let tok = self.current().clone();
            if !self.at_record_field_head() {
                return Err(format!(
                    "every arm of a record-form fan block must be a `name: expr` field at line {}:{} (got {:?} '{}')\n  Hint: `fan {{ a: f(), b: g() }}` names every arm; to collect a tuple instead, write no names at all: `fan {{ f(), g() }}`",
                    tok.line, tok.col, tok.token_type, tok.value
                ));
            }
            let name = self.expect_any_name()?;
            if names.contains(&name) {
                return Err(format!(
                    "field `{}` appears twice in this fan block at line {}:{}\n  Hint: each field of the record a fan block builds is named once",
                    name.as_str(), tok.line, tok.col
                ));
            }
            self.expect(TokenType::Colon)?;
            self.skip_newlines();
            let head = self.current().clone();
            if matches!(head.token_type, TokenType::Let | TokenType::Var | TokenType::For | TokenType::While) {
                return Err(format!("`{}` is not allowed inside fan block at line {}:{}\n  Hint: a field's value is an expression — wrap statements in a block: {{ let x = f(); g(x) }}", head.value, head.line, head.col));
            }
            exprs.push(self.parse_expr()?);
            names.push(name);
            self.skip_newlines();
            if self.check(TokenType::Semicolon) {
                return Err(self.fan_arm_semicolon_error("fan block"));
            }
            if self.check(TokenType::Comma) {
                self.advance();
                self.skip_newlines();
            }
        }
        self.expect_closing(TokenType::RBrace, open.line, open.col, "fan block")?;
        Ok(Expr::new(self.next_id(), span, ExprKind::Fan { exprs, names }))
    }

}
