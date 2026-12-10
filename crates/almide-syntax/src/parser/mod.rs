/// Almide parser: Token stream → AST.
///
/// Input:    Vec<Token>
/// Output:   Program (decls, imports)
/// Owns:     syntax validation, operator precedence, ExprId assignment, depth limiting
/// Does NOT: type checking, name resolution, semantic validation

mod braceless_body;
pub mod caseless;
mod collections;
mod compounds;
mod declarations;
mod diagnostics;
mod entry;
mod fn_decls;
mod guard_let;
mod expressions;
mod fan;
pub use fan::{keyword_reads_as_member_head, renamed_fan_head_text};
pub mod grouping;
pub mod regroup;
pub mod hints;
mod helpers;
mod patterns;
mod primary;
mod recovery;
mod retired_range;
mod statements;
mod test_attributes;
mod test_braceless_body;
mod test_expr_precedence;
mod test_guard_let;
mod test_regroup;
mod test_let_rec;
mod test_assign_ascription;
mod test_multiline_tuple;
mod types;
mod var_destructure;
mod variant_comments;

use crate::lexer::{Token, TokenType};
use crate::diagnostic::Diagnostic;
use crate::ast::ExprId;


pub struct Parser {
    pub(crate) tokens: Vec<Token>,
    pub(crate) pos: usize,
    pub errors: Vec<Diagnostic>,
    pub(crate) file: Option<String>,
    pub(crate) next_expr_id: u32,
    pub(crate) depth: usize,
    pub(crate) peak: usize,
    /// Names of fn declarations whose body failed to parse. Downstream checker
    /// consults this set to suppress cascading "undefined function" diagnostics
    /// so LLMs see the real parse error on top instead of 3× E002 repeats.
    pub failed_fn_names: std::collections::HashSet<String>,
    /// Open `(`/`[` delimiter depth, maintained by `advance()`. Inside a
    /// delimiter the expression continues across newlines; at depth 0 a
    /// newline is a statement boundary — the `??` line-crossing guard (#1112)
    /// keys on this.
    pub(crate) delim_depth: usize,
    /// #1404: comments the token filter removed, keyed by the FILTERED index of
    /// the token that follows them, with the side they attach on. The parser
    /// walks the filtered stream, so `self.pos` is the lookup key.
    pub(crate) inline_comments: std::collections::HashMap<usize, Vec<(String, CommentSide)>>,
    /// Attachments resolved so far, moved into `Program.expr_comments` at the end.
    pub(crate) expr_comments: std::collections::HashMap<ExprId, crate::ast::ExprComments>,
    /// #1326: the comments collected from a continuation gap whose operator
    /// has been SEEN but not yet CONSUMED, keyed by the operator's filtered
    /// index. The Pratt loop that skips the gap may `break` on binding power
    /// and leave the operator to an outer loop; the outer loop is the one
    /// holding the operand the line actually ends with, so it drains this
    /// slot when it takes the operator at that same index. A stale entry (a
    /// speculative parse that backed out) never matches a later index and is
    /// simply overwritten.
    pub(crate) pending_gap: Option<(usize, Vec<GapComment>)>,
    /// #1997: while the HEAD of `match` / `while` / `for … in` is parsed, the
    /// `delim_depth` it started at. A `{` directly after the head opens the
    /// construct's body, so at that depth `scoped {` is the identifier
    /// `scoped` followed by the body — never a scoped block (`match scoped {`
    /// keeps its pre-#1997 meaning). Inside a `(`/`[` the depth is deeper and
    /// the scoped block is available again, as a struct literal is in Rust.
    pub(crate) block_head_depth: Option<usize>,
    /// #3370: the shape of the last `= <body>` `parse_fn_decl_body` parsed.
    pub(crate) last_fn_body: Option<braceless_body::FnBodyShape>,
    /// #3370: the top-level fn parsed immediately before the current
    /// declaration, when its body was one braceless expression — read by
    /// `top_decl_error` to explain an indented line that follows it.
    pub(crate) preceding_expr_fn: Option<braceless_body::ExprBodiedFn>,
    /// #1456: the caseless names this module declares as types or variant
    /// cases; their tokens were reclassified `TypeName`, and an
    /// interpolation hole's sub-parse applies the same set.
    pub(crate) caseless_type_names: std::collections::HashSet<String>,
    /// #4092 / #4266: raw E101 characters (`lexer::is_hidden_source_char`)
    /// found in the token stream (comments, string literals, stray
    /// characters), as `(char, line, col)`. Reported as E101 by `parse`, once
    /// the file name is known.
    pub(crate) hidden_chars: Vec<(char, usize, usize)>,
    /// #4266: every identifier spelling in the file with the position of its
    /// first occurrence, in source order — this parser's own tokens, then
    /// each interpolation hole's (a hole's sub-parser hands its list up).
    /// `parse` judges them for UTS #39 restriction level and confusables.
    pub(crate) idents: Vec<(String, usize, usize)>,
    /// #4531: read with the pre-16 operator grouping (`??` a postfix, the
    /// old binding powers). Only `almide fix`'s migration and the regrouping
    /// check (`regroup`) set it; every compile path parses with the current
    /// grammar.
    pub(crate) legacy_grouping: bool,
}

/// A comment collected from a continuation gap (#1326): the Newline/Comment
/// run between an operand and the infix operator, `|>`, or `.` chain link
/// that continues the expression on a later line.
#[derive(Debug, Clone)]
pub(crate) struct GapComment {
    pub text: String,
    /// A Newline precedes it within the run — it sits on a line of its own
    /// between the operand and the continuation. Otherwise it ends the line
    /// the operand is on.
    pub own_line: bool,
}

/// Which side of a node a removed comment binds to (#1404's ruling).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum CommentSide {
    /// Written before the following node — travels with it.
    Leading,
    /// Written after the preceding node — stays with it, never crosses a
    /// separator onto the next one.
    Trailing,
}

impl Parser {
    pub fn new(tokens: Vec<Token>) -> Self {
        // E101 (#4092): scanned BEFORE inline comments leave the stream, so a
        // bidi control in `f(1 /* … */, 2)` is seen like any other.
        let hidden_chars = Self::collect_hidden_chars(&tokens);
        let idents = if tokens.iter().all(|t| t.value.is_ascii() && t.raw.as_deref().is_none_or(str::is_ascii)) { Vec::new() } else { Self::collect_idents(&tokens) };
        let (mut tokens, inline_comments) = Self::drop_inline_comments(tokens);
        let caseless_type_names = caseless::declared_caseless_type_names(&tokens);
        caseless::reclassify(&mut tokens, &caseless_type_names);
        Parser { caseless_type_names, tokens, pos: 0, inline_comments, expr_comments: std::collections::HashMap::new(), pending_gap: None, errors: Vec::new(), file: None, next_expr_id: 0, depth: 0, peak: 0, failed_fn_names: std::collections::HashSet::new(), delim_depth: 0, block_head_depth: None, last_fn_body: None, preceding_expr_fn: None, hidden_chars, idents, legacy_grouping: false }
    }

    /// #4092 / #4266: every raw E101 character in the tokens' verbatim text
    /// (`raw` for the string family, `value` for comments and stray
    /// characters), located in the source as `(char, line, col)`. Whitespace
    /// outside tokens is only ` `, TAB, CR and LF, so every other character of
    /// the file is in some token's text.
    fn collect_hidden_chars(tokens: &[Token]) -> Vec<(char, usize, usize)> {
        let mut out = Vec::new();
        for tok in tokens {
            let text = tok.raw.as_deref().unwrap_or(&tok.value);
            for b in crate::lexer::find_hidden_chars(text) {
                let line = tok.line + b.line_offset;
                let col = if b.line_offset == 0 { tok.col + b.col_offset } else { b.col_offset + 1 };
                out.push((b.ch, line, col));
            }
        }
        out
    }

    /// #4266: each distinct identifier spelling (an `Ident` or `TypeName`
    /// token's NFC value) with its first position, in source order.
    fn collect_idents(tokens: &[Token]) -> Vec<(String, usize, usize)> {
        let mut seen = std::collections::HashSet::new();
        let mut out = Vec::new();
        for tok in tokens {
            if matches!(tok.token_type, TokenType::Ident | TokenType::TypeName) && seen.insert(tok.value.as_str()) {
                out.push((tok.value.clone(), tok.line, tok.col));
            }
        }
        out
    }

    /// Drop Comment tokens sitting INLINE mid-expression (`f(1 /* x */, 2)`) so the
    /// grammar never sees them — exactly the positions the old lexer-level skip made
    /// legal (#1318). Kept: own-line comments (preceded by a Newline or file start,
    /// or by another kept comment) and end-of-line comments (followed by Newline/EOF)
    /// — the two positions the comment_map machinery can collect and fmt can reprint.
    /// A dropped comment is still COUNTED by fmt's conservation verifier (it counts
    /// lexer tokens), so an inline comment makes fmt refuse loudly instead of
    /// deleting it silently.
    fn drop_inline_comments(
        tokens: Vec<Token>,
    ) -> (Vec<Token>, std::collections::HashMap<usize, Vec<(String, CommentSide)>>) {
        let mut kept: Vec<Token> = Vec::with_capacity(tokens.len());
        let mut inline: std::collections::HashMap<usize, Vec<(String, CommentSide)>> =
            std::collections::HashMap::new();
        // The stream is consumed, never cloned (#4458): a token's type is all
        // the lookahead reads.
        let mut tokens = tokens.into_iter().peekable();
        while let Some(tok) = tokens.next() {
            let next_ty = tokens.peek().map(|t| t.token_type);
            if tok.token_type == TokenType::Comment {
                let own_line = matches!(
                    kept.last().map(|t| &t.token_type),
                    None | Some(TokenType::Newline) | Some(TokenType::Comment)
                );
                let end_of_line = matches!(
                    next_ty,
                    None | Some(TokenType::Newline) | Some(TokenType::EOF)
                );
                if !own_line && !end_of_line {
                    // #1404: removed from the stream so the grammar never sees
                    // it, but RECORDED against the position it was written at,
                    // so fmt can put it back. The side follows the ruling: a
                    // comment whose next token CLOSES or SEPARATES something,
                    // or is an INFIX OPERATOR (`1 /* x */ + 2` — nothing an
                    // operator can be a leading comment of), or is another
                    // comment, was written after the node it follows and
                    // stays with it; otherwise it introduces the node that
                    // comes next. `-` is excluded from the operator set: it
                    // may open the next operand (`f(a, /* c */ -1)`).
                    let side = match next_ty {
                        Some(TokenType::Comma)
                        | Some(TokenType::RParen)
                        | Some(TokenType::RBracket)
                        | Some(TokenType::RBrace)
                        | Some(TokenType::Comment) => CommentSide::Trailing,
                        Some(tt) if tt != TokenType::Minus && Self::INFIX_TOKENS.contains(&tt) => {
                            CommentSide::Trailing
                        }
                        _ => CommentSide::Leading,
                    };
                    inline.entry(kept.len()).or_default().push((tok.value, side));
                    continue;
                }
            }
            kept.push(tok);
        }
        (kept, inline)
    }

    pub(crate) fn next_id(&mut self) -> ExprId {
        let id = ExprId(self.next_expr_id);
        self.next_expr_id += 1;
        id
    }

    pub fn expr_id_counter(&self) -> u32 { self.next_expr_id }

    pub fn nesting_reached(&self) -> usize { self.peak }

    pub(crate) fn enter_depth(&mut self) -> Result<(), String> {
        self.depth += 1;
        let entered = self.reach(self.depth);
        if entered.is_err() {
            self.depth -= 1;
        }
        entered
    }

    pub(crate) fn reach(&mut self, level: usize) -> Result<(), String> {
        self.peak = self.peak.max(level);
        // The `nesting` row of the compile-cost budget table (ADR-0030).
        let max = almide_base::budget::limit(almide_base::budget::BudgetId::Nesting);
        almide_base::budget::observe(almide_base::budget::BudgetId::Nesting, level as u64);
        if level as u64 > max {
            Err(format!("expression nesting too deep (max {max})"))
        } else {
            Ok(())
        }
    }

    pub(crate) fn run_scope<T>(&mut self, run: impl FnOnce(&mut Self) -> Result<T, String>) -> Result<T, String> {
        let outer = std::mem::replace(&mut self.peak, self.depth);
        let result = run(self);
        self.peak = self.peak.max(outer);
        result
    }

    pub(crate) fn nested<T>(&mut self, inner: impl FnOnce(&mut Self) -> Result<T, String>) -> Result<T, String> {
        self.enter_depth()?;
        let result = inner(self);
        self.exit_depth();
        result
    }

    pub(crate) fn exit_depth(&mut self) {
        self.depth = self.depth.saturating_sub(1);
    }

    pub fn new_with_id_offset(tokens: Vec<Token>, id_offset: u32) -> Self {
        let mut p = Self::new(tokens);
        p.next_expr_id = id_offset;
        p
    }

    /// Apply an enclosing module's caseless type-side names (#1456) to this
    /// parser's tokens — for a sub-parse that cannot see the declarations.
    pub(crate) fn with_caseless_type_names(mut self, names: &std::collections::HashSet<String>) -> Self {
        caseless::reclassify(&mut self.tokens, names);
        self.caseless_type_names.extend(names.iter().cloned());
        self
    }

    pub fn with_file(mut self, file: &str) -> Self {
        self.file = Some(file.to_string());
        self
    }

    /// Parse with the operator grouping of dialects 1–15 (#4531): `??` a
    /// postfix binding tighter than every binary operator, `|>` below the
    /// ranges. For reading a file the way it was WRITTEN — `almide fix`
    /// migrates it by printing that tree with explicit parentheses.
    pub fn with_legacy_grouping(mut self, legacy: bool) -> Self {
        self.legacy_grouping = legacy;
        self
    }
}
