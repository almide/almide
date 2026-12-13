use crate::ast::*;
use crate::ast::ExprKind;
use crate::intern::Sym;
use crate::lexer::TokenType;
use super::Parser;

impl Parser {
    pub(crate) fn nested_fn_decl_error(&mut self) {
        let tok = self.current().clone();
        let diag = self.diag_error(
            "`fn` cannot be declared inside a function body",
            "Move it to the top level (thread any captured locals as parameters), or bind a lambda: `let row = (label, ns) => ...`",
            "nested fn",
        ).with_try("fn row(label: String, ns: Int, total: Int) -> Unit =\n    println(\"${label}: ${ns / total}\")");
        self.errors.push(diag);
        let _ = tok;
        match self.parse_fn_decl() {
            Ok(Decl::Fn { name, .. }) => {
                self.failed_fn_names.insert(name.to_string());
            }
            Ok(_) => {}
            Err(_) => {
                self.recover_to_sync_point(true);
            }
        }
    }

    pub(crate) fn parse_fn_decl(&mut self) -> Result<Decl, String> {
        let span = self.current_span();
        if self.check(TokenType::Pub) { self.advance(); }
        let visibility = self.parse_visibility();
        let scoped = self.at_scoped_fn_head();
        if scoped { self.advance(); }
        let mut effect = false;
        if self.check(TokenType::Effect) { self.advance(); effect = true; }
        self.expect(TokenType::Fn)?;
        let name = self.expect_any_fn_name()?;
        let recorded_name = name;
        let result = self.parse_fn_decl_after_name(name, effect, visibility, span);
        if result.is_err() {
            self.failed_fn_names.insert(recorded_name.to_string());
        }
        result.map(|mut d| {
            if let Decl::Fn { scoped: ref mut s, .. } = d {
                *s = scoped;
            }
            d
        })
    }

    pub(crate) fn at_scoped_fn_head(&self) -> bool {
        self.check_ident("scoped")
            && matches!(
                self.peek_at(1).map(|t| t.token_type),
                Some(TokenType::Fn) | Some(TokenType::Effect)
            )
    }

    fn parse_fn_decl_after_name(
        &mut self,
        name: Sym,
        effect: bool,
        visibility: Visibility,
        span: crate::ast::Span,
    ) -> Result<Decl, String> {
        let generics = self.try_parse_generic_params()?;
        let open_fn = self.current().clone();
        self.expect(TokenType::LParen)?;
        let params = self.parse_param_list()?;
        self.expect_closing(TokenType::RParen, open_fn.line, open_fn.col, "function parameters")?;
        self.reject_missing_return_type(name, effect)?;
        let return_type = self.parse_fn_return_type()?;
        let body = self.parse_fn_decl_body(name, effect, &return_type)?;
        Ok(Decl::Fn {
            name,
            effect: if effect { Some(true) } else { None },
            scoped: false,
            visibility,
            extern_attrs: Vec::new(),
            export_attrs: Vec::new(),
            attrs: Vec::new(),
            generics, params, return_type, body,
            span: Some(span),
        })
    }

    fn reject_missing_return_type(&mut self, name: Sym, effect: bool) -> Result<(), String> {
        if !self.check(TokenType::LBrace) && !self.check(TokenType::Eq) {
            return Ok(());
        }
        let tok = self.current();
        let kw = if effect { "effect fn " } else { "fn " };
        let (parens, ret) = if name == "main" { ("()", "Unit") } else { ("(...)", "Type") };
        let mut msg = format!(
            "Missing return type at line {}:{}\n  Hint: every fn declares its return type and takes '=' before its body:\n        {kw}{name}{parens} -> {ret} = {{ ... }}",
            tok.line, tok.col
        );
        if name == "main" && !effect {
            msg.push_str("\n        a main that performs IO (fs, http, ...) should be:  effect fn main() -> Unit = { ... }");
        }
        Err(msg)
    }

    pub(crate) fn parse_fn_return_type(&mut self) -> Result<TypeExpr, String> {
        self.expect(TokenType::Arrow)?;
        let return_type = self.parse_type_expr()?;
        if !self.check(TokenType::Bang) || self.newline_before_current() {
            return Ok(return_type);
        }
        self.advance();
        if self.marker_error_follows() {
            let e = self.parse_marker_error_type()?;
            return Ok(TypeExpr::Generic {
                name: crate::intern::sym("!"),
                args: vec![return_type, e],
            });
        }
        Ok(TypeExpr::Generic { name: crate::intern::sym("!"), args: vec![return_type] })
    }

    fn parse_fn_decl_body(
        &mut self,
        name: Sym,
        effect: bool,
        return_type: &TypeExpr,
    ) -> Result<Option<Expr>, String> {
        let missing_eq = self.check(TokenType::LBrace);
        if missing_eq {
            let diag = self.diag_error(
                "Missing '=' before function body",
                format!("Almide requires '=' before the body. Write: fn {}(...) -> Type = {{ ... }}", name),
                "fn",
            );
            self.errors.push(diag);
        } else if !self.check(TokenType::Eq) {
            return Ok(None);
        }
        let eq_idx = self.pos;
        if !missing_eq {
            self.advance();
            self.skip_newlines();
        }
        let body_start_idx = self.pos;
        let body_span = self.current_span();
        let pre_err_len = self.errors.len();
        let parsed = if self.check(TokenType::Let)
            || self.check(TokenType::Var)
            || self.check(TokenType::Guard)
        {
            self.parse_braceless_block()
        } else {
            self.parse_expr()
        };
        self.last_fn_body = parsed.as_ref().ok().filter(|_| !missing_eq).map(|b| super::braceless_body::FnBodyShape {
            eq_idx,
            body_start_idx,
            braced: matches!(b.kind, ExprKind::Block { .. })
                && self.tokens.get(body_start_idx).map(|t| t.token_type) == Some(TokenType::LBrace),
        });
        let mut body = match parsed {
            Ok(b) => b,
            Err(msg) => {
                let d = self.string_to_diagnostic(&msg);
                let repeated = self.errors.len() > pre_err_len
                    && self.errors.last().is_some_and(|last| last.line == d.line && last.col == d.col);
                if !repeated {
                    self.errors.push(d);
                }
                self.skip_to_next_decl();
                Expr::new(self.next_id(), Some(body_span), ExprKind::Error)
            }
        };
        let returns_result =
            matches!(return_type, TypeExpr::Generic { name, .. } if name == "Result");
        let returns_fallible = matches!(return_type, TypeExpr::Generic { name, .. } if name == "!");
        if (effect && returns_result) || returns_fallible {
            body = self.wrap_effect_result_body(body);
        }
        Ok(Some(body))
    }

    fn wrap_effect_result_body(&mut self, body: Expr) -> Expr {
        if let ExprKind::Block { ref stmts, ref expr } = body.kind {
            let (effective_stmts, effective_expr) = if expr.is_none() && !stmts.is_empty() {
                let last_non_comment = stmts.iter().rposition(|s| !matches!(s, Stmt::Comment { .. }));
                if let Some(idx) = last_non_comment {
                    if let Stmt::Expr { expr: last_expr, .. } = &stmts[idx] {
                        let mut remaining = stmts[..idx].to_vec();
                        remaining.extend_from_slice(&stmts[idx+1..]);
                        (remaining, Some(Box::new(last_expr.clone())))
                    } else {
                        (stmts.clone(), None)
                    }
                } else {
                    (stmts.clone(), None)
                }
            } else {
                (stmts.clone(), expr.clone())
            };
            let needs_ok = match &effective_expr {
                None => true,
                Some(e) => matches!(e.kind, ExprKind::Unit),
            };
            if needs_ok {
                let mut new_stmts = effective_stmts;
                if let Some(trailing) = effective_expr {
                    new_stmts.push(Stmt::Expr { expr: *trailing, span: None });
                }
                return Expr::new(self.next_id(), None, ExprKind::Block {
                    stmts: new_stmts,
                    expr: Some(Box::new(Expr::new(self.next_id(), None, ExprKind::Ok {
                        expr: Box::new(Expr::new(self.next_id(), None, ExprKind::Unit)),
                    }))),
                });
            } else if expr.is_none() {
                return Expr::new(self.next_id(), None, ExprKind::Block {
                    stmts: effective_stmts, expr: effective_expr,
                });
            }
        }
        body
    }
}
