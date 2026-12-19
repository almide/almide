use crate::lexer::TokenType;
use crate::ast::Program;
use super::Parser;

fn extract_doc_comment(comments: &[String]) -> Option<String> {
    let total = comments.len();
    let mut start = total;
    while start > 0 && comments[start - 1].starts_with("///") {
        start -= 1;
    }
    if start == total {
        return None;
    }
    let doc_lines: Vec<&str> = comments[start..].iter()
        .map(|c| c.strip_prefix("/// ").or_else(|| c.strip_prefix("///")).unwrap_or(""))
        .collect();
    Some(doc_lines.join("\n"))
}

impl Parser {
    pub fn parse_single_expr(&mut self) -> Result<crate::ast::Expr, String> {
        self.skip_newlines();
        self.parse_expr_ascribed()
    }

    pub(crate) fn parse_expr_ascribed(&mut self) -> Result<crate::ast::Expr, String> {
        let expr = self.parse_expr()?;
        if self.check(crate::lexer::TokenType::Colon)
            && self.peek_at(1).map(|t| &t.token_type) != Some(&crate::lexer::TokenType::Colon)
        {
            let span = expr.span;
            self.advance();
            let ty = self.parse_type_expr()?;
            return Ok(crate::ast::Expr::new(
                self.next_id(),
                span,
                crate::ast::ExprKind::TypeAscription { expr: Box::new(expr), ty },
            ));
        }
        Ok(expr)
    }

    pub fn parse(&mut self) -> Result<Program, String> {
        let phase = if self.legacy_grouping {
            None
        } else {
            almide_base::profile::phase_scope(almide_base::profile::Phase::Parse)
        };
        self.report_invalid_escapes();
        self.report_hidden_chars();
        let mut program = Program {
            dialect: None,
            module: None,
            imports: Vec::new(),
            decls: Vec::new(),
            comment_map: Vec::new(),
            doc_map: Vec::new(),
            blank_lines_map: Vec::new(),
            failed_fn_names: std::collections::HashSet::new(),
            parse_recovered: false,
            expr_comments: std::collections::HashMap::new(),
            regrouped: Vec::new(),
            damaged_lines: Vec::new(),
        };
        let mentions_coalesce = !self.legacy_grouping && super::regroup::mentions_coalesce(&self.tokens);

        let (mut pending, mut gap_blanks) = self.skip_newlines_collect_comments();

        if self.check(TokenType::At)
            && self.peek_at(1).map(|t| t.value.as_str()) == Some("dialect")
        {
            let span = self.current_span();
            match self.parse_attribute() {
                Ok(attr) => {
                    let epoch = match attr.args.first().map(|a| &a.value) {
                        Some(crate::ast::AttrValue::Int { value }) if *value >= 0 => {
                            Some(*value as u32)
                        }
                        _ => None,
                    };
                    match epoch {
                        Some(epoch) => {
                            program.dialect =
                                Some(crate::ast::DialectStamp { epoch, span: Some(span) })
                        }
                        None => self.errors.push(self.string_to_diagnostic(
                            "`@dialect` takes one non-negative integer epoch, e.g. `@dialect(1)`",
                        )),
                    }
                }
                Err(msg) => {
                    let d = self.string_to_diagnostic(&msg);
                    self.errors.push(d);
                }
            }
            let (p, b) = self.skip_newlines_collect_comments();
            pending.extend(p);
            gap_blanks = gap_blanks.max(b);
        }

        if self.check(TokenType::Module) {
            program.comment_map.push(std::mem::take(&mut pending));
            program.doc_map.push(None);
            program.blank_lines_map.push(0);
            let module_decl = self.parse_module_decl()?;
            program.decls.push(module_decl);
            let (p, b) = self.skip_newlines_collect_comments();
            pending = p;
            gap_blanks = b;
        }

        while self.check(TokenType::Import) {
            if self.at_bare_import_fan() {
                self.advance();
                self.advance();
                let (p, b) = self.skip_newlines_collect_comments();
                pending.extend(p);
                gap_blanks = gap_blanks.max(b);
                continue;
            }
            program.comment_map.push(std::mem::take(&mut pending));
            match self.parse_import_decl() {
                Ok(import) => program.imports.push(import),
                Err(msg) => {
                    self.errors.push(self.string_to_diagnostic(&msg));
                    self.skip_to_next_decl();
                }
            }
            let (p, b) = self.skip_newlines_collect_comments();
            pending = p;
            gap_blanks = b;
        }

        while !self.check(TokenType::EOF) {
            let (more, more_blanks) = self.skip_newlines_collect_comments();
            gap_blanks = gap_blanks.max(more_blanks);
            pending.extend(more);
            if self.check(TokenType::EOF) { break; }

            let doc = extract_doc_comment(&pending);
            program.doc_map.push(doc);
            program.blank_lines_map.push(gap_blanks);
            program.comment_map.push(std::mem::take(&mut pending));

            let pre_err_len = self.errors.len();
            let start_idx = self.pos;
            self.last_fn_body = None;
            let result = self.parse_top_decl();
            self.preceding_expr_fn = match (&result, self.last_fn_body.take()) {
                (Ok(crate::ast::Decl::Fn { name, effect, .. }), Some(shape)) if !shape.braced => {
                    Some(super::braceless_body::ExprBodiedFn {
                        name: name.to_string(),
                        effect: effect.unwrap_or(false),
                        start_idx,
                        eq_idx: shape.eq_idx,
                        body_start_idx: shape.body_start_idx,
                    })
                }
                _ => None,
            };
            match result {
                Ok(decl) => program.decls.push(decl),
                Err(msg) => {
                    if self.errors.len() == pre_err_len {
                        self.errors.push(self.string_to_diagnostic(&msg));
                    }
                    self.skip_to_next_decl();
                }
            }
            if self.errors.len() > pre_err_len {
                let first = self.tokens.get(start_idx).map_or(0, |t| t.line);
                let last = self.tokens.get(self.pos.saturating_sub(1)).map_or(first, |t| t.line);
                program.damaged_lines.push((first, last.max(first)));
            }
            let (p, b) = self.skip_newlines_collect_comments();
            pending = p;
            gap_blanks = b;
        }

        self.report_confusable_idents();

        if !pending.is_empty() {
            program.comment_map.push(pending);
        }

        if !self.errors.is_empty() && program.decls.is_empty() && program.imports.is_empty() && program.module.is_none() {
            let messages: Vec<String> = self.errors.iter().map(|d| d.display()).collect();
            return Err(messages.join("\n"));
        }

        program.failed_fn_names = std::mem::take(&mut self.failed_fn_names);
        program.parse_recovered = !self.errors.is_empty();
        program.expr_comments = std::mem::take(&mut self.expr_comments);
        drop(phase);
        if mentions_coalesce
            && self.errors.is_empty()
            && super::regroup::predates_regrouping(program.dialect.map(|d| d.epoch))
        {
            let _check = almide_base::profile::phase_scope(almide_base::profile::Phase::Check);
            program.regrouped = super::regroup::regrouped_sites(&mut program, &self.tokens);
        }
        Ok(program)
    }
}
