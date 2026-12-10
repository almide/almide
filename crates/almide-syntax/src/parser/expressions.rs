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

    /// `println!(…)` / `panic!(…)` / `assert_eq!(…)` (a Rust macro whose
    /// name is also an Almide builtin): one error naming the plain call, and
    /// the `!` is skipped so the call parses — read as error propagation on
    /// a function value, it cascaded into three errors. Only these names,
    /// written with no space before the `!` or its `(`, can mean it.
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

    /// `c ? a : b` (C / JS / Java): one error naming `if … then … else`, and
    /// the parse goes on as that `if`. The postfix `?` steps aside for it
    /// (`ternary_follows`), so `c` here is the whole condition, not its last
    /// operand.
    fn parse_ternary_rest(&mut self, cond: Expr) -> Result<Expr, String> {
        if !self.ternary_follows() { return Ok(cond); }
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

    /// A `?` on the condition's line followed, on the same line, by the
    /// start of an operand — never the Result→Option postfix, which a value
    /// does not follow.
    pub(crate) fn ternary_follows(&self) -> bool {
        if !self.check(TokenType::Question) || self.newline_before_current() { return false; }
        let q = self.current();
        self.peek_at(1).is_some_and(|t| t.line == q.line && matches!(t.token_type,
            TokenType::Int | TokenType::Float | TokenType::String | TokenType::InterpolatedString
            | TokenType::Ident | TokenType::TypeName | TokenType::True | TokenType::False
            | TokenType::LParen | TokenType::LBracket))
    }

    /// Kept as public entry point for callers that expect parse_or level
    /// (e.g. parse_if condition). Now identical to parse_expr_bp(0).
    pub(crate) fn parse_or(&mut self) -> Result<Expr, String> {
        self.parse_expr_bp(0)
    }

    // ── Pratt parser core ───────────────────────────────────────

    /// Binding powers for infix operators — the dialect-16 table (#4531):
    /// the binary operators follow a widely used precedence order (one
    /// level per row of `docs/CHEATSHEET.md`'s table), with `|>` placed just
    /// above `??` and `>>` at the top.
    /// Returns (left_bp, right_bp). left_bp < right_bp = left-assoc,
    /// left_bp > right_bp = right-assoc.
    pub(crate) fn infix_bp(tt: &TokenType) -> Option<(u8, u8)> {
        match tt {
            //                             left  right
            TokenType::Or               => Some((2,  3)),   // left-assoc
            TokenType::And              => Some((4,  5)),   // left-assoc
            TokenType::EqEq  | TokenType::BangEq
            | TokenType::LAngle | TokenType::RAngle
            | TokenType::LtEq  | TokenType::GtEq
                                        => Some((6,  7)),   // non-assoc (enforced below)
            TokenType::QuestionQuestion => Some((9,  8)),   // right-assoc: `a ?? b ?? c` = `a ?? (b ?? c)`
            TokenType::PipeArrow        => Some((10, 25)),  // ★ asymmetric: the right side is ONE stage
            TokenType::DotDotLt         => Some((12, 12)),  // range, end-exclusive (#966)
            TokenType::DotDotDot        => Some((12, 12)),  // range, end-inclusive — infix only;
                                                            // prefix `...` is spread, consumed by the
                                                            // record/list item parsers before this table
            TokenType::DotDot           => Some((12, 12)),  // RETIRED range spelling → E031 fix-it
            TokenType::DotDotEq         => Some((12, 12)),  // RETIRED range spelling → E031 fix-it
            TokenType::Plus | TokenType::Minus
            | TokenType::PlusPlus       => Some((14, 15)),  // left-assoc
            TokenType::Star | TokenType::Slash
            | TokenType::Percent        => Some((16, 17)),  // left-assoc
            TokenType::Caret            => Some((19, 18)),  // right-assoc
            TokenType::ComposeArrow     => Some((25, 26)),  // left-assoc, inside |>'s right
            _ => None,
        }
    }

    /// The table dialects 1–15 parsed with, kept for `almide fix`'s
    /// migration (#4531): it reads a file the way it was written, then prints
    /// it with the parentheses that keep that reading. `??` is absent — it
    /// was a POSTFIX there (`parse_unwrap_or_postfix`), binding the postfix
    /// chain before it and a `parse_unary` fallback after it.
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

    /// The binding powers this parser runs with: the current table, or the
    /// pre-16 one when it reads a file for migration.
    fn bp(&self, tt: &TokenType) -> Option<(u8, u8)> {
        if self.legacy_grouping { Self::legacy_infix_bp(tt) } else { Self::infix_bp(tt) }
    }

    /// All token types that are infix operators (for newline lookahead).
    /// `DotDotDot` is deliberately ABSENT: a line starting with `...` is a
    /// spread inside a multiline record/list literal, and joining it to the
    /// previous item as an inclusive range would rewrite those programs. An
    /// inclusive range therefore cannot break the line BEFORE its `...`.
    /// Every other row of `infix_bp` must be here (#3155: `<` and `>` were
    /// missing); tests/operator_continuation_matrix_test.rs gates the family.
    /// `??` opens a line like the others (#3155): nothing can start a
    /// statement with `??`, so the join changes no program that parsed before.
    pub(crate) const INFIX_TOKENS: &'static [TokenType] = &[
        TokenType::Or, TokenType::And,
        // not Almide, reported once and read as `or` / `and`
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

    /// `INFIX_TOKENS` as the pre-16 grammar had it: `??` opened its line from
    /// `parse_postfix` instead, because it was a postfix.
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

    /// Allow an infix operator to open the next line (multiline expressions).
    ///
    /// Disambiguation: a leading `-` on a new line that is ATTACHED to its
    /// operand (no whitespace, e.g. `-1`, `-x`) is a unary on a new statement,
    /// not a binary continuation. `a\n  - b` (with spaces) still continues as
    /// binary subtraction.
    ///
    /// Returns the comments skipped over when the newlines ARE a continuation
    /// (#1326); empty when the position is restored, since the comments then
    /// stay in the stream for the statement-level collectors.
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

    /// `||` / `&&` / prefix `!` are not Almide spellings: one error with the
    /// hint table's suggestion, then the token reads as the word it stands
    /// for (`or` / `and` / `not`), so the rest of the expression parses —
    /// stopping here lost the parse and failed the enclosing fn's type too.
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

    /// Reject chained comparisons: `a < b < c`.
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
            // Allow operators on next line for multiline expressions. The
            // comments in that gap (#1326) are parked against the operator's
            // index: this loop may still `break` on binding power and leave
            // the operator — and the comments — to the enclosing loop, whose
            // `left` is the operand the line really ends with.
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
            // #1326: the operator may also END the line (`1 + // why` then an
            // indented operand). A comment on the operator's line ends the
            // line `left` is on unless the operator itself opened a new line,
            // in which case it sits between the operand and its continuation.
            // Either way the comment binds to `left` — the line-end rule —
            // and fmt reprints the break there with the operator leading the
            // continuation, so `// why` can never comment out `+ 2`.
            for c in self.walk_newline_run() {
                gap.push(super::GapComment { own_line: c.own_line || op_on_new_line, ..c });
            }
            self.attach_gap_comments(left.id, gap);
            let below = self.peak;

            // ── Special: |> match { ... } ──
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

            // ── Build AST node ──
            left = self.build_infix_node(tt, span, &op_tok, left, right);
            self.reach(below + 1)?;

            self.reject_chained_comparison(&tt)?;
            reject_chained_range(&left)?;
        }

        Ok(left)
    }

    /// Whether the current `Minus` token is immediately followed by its operand
    /// with no whitespace (e.g. `-1`, `-x`). Used to disambiguate a leading `-`
    /// on a new line: attached → unary on a new statement; spaced → binary
    /// continuation of the previous expression.
    fn minus_attached_to_operand(&self) -> bool {
        if !self.check(TokenType::Minus) { return false; }
        let cur = self.current();
        let Some(next) = self.peek_at(1) else { return false; };
        next.line == cur.line && next.col == cur.end_col
    }

    /// `left |> match { arms }` — pipe into a subject-less match: the piped
    /// value becomes the subject.
    fn parse_pipe_match(&mut self, left: Expr, span: Option<Span>) -> Result<Expr, String> {
        self.advance(); // consume 'match'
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

    /// Build the infix AST node for `left <op> right`. `op_tok` is the
    /// operator token — its value names Binary ops, its position anchors the
    /// E031 retired-range tombstone's machine-applicable fix-it.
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
            // #966: the Rust-style range spellings were retired for the
            // self-describing Swift pair. The range still PARSES — `almide
            // fix`/`fmt` need the AST to migrate the file, and downstream
            // sees the program — but the E031 tombstone makes every
            // compile path fail loudly, with a machine-applicable fix-it
            // on the operator span.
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
                 // Machine-applicable: the retired spelling had exactly one
                 // meaning and the new one denotes the same range, so the
                 // rewrite is a re-spelling — nothing is decided for the author.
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
        // #1404: this is the tightest bracket around ONE complete operand, so
        // it is where a removed comment finds its node. Leading comments are
        // taken at the operand's first token; trailing ones at the position
        // just past its last, AFTER the postfix chain closes — `f(1) /* x */`
        // annotates the call, not the callee.
        let leading = self.take_inline_comments(self.pos, crate::parser::CommentSide::Leading);
        let mut expr = self.parse_primary()?;
        loop {
            // `obj\n  .method()` — the leading-dot half of the chain
            // continuation rule (#1091). The comments in that gap bind to the
            // receiver whose line they end (#1326); the `.` link is consumed
            // right below, so there is no outer loop to defer to.
            let mut gap = self.skip_newlines_if_method_chain();
            // The pre-16 grammar (#4531) read `??` as a postfix, so its
            // line-opening join (#3155) lived here; the current grammar joins
            // it with the other infix operators (`INFIX_TOKENS`).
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

    /// Remove and return the recorded comments at filtered position `at` on
    /// `side`. Removal is what keeps a comment from being attached twice when a
    /// position is visited more than once (backtracking, speculative parses).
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

    /// Bind comments to `id`, merging if the node already has some (a postfix
    /// chain re-enters with the same operand).
    fn attach_comments(&mut self, id: ExprId, leading: Vec<String>, trailing: Vec<String>) {
        if leading.is_empty() && trailing.is_empty() {
            return;
        }
        let slot = self.expr_comments.entry(id).or_default();
        slot.leading.extend(leading);
        slot.trailing.extend(trailing);
    }

    /// One postfix step applied to `expr`: a `.` chain link, a `[T](args)` call,
    /// an `[index]`, a `(args)` call, or one of the unwrap-family operators
    /// (`!`, `?`, `?.`; and `??` under the pre-16 grammar only).
    /// Returns `(expr, consumed)`; `consumed = false` means nothing applied and
    /// the caller's loop ends.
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

    /// `expr[T](args)` — a call with explicit type arguments.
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

    /// `expr[index]` — index access.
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

    /// The two `??` diagnostics, read once the operator (and the newlines
    /// after it) are consumed. Both are silent-miscompile guards: a TERMINAL
    /// `??` (nothing that can start an expression follows) answers `false`
    /// and the caller builds no node, and — at statement level (delimiter
    /// depth 0) — a fallback that is not on the same line as the `??`.
    /// #1112: without the second, the next statement is silently swallowed
    /// as the fallback (`let v = f()??\n-5` parsed as `f() ?? -5`, and a
    /// following `println(v)` became the fallback expr, surfacing as a
    /// distant E003). Multiline fallbacks are spelled with parens. `??`
    /// itself MAY open a line (#3155): no statement starts with `??`, so
    /// joining that line to the operand above is unambiguous.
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

    /// `expr ?? fallback` as the pre-16 grammar read it (#4531): a POSTFIX
    /// on the chain built so far, with a `parse_unary` fallback. Only the
    /// migration parser (`legacy_grouping`) reaches it; the current grammar
    /// reads `??` as a right-associative infix level in `parse_expr_bp`.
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

    /// The unwrap-family postfixes: `expr!` (propagating unwrap),
    /// `expr?.field` (optional chain), `expr?`
    /// (Result→Option). Returns `(expr, consumed)`; `consumed = false` hands
    /// the unchanged expr back to the caller's loop to break.
    fn parse_postfix_unwrap_op(&mut self, expr: Expr) -> Result<(Expr, bool), String> {
        if self.rust_macro_bang(&expr) {
            return Ok((expr, true));
        }
        if self.check(TokenType::Bang) && !self.newline_before_current() {
            // expr! — unwrap with error propagation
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
            // expr?.field — optional chaining
            let span = Some(self.current_span());
            self.advance();
            let field = self.expect_any_name()?;
            return Ok((Expr::new(self.next_id(), span, ExprKind::OptionalChain {
                expr: Box::new(expr), field,
            }), true));
        }
        if self.check(TokenType::Question) && !self.newline_before_current() && !self.ternary_follows() {
            // expr? — convert to Option
            let span = Some(self.current_span());
            self.advance();
            return Ok((Expr::new(self.next_id(), span, ExprKind::ToOption {
                expr: Box::new(expr),
            }), true));
        }
        Ok((expr, false))
    }

    /// Handles the `.` postfix branch: tuple index (`expr.0`), field member
    /// access (`expr.field`), and module-qualified record literals
    /// (`module.TypeName { .. }`). Takes/returns the loop-carried postfix
    /// accumulator so the caller's loop shape stays intact.
    fn parse_postfix_dot(&mut self, expr: Expr) -> Result<Expr, String> {
        let dot_span = self.current_span();
        self.advance();
        // `obj.\n  method()` — the trailing-dot half of the chain continuation
        // rule (#1091). Once the `.` is consumed a continuation is mandatory,
        // so the newlines cannot be significant and the skip is unconditional
        // (same shape as the trailing-operator skip in `parse_expr_bp`).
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
        // #1510: `t.0.1` — the lexer greedily reads `0.1` as a FLOAT right
        // after the first dot, so a chained tuple index arrives here as one
        // Float token. Name the trap and the working spelling instead of the
        // generic "Expected name".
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
        // Capture the field's token span BEFORE `expect_any_name`
        // advances past it. The Member's span then covers the
        // full `object.field` — from the object's starting
        // column to the field token's end column (same-line
        // assumption: Almide's lexer never emits a Dot across
        // lines, since `.` before a newline is a syntax error).
        // This precise span powers E002's `try_replace` for
        // rename suggestions like `string.length` → `string.len`.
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
        // Module-qualified record literal: module.TypeName { field: value }
        // Detected when: the object is an Ident, the field starts with
        // uppercase, and the next token is { followed by ident: (record pattern)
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

    /// Parses the `{ .. }` body of a module-qualified record literal
    /// (`module.TypeName { .. }` or `module.TypeName { ...base, .. }`),
    /// reached from `parse_postfix_dot` once the qualified-record shape is
    /// confirmed. `expr` is the already-consumed `module` ident, used only
    /// to derive the qualified name.
    fn parse_postfix_qualified_record(&mut self, expr: Expr, field: Sym, full_span: Span) -> Result<Expr, String> {
        // Compose the qualified name: "module.TypeName"
        let module_name = match &expr.kind {
            ExprKind::Ident { name } => name.as_str().to_string(),
            _ => String::new(),
        };
        let qualified = sym(&format!("{}.{}", module_name, field));
        let open_rec = self.current().clone();
        self.advance(); // skip {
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

    /// Handles the `(` postfix branch: a call on the current postfix
    /// accumulator. Takes/returns `expr` like `parse_postfix_dot`.
    fn parse_postfix_call(&mut self, expr: Expr) -> Result<Expr, String> {
        let open = self.current().clone();
        let open_span = self.current_span();
        self.advance();
        let (args, named_args) = self.parse_call_args()?;
        // Capture the closing `)` span BEFORE `expect_closing`
        // so we can compute the full call range (callee-start ..
        // `)`-end) even on single-line calls. Multi-line calls
        // fall back to the `(`-span since `Span` is single-line.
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
        // Named argument: `name: expr`
        if self.check(TokenType::Ident)
            && self.peek_at(1).map(|t| &t.token_type) == Some(&TokenType::Colon)
            && self.peek_at(2).map(|t| &t.token_type) != Some(&TokenType::Colon) // not ::
        {
            let name = self.advance_and_get_sym();
            self.advance(); // skip :
            self.skip_newlines();
            let value = self.parse_expr()?;
            // Named args may begin after positionals; the reverse order
            // (a positional AFTER a named) is rejected in the else arm.
            named_args.push((name, value));
        } else {
            if !named_args.is_empty() {
                let tok = self.current();
                return Err(format!("positional argument after named argument at line {}:{}", tok.line, tok.col));
            }
            let expr = self.parse_expr()?;
            // Type ascription: `[]: List[Int]`, `[:]: Map[K,V]`, `(expr): Type`
            // Disambiguated from named args because those are consumed above
            // (only triggered when expr is NOT a bare Ident).
            if self.check(TokenType::Colon) && self.peek_at(1).map(|t| &t.token_type) != Some(&TokenType::Colon) {
                let span = expr.span;
                self.advance(); // skip :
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

/// Reject chained ranges: `0..1..2`.
///
/// `..` is non-associative for the same reason `<` is: there is no reading of
/// `0..1..2` that means anything. It used to parse (`..` binds right, so as
/// `0..(1..2)`), pass `almide check`, and only fall over in codegen as a rustc
/// type error in generated code (#899). Inspecting the BUILT node rather than
/// the next token catches it whichever way the operator associates.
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
