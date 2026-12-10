use crate::lexer::TokenType;
use crate::ast::*;
use crate::intern::{Sym, sym};
use super::Parser;

/// Parse an integer literal raw spelling (same syntax the lexer
/// accepts for `TokenType::Int`): decimal, `0x` hex, and `_`
/// digit separators.
fn parse_int_literal(raw: &str) -> Result<i64, String> {
    let clean = raw.replace('_', "");
    if let Some(hex) = clean.strip_prefix("0x").or_else(|| clean.strip_prefix("0X")) {
        i64::from_str_radix(hex, 16).map_err(|e| e.to_string())
    } else {
        clean.parse::<i64>().map_err(|e| e.to_string())
    }
}

/// Convert a generic `Attribute` that the user wrote as `@extern(...)`
/// into the legacy typed `ExternAttr`. Mirrors the old hand-written
/// parser so diagnostics stay recognizable.
fn extract_extern_attr(attr: &Attribute) -> Result<ExternAttr, String> {
    let positional = attr.args.iter().take_while(|a| a.name.is_none()).count();
    let args = &attr.args[..positional];
    if args.len() != 3 {
        // A 4th positional is most likely the Promise marker written bare
        // (`async` / `promise`): name the one spelling there is (#3371).
        let hint = if args.len() > 3 {
            let at = attr.span.map(|s| format!(" at line {}:{}", s.line, s.col)).unwrap_or_default();
            format!("{at}\n  Hint: Anything after the 3rd argument is named; the only one is `returns: promise`, for a JS hook that returns a Promise: `@extern(wasm, \"js\", \"name\", returns: promise)`")
        } else {
            String::new()
        };
        return Err(format!(
            "@extern expects 3 positional arguments (target, \"module\", \"function\"); got {}{hint}",
            args.len()
        ));
    }
    let target = match &args[0] {
        AttrArg { name: None, value: AttrValue::Ident { name } } => *name,
        _ => return Err("@extern first argument must be a bare identifier target (e.g. `rust`)".into()),
    };
    let module = match &args[1] {
        AttrArg { name: None, value: AttrValue::String { value } } => sym(value),
        _ => return Err("@extern second argument must be a string literal module".into()),
    };
    let function = match &args[2] {
        AttrArg { name: None, value: AttrValue::String { value } } => sym(value),
        _ => return Err("@extern third argument must be a string literal function".into()),
    };
    let returns_promise = extern_named_args(attr, &attr.args[positional..], target.as_str(), module.as_str(), function.as_str())?;
    Ok(ExternAttr { target, module, function, returns_promise })
}

/// The named arguments after `@extern`'s three positional ones (#3371). The
/// only one is `returns: promise`, on `@extern(wasm, "js", "name", ...)`:
/// the JS hook answers with a Promise. Returns whether it is present.
fn extern_named_args(attr: &Attribute, named: &[AttrArg], target: &str, module: &str, function: &str) -> Result<bool, String> {
    let at = attr.span.map(|s| format!(" at line {}:{}", s.line, s.col)).unwrap_or_default();
    let spelled = format!("@extern(wasm, \"js\", \"{function}\", returns: promise)");
    let mut returns_promise = false;
    for arg in named {
        let Some(name) = arg.name else {
            return Err(format!(
                "@extern takes its 3 positional arguments first; a positional argument after a named one is not allowed{at}\n  Hint: Write the target, \"module\" and \"function\" first, then the named argument: `{spelled}`"
            ));
        };
        match (name.as_str(), &arg.value) {
            ("returns", AttrValue::Ident { name: v }) if v.as_str() == "promise" => {
                if returns_promise {
                    return Err(format!("@extern repeats `returns: promise`{at}\n  Hint: Write it once: `{spelled}`"));
                }
                returns_promise = true;
            }
            ("returns", _) => {
                return Err(format!(
                    "@extern's `returns` takes only `promise` (the JS hook answers with a Promise){at}\n  Hint: Write `{spelled}`, or drop `returns` when the hook returns its value directly"
                ));
            }
            (other, _) => {
                return Err(format!(
                    "@extern has no named argument `{other}`{at}\n  Hint: The only named argument is `returns: promise`, for a JS hook that returns a Promise: `{spelled}`"
                ));
            }
        }
    }
    if returns_promise && (target != "wasm" || module != "js") {
        return Err(format!(
            "`returns: promise` applies only to @extern(wasm, \"js\", ...), not @extern({target}, \"{module}\", ...){at}\n  Hint: It marks a hook of the generated JS host (`--host js`) that returns a Promise; drop it here, or bind the hook as `{spelled}`"
        ));
    }
    Ok(returns_promise)
}

/// Convert a generic `Attribute` that the user wrote as `@export(...)`
/// into the legacy typed `ExportAttr`.
fn extract_export_attr(attr: &Attribute) -> Result<ExportAttr, String> {
    let positional = attr.args.iter().take_while(|a| a.name.is_none()).count();
    let args = &attr.args[..positional];
    if args.len() != 2 {
        // A 3rd positional is most likely the address marker written bare:
        // name the one spelling there is (#4519).
        let hint = if args.len() > 2 {
            let at = attr.span.map(|s| format!(" at line {}:{}", s.line, s.col)).unwrap_or_default();
            format!("{at}\n  Hint: Anything after the 2nd argument is named; the only one is `returns: address`, for a wasm export whose Region result crosses as its address alone: `@export(wasm, \"name\", returns: address)`")
        } else {
            String::new()
        };
        return Err(format!(
            "@export expects 2 positional arguments (target, \"symbol\"); got {}{hint}",
            args.len()
        ));
    }
    let target = match &args[0] {
        AttrArg { name: None, value: AttrValue::Ident { name } } => *name,
        _ => return Err("@export first argument must be a bare identifier target (e.g. `c`)".into()),
    };
    let symbol = match &args[1] {
        AttrArg { name: None, value: AttrValue::String { value } } => sym(value),
        _ => return Err("@export second argument must be a string literal symbol".into()),
    };
    let returns_address = export_named_args(attr, &attr.args[positional..], target.as_str(), symbol.as_str())?;
    Ok(ExportAttr { target, symbol, returns_address })
}

/// The named arguments after `@export`'s two positional ones (#4519). The
/// only one is `returns: address`, on `@export(wasm, "name", ...)`: the
/// export's Region result crosses as its data address alone. The same
/// `returns:` key `@extern` takes for `returns: promise` (#3371), so the one
/// named argument either boundary attribute has says what the boundary
/// returns. Returns whether it is present.
fn export_named_args(attr: &Attribute, named: &[AttrArg], target: &str, symbol: &str) -> Result<bool, String> {
    let at = attr.span.map(|s| format!(" at line {}:{}", s.line, s.col)).unwrap_or_default();
    let spelled = format!("@export(wasm, \"{symbol}\", returns: address)");
    let mut returns_address = false;
    for arg in named {
        let Some(name) = arg.name else {
            return Err(format!(
                "@export takes its 2 positional arguments first; a positional argument after a named one is not allowed{at}\n  Hint: Write the target and \"symbol\" first, then the named argument: `{spelled}`"
            ));
        };
        match (name.as_str(), &arg.value) {
            ("returns", AttrValue::Ident { name: v }) if v.as_str() == "address" => {
                if returns_address {
                    return Err(format!("@export repeats `returns: address`{at}\n  Hint: Write it once: `{spelled}`"));
                }
                returns_address = true;
            }
            ("returns", _) => {
                return Err(format!(
                    "@export's `returns` takes only `address` (the Region result crosses as its data address alone){at}\n  Hint: Write `{spelled}`, or drop `returns` for the `(ptr, len)` pair"
                ));
            }
            (other, _) => {
                return Err(format!(
                    "@export has no named argument `{other}`{at}\n  Hint: The only named argument is `returns: address`, for a wasm export whose Region result crosses as its address alone: `{spelled}`"
                ));
            }
        }
    }
    if returns_address && target != "wasm" {
        return Err(format!(
            "`returns: address` applies only to @export(wasm, ...), not @export({target}, ...){at}\n  Hint: It makes a wasm export's Region result cross as its data address alone: `{spelled}`"
        ));
    }
    Ok(returns_address)
}

impl Parser {
    // ── Module & Import ───────────────────────────────────────────

    pub(crate) fn parse_module_decl(&mut self) -> Result<Decl, String> {
        let span = self.current_span();
        self.expect(TokenType::Module)?;
        let path = self.parse_module_path()?;
        Ok(Decl::Module { path, span: Some(span) })
    }

    /// `import fan` on a line of its own (no alias, no selector): the no-op
    /// import of an always-in-scope surface (#2541). Any other shape that
    /// starts `import fan` still reaches `parse_import_decl`'s diagnostic.
    pub(crate) fn at_bare_import_fan(&self) -> bool {
        self.check(TokenType::Import)
            && self.peek_at(1).map(|t| &t.token_type) == Some(&TokenType::Fan)
            && matches!(
                self.peek_at(2).map(|t| &t.token_type),
                None | Some(TokenType::Newline) | Some(TokenType::Comment) | Some(TokenType::EOF)
            )
    }

    pub(crate) fn parse_import_decl(&mut self) -> Result<Decl, String> {
        let span = self.current_span();
        self.expect(TokenType::Import)?;

        if self.check(TokenType::LBrace) {
            let tok = self.current();
            return Err(format!(
                "Unexpected '{{' in import at line {}:{}\n  Hint: Almide imports don't use braces. Write: import json (not import {{ json }})",
                tok.line, tok.col
            ));
        }

        // `fan` is a keyword head, not a module. A bare `import fan` never
        // reaches here (the caller accepts it as a no-op, #2541); what does is
        // `import fan as f` / `import fan.{…}` — an alias or selector for a
        // surface that has no module behind it. Without this the user gets a
        // raw "Expected identifier (got Fan 'fan')" that hides the actual fix.
        if self.check(TokenType::Fan) {
            let tok = self.current();
            return Err(format!(
                "'fan' is auto-available — it is a built-in surface, not a module, so it takes no alias or selector, at line {}:{}\n  Hint: Write `fan.timeout(...)` / `fan.map(...)` directly — fan is always in scope; a plain `import fan` is accepted but not needed",
                tok.line, tok.col
            ));
        }

        let path = self.parse_module_path()?;

        // Selective import: import mod.{ A, B }
        if self.check(TokenType::Dot)
            && self.peek_at(1).map(|t| &t.token_type) == Some(&TokenType::LBrace)
        {
            self.advance();
            let open = self.current().clone();
            self.expect(TokenType::LBrace)?;
            let mut names = Vec::new();
            names.push(self.expect_any_name()?);
            while self.check(TokenType::Comma) {
                self.advance();
                if self.check(TokenType::RBrace) { break; }
                names.push(self.expect_any_name()?);
            }
            self.expect_closing(TokenType::RBrace, open.line, open.col, "selective import")?;
            return Ok(Decl::Import { path, names: Some(names), alias: None, span: Some(self.span_to_prev_end(span)) });
        }

        let alias = if self.check_ident("as") {
            self.advance();
            Some(self.expect_module_name()?)
        } else {
            None
        };

        Ok(Decl::Import { path, names: None, alias, span: Some(self.span_to_prev_end(span)) })
    }

    /// A module name — an `import` / `module` path segment or an `import … as`
    /// alias — is ASCII (#1456). It is a qualifier, and a caseless name in
    /// qualifier position reads as a type (`地理.作る` would be a method of a
    /// type `地理`); a path segment is also a file name, which a file system
    /// may store decomposed — the reason Rust refuses a non-ASCII file-backed
    /// `mod` (E0754). One rule here keeps every later stage's spelling test
    /// sound: no qualifier a program can write is caseless. The refusal is
    /// recorded and the name kept, so its uses do not cascade into
    /// undefined-name errors.
    fn expect_module_name(&mut self) -> Result<Sym, String> {
        let (line, col) = (self.current().line, self.current().col);
        let name = self.expect_ident()?;
        if name.as_str().is_ascii() {
            return Ok(name);
        }
        let msg = format!(
            "module name '{}' is not ASCII at line {}:{}\n  Hint: Module names are qualifiers and file names, so they are ASCII. \
             Rename the module (and its file) or the alias to an ASCII name, e.g. `geo`; the module's types, \
             functions and fields may keep their non-ASCII names (`geo.住所`).",
            name, line, col
        );
        self.errors.push(self.string_to_diagnostic(&msg));
        Ok(name)
    }

    fn parse_module_path(&mut self) -> Result<Vec<Sym>, String> {
        let mut parts = Vec::new();
        parts.push(self.expect_module_name()?);
        while self.check(TokenType::Dot)
            && self.peek_at(1).map(|t| &t.token_type) == Some(&TokenType::Ident)
        {
            self.advance();
            parts.push(self.expect_module_name()?);
        }
        // Hint: `import self.protocol` → suggest backtick escaping
        if self.check(TokenType::Dot) {
            if let Some(next) = self.peek_at(1) {
                let v = &next.value;
                if !v.is_empty() && v.chars().next().map_or(false, |c| c.is_ascii_lowercase()) {
                    return Err(format!(
                        "'{}' is a keyword and cannot be used as a module name directly.\n  Hint: Use backtick escaping: import {}.`{}`",
                        v,
                        parts.iter().map(|s| s.as_str()).collect::<Vec<_>>().join("."),
                        v
                    ));
                }
            }
        }
        Ok(parts)
    }

    // ── Top-level Declarations ────────────────────────────────────

    pub(crate) fn parse_top_decl(&mut self) -> Result<Decl, String> {
        if let Some(decl) = self.parse_keyword_top_decl() {
            return decl;
        }
        if self.check(TokenType::Fn) || self.check(TokenType::Pub)
            || self.check(TokenType::Effect)
            || self.check(TokenType::Local) || self.check(TokenType::Mod)
            || self.at_scoped_fn_head()
        {
            return self.parse_qualified_top_decl();
        }
        if self.respell_foreign_decl_keyword() {
            return self.nested(|p| p.parse_top_decl());
        }
        Err(self.top_decl_error())
    }

    /// A function head spelled `def` / `function` / `func` / `fun` / `proc`
    /// (Python / JS / Go / Kotlin / Nim), or a constant spelled `const` /
    /// `val`, followed by its name: one error with the top-level hint table's
    /// suggestion, and the keyword reads as `fn` / `let` so the declaration
    /// is kept — dropping it failed every use of it as well.
    fn respell_foreign_decl_keyword(&mut self) -> bool {
        let tok = self.current();
        if tok.token_type != TokenType::Ident { return false; }
        let (tt, word) = match tok.value.as_str() {
            "def" | "function" | "func" | "fun" | "proc" => (TokenType::Fn, "fn"),
            "const" | "val" => (TokenType::Let, "let"),
            _ => return false,
        };
        let named = self.peek_at(1).is_some_and(|n| n.line == tok.line
            && matches!(n.token_type, TokenType::Ident | TokenType::TypeName));
        let Some(hint) = self.check_hint(None, super::hints::HintScope::TopLevel) else { return false };
        if !named { return false; }
        let message = hint.message.unwrap_or_else(|| format!("'{}' is not a keyword in Almide", tok.value));
        let diag = self.diag_error(message, hint.hint, "declaration")
            .with_try(if word == "fn" { "fn f(x: Int) -> Int = x + 1" } else { "let K = 3" });
        self.errors.push(diag);
        let tok = &mut self.tokens[self.pos];
        tok.token_type = tt;
        tok.value = word.to_string();
        true
    }

    /// The declarations a SINGLE leading keyword selects outright. `None` means
    /// the head is not one of them, so the caller tries the qualified forms.
    fn parse_keyword_top_decl(&mut self) -> Option<Result<Decl, String>> {
        if self.check(TokenType::At) {
            return Some(
                self.collect_fn_attrs()
                    .and_then(|(e, x, a)| self.parse_fn_decl_with_attrs(e, x, a)),
            );
        }
        if self.check(TokenType::Type) {
            return Some(self.parse_type_decl());
        }
        if self.check(TokenType::Protocol) {
            return Some(self.parse_protocol_decl());
        }
        if self.check(TokenType::Let) {
            return Some(self.parse_top_let(Visibility::Public, false));
        }
        if self.check(TokenType::Var) {
            return Some(self.parse_top_let(Visibility::Public, true));
        }
        if self.check(TokenType::Test) {
            return Some(self.parse_test_decl());
        }
        None
    }

    /// The heads that can introduce more than one declaration form:
    /// `pub let|var`, `local|mod test|type|let|var`, and otherwise a `fn`.
    fn parse_qualified_top_decl(&mut self) -> Result<Decl, String> {
        if self.check(TokenType::Pub) {
            let after_pub = self.peek_at(1).map(|t| &t.token_type);
            if after_pub == Some(&TokenType::Let) {
                self.advance();
                return self.parse_top_let(Visibility::Public, false);
            }
            if after_pub == Some(&TokenType::Var) {
                self.advance();
                return self.parse_top_let(Visibility::Public, true);
            }
            if let Some(decl) = self.parse_pub_on_unmodified_decl() {
                return decl;
            }
        }
        if self.check(TokenType::Local) || self.check(TokenType::Mod) {
            // local test where { ... } / mod test where { ... }
            let peek1 = self.peek_at(1).map(|t| &t.token_type);
            if peek1 == Some(&TokenType::Test) {
                return self.parse_test_where_def();
            }
            if peek1 == Some(&TokenType::Type) {
                return self.parse_type_decl();
            }
            if peek1 == Some(&TokenType::Let) || peek1 == Some(&TokenType::Var) {
                let vis = self.parse_visibility();
                let is_var = self.check(TokenType::Var);
                return self.parse_top_let(vis, is_var);
            }
        }
        self.parse_fn_decl()
    }

    /// E097 (#3505): `pub` before a `type`, `protocol` or `test` — the Rust /
    /// TypeScript reflex for an exported type. `pub` is only ever an explicit
    /// spelling of a fn's or top-level let's default visibility; a type and a
    /// protocol are public without a modifier and a test block has none, so
    /// the `pub` adds nothing and the parser used to stop at it with "Expected
    /// Fn (got Type 'type')". Reported with a machine-applicable deletion of
    /// the keyword, then the declaration parses as if it were absent — the
    /// program without `pub` is the one the author wrote. `None` when the
    /// token after `pub` is none of the three.
    fn parse_pub_on_unmodified_decl(&mut self) -> Option<Result<Decl, String>> {
        let kw = match self.peek_at(1).map(|t| &t.token_type) {
            Some(TokenType::Type) => "type",
            Some(TokenType::Protocol) => "protocol",
            Some(TokenType::Test) => "test",
            _ => return None,
        };
        let hint = match kw {
            "test" => "A `test` block has no visibility. Remove `pub`.".to_string(),
            _ => format!(
                "A `{kw}` is public by default — importers see it without a modifier. Remove `pub`; \
                 to narrow it, write `mod {kw}` (this project) or `local {kw}` (this file)."
            ),
        };
        let diag = self
            .diag_error(format!("`pub` does not apply to `{kw}` — remove `pub`"), hint, format!("pub {kw}"))
            .with_code("E097");
        let diag = match self.pub_deletion_span() {
            // Machine-applicable: the declaration means the same with and
            // without the keyword, so the deletion decides nothing.
            Some((line, col, end_col)) => diag.with_machine_fix(line, col, end_col, ""),
            None => diag.with_try(format!("{kw} ...")),
        };
        self.errors.push(diag);
        self.advance(); // `pub`
        Some(match kw {
            "type" => self.parse_type_decl(),
            "protocol" => self.parse_protocol_decl(),
            _ => self.parse_test_decl(),
        })
    }

    /// The range `almide fix` deletes from `pub type …`: the `pub` keyword
    /// plus the blanks up to the next token on the same line, from the
    /// lexer's token positions only (the [`Self::letin_deletion_span`] rule).
    fn pub_deletion_span(&self) -> Option<(usize, usize, usize)> {
        let tok = self.current();
        if tok.token_type != TokenType::Pub || tok.line == 0 || tok.col == 0 || tok.end_col <= tok.col {
            return None;
        }
        match self.peek_at(1) {
            Some(next) if next.line == tok.line && next.col > tok.end_col => Some((tok.line, tok.col, next.col)),
            _ => None,
        }
    }

    /// The "not a declaration" diagnostic, with the top-level hint table's
    /// suggestion when it has one.
    fn top_decl_error(&mut self) -> String {
        let tok = self.current();
        let (line, col, token_type, value) =
            (tok.line, tok.col, tok.token_type.clone(), tok.value.clone());
        if token_type == TokenType::Unknown {
            return self.unknown_char_error(&value, line, col);
        }
        let typo_hint = self.check_hint(None, super::hints::HintScope::TopLevel);
        // #3370: an indented line after a braceless `fn … =` body. Pushed as
        // the rich diagnostic; the entry loop then skips the string twin. A
        // keyword-typo hint (`return`, `const`, `def`, ...) wins: that line is
        // wrong inside braces too. The loop-keyword hint does not — "no
        // top-level loops" misreads a loop the author indented into the body.
        let loop_head = matches!(value.as_str(), "while" | "for" | "loop");
        if (typo_hint.is_none() || loop_head)
            && let Some(diag) = self.braceless_body_overflow()
        {
            let msg = format!("{} at line {}:{}", diag.message, line, col);
            self.errors.push(diag);
            return msg;
        }
        if let Some(result) = typo_hint {
            let msg = result.message.as_deref().unwrap_or("Unexpected token at top level");
            return format!("{} at line {}:{}\n  Hint: {}", msg, line, col, result.hint);
        }
        format!(
            "Expected top-level declaration (fn, effect fn, type, let, var, protocol, test) at line {}:{} (got {:?} '{}')",
            line, col, token_type, value
        )
    }

    fn parse_top_let(&mut self, visibility: Visibility, mutable: bool) -> Result<Decl, String> {
        let span = self.current_span();
        if mutable {
            self.expect(TokenType::Var)?;
        } else {
            self.expect(TokenType::Let)?;
        }
        let name = self.expect_any_name()?;
        let ty = if self.check(TokenType::Colon) {
            self.advance();
            Some(self.parse_type_expr()?)
        } else {
            None
        };
        self.expect(TokenType::Eq)?;
        self.skip_newlines();
        let value = self.parse_expr()?;
        Ok(Decl::TopLet { name, ty, value, mutable, visibility, span: Some(span) })
    }

    /// Parse `@name(args)?` declarations that precede a fn decl.
    ///
    /// Returns three buckets: `@extern` and `@export` are routed to
    /// their legacy typed structs so existing consumers keep working;
    /// any other `@name(...)` lands in a generic `Vec<Attribute>` that
    /// new tooling (stdlib unification, MLIR schedules, rewrite rules)
    /// can inspect without pattern-matching over the typed structs.
    fn collect_fn_attrs(&mut self) -> Result<(Vec<ExternAttr>, Vec<ExportAttr>, Vec<Attribute>), String> {
        let mut extern_attrs = Vec::new();
        let mut export_attrs = Vec::new();
        let mut attrs = Vec::new();
        while self.check(TokenType::At) {
            let attr = self.parse_attribute()?;
            match attr.name.as_str() {
                "extern" => extern_attrs.push(extract_extern_attr(&attr)?),
                "export" => export_attrs.push(extract_export_attr(&attr)?),
                _ => attrs.push(attr),
            }
            self.skip_newlines();
        }
        Ok((extern_attrs, export_attrs, attrs))
    }

    /// Parse a single `@name` or `@name(args...)`. Positioned at the
    /// leading `@` token.
    pub(crate) fn parse_attribute(&mut self) -> Result<Attribute, String> {
        let span = self.current_span();
        self.expect(TokenType::At)?;
        let name = self.expect_ident_like_name()?;
        let args = if self.check(TokenType::LParen) {
            let open = self.current().clone();
            self.advance();
            self.skip_newlines();
            let mut args = Vec::new();
            if !self.check(TokenType::RParen) {
                args.push(self.parse_attr_arg()?);
                while self.check(TokenType::Comma) {
                    self.advance();
                    self.skip_newlines();
                    if self.check(TokenType::RParen) { break; }
                    args.push(self.parse_attr_arg()?);
                }
                self.skip_newlines();
            }
            self.expect_closing(TokenType::RParen, open.line, open.col, "attribute argument list")?;
            args
        } else {
            // `@pure` / `@inline` style — no parens, no args.
            Vec::new()
        };
        Ok(Attribute { name, args, span: Some(span) })
    }

    /// Parse one arg inside `@name(...)`: either `value` (positional)
    /// or `name=value` (named). The lookahead for `name=` is an ident
    /// followed by `=` that is NOT `==`.
    fn parse_attr_arg(&mut self) -> Result<AttrArg, String> {
        // `name: value` is the call-argument spelling, and the one
        // `@extern(..., returns: promise)` is written in (#3371).
        let is_named = self.check(TokenType::Ident)
            && matches!(self.peek_at(1).map(|t| &t.token_type), Some(&TokenType::Eq) | Some(&TokenType::Colon));
        let name = if is_named {
            let n = self.expect_ident()?;
            self.advance(); // consume `=` / `:`
            Some(n)
        } else {
            None
        };
        let value = self.parse_attr_value()?;
        Ok(AttrArg { name, value })
    }

    /// Attribute values are a narrow subset of expressions: literals
    /// and bare identifiers. Negative ints are accepted via a `-`
    /// prefix so callers can write `@foo(-1)`.
    fn parse_attr_value(&mut self) -> Result<AttrValue, String> {
        let tok = self.current().clone();
        match tok.token_type {
            TokenType::String => {
                self.advance();
                Ok(AttrValue::String { value: tok.value })
            }
            TokenType::Int => {
                self.advance();
                parse_int_literal(&tok.value).map(|v| AttrValue::Int { value: v })
                    .map_err(|e| format!("Invalid integer literal in attribute at line {}:{} — {}", tok.line, tok.col, e))
            }
            TokenType::Minus => {
                self.advance();
                let inner = self.current().clone();
                if inner.token_type != TokenType::Int {
                    return Err(format!(
                        "Expected integer literal after '-' in attribute at line {}:{}",
                        inner.line, inner.col
                    ));
                }
                self.advance();
                parse_int_literal(&inner.value).map(|v| AttrValue::Int { value: -v })
                    .map_err(|e| format!("Invalid integer literal in attribute at line {}:{} — {}", tok.line, tok.col, e))
            }
            TokenType::True => {
                self.advance();
                Ok(AttrValue::Bool { value: true })
            }
            TokenType::False => {
                self.advance();
                Ok(AttrValue::Bool { value: false })
            }
            TokenType::Ident => {
                let name = sym(&tok.value);
                self.advance();
                Ok(AttrValue::Ident { name })
            }
            _ => {
                Err(format!(
                    "Expected attribute value (string, int, bool, or identifier) at line {}:{} (got {:?} '{}')",
                    tok.line, tok.col, tok.token_type, tok.value
                ))
            }
        }
    }

    /// Accept an identifier or soft-keyword in attribute name position
    /// (`extern`, `export`, `pure`, `inline_rust`, ...). Uses the same
    /// acceptance set as `expect_any_name` but without forcing a fn
    /// name context.
    fn expect_ident_like_name(&mut self) -> Result<Sym, String> {
        // `extern` / `export` / `effect` / other soft keywords might
        // be tokenized as keywords; fall back to their raw spelling.
        let tok = self.current().clone();
        match tok.token_type {
            TokenType::Ident => {
                let name = sym(&tok.value);
                self.advance();
                Ok(name)
            }
            _ => {
                // Accept keyword-ish tokens by raw spelling so that
                // @extern / @effect etc. still reach the generic path
                // should a caller need them. Error only if the value
                // is empty (not a word-like token).
                if tok.value.chars().next().map_or(false, |c| c.is_alphabetic() || c == '_') {
                    let name = sym(&tok.value);
                    self.advance();
                    Ok(name)
                } else {
                    Err(format!(
                        "Expected attribute name after '@' at line {}:{} (got {:?} '{}')",
                        tok.line, tok.col, tok.token_type, tok.value
                    ))
                }
            }
        }
    }

    fn parse_fn_decl_with_attrs(&mut self, extern_attrs: Vec<ExternAttr>, export_attrs: Vec<ExportAttr>, attrs: Vec<Attribute>) -> Result<Decl, String> {
        let mut decl = self.parse_fn_decl()?;
        if let Decl::Fn {
            extern_attrs: ref mut ea,
            export_attrs: ref mut xa,
            attrs: ref mut aa,
            ..
        } = decl {
            *ea = extern_attrs;
            *xa = export_attrs;
            *aa = attrs;
        }
        Ok(decl)
    }

    fn parse_type_decl(&mut self) -> Result<Decl, String> {
        let span = self.current_span();
        let visibility = self.parse_visibility();
        self.expect(TokenType::Type)?;
        let name = self.expect_type_name()?;
        let generics = self.try_parse_generic_params()?;
        // Conventions: type Name: Eq, Show = ...
        // Each entry is a protocol reference (#1589): `ports.Repository[K, V]`
        // keeps its bare name in `deriving` and its qualifier / type
        // arguments in `deriving_refs`.
        let mut refs = Vec::new();
        let mut deriving_spans = Vec::new();
        let deriving = if self.check(TokenType::Colon) {
            self.advance();
            let mut d = Vec::new();
            let (n, r, sp) = self.parse_protocol_ref()?;
            d.push(n); refs.push(r); deriving_spans.push(sp);
            while self.check(TokenType::Comma) {
                self.advance();
                let (n, r, sp) = self.parse_protocol_ref()?;
                d.push(n); refs.push(r); deriving_spans.push(sp);
            }
            Some(d)
        } else {
            None
        };
        let deriving_refs = crate::ast::protocol_refs_if_any(refs);
        self.skip_newlines();
        self.expect(TokenType::Eq)?;
        let type_start = self.pos;
        self.skip_newlines();
        let ty = self.parse_type_expr()?;
        // In type declarations, Union of all-uppercase Simple names is a Variant (enum)
        // e.g., `type Color = Red | Green | Blue` → Variant, not Union
        let ty = match ty {
            TypeExpr::Union { ref members } if members.iter().all(|m| matches!(m, TypeExpr::Simple { name } if name.starts_with(char::is_uppercase))) => {
                TypeExpr::Variant {
                    comments: Vec::new(),
                    multiline: false,
                    cases: members.iter().map(|m| {
                        if let TypeExpr::Simple { name } = m { VariantCase::Unit { name: name.clone() } } else { unreachable!() }
                    }).collect(),
                }
            }
            other => other,
        };
        let mut ty = ty;
        if let TypeExpr::Variant { comments, multiline, .. } = &mut ty {
            // A comment ending the LAST case's line sits after the type's
            // tokens; left in the stream, the top level filed it under the
            // next declaration and fmt moved it there (#3393). It belongs to
            // that case, like any earlier case's same-line comment.
            let last_line = self.pos.checked_sub(1).and_then(|i| self.tokens.get(i)).map(|t| t.line);
            let mut end = self.pos;
            while self.tokens.get(end).is_some_and(|t| t.token_type == TokenType::Comment && Some(t.line) == last_line) {
                end += 1;
            }
            self.pos = end;
            (*comments, *multiline) = super::variant_comments::collect(&self.tokens[type_start..end]);
        }
        Ok(Decl::Type { name, ty, deriving, deriving_refs, deriving_spans, visibility, generics, span: Some(span) })
    }

    fn parse_protocol_decl(&mut self) -> Result<Decl, String> {
        let span = self.current_span();
        self.expect(TokenType::Protocol)?;
        let name = self.expect_type_name()?;
        let generics = self.try_parse_generic_params()?;
        let open = self.current().clone();
        self.expect(TokenType::LBrace)?;
        self.skip_newlines();
        let mut methods: Vec<ProtocolMethod> = Vec::new();
        while !self.check(TokenType::RBrace) {
            methods.push(self.parse_protocol_method()?);
            self.skip_newlines();
        }
        self.expect_closing(TokenType::RBrace, open.line, open.col, "protocol body")?;
        Ok(Decl::Protocol { name, generics, methods, span: Some(span) })
    }

    fn parse_protocol_method(&mut self) -> Result<ProtocolMethod, String> {
        let mut effect = false;
        if self.check(TokenType::Effect) { self.advance(); effect = true; }
        self.expect(TokenType::Fn)?;
        let name = self.expect_any_fn_name()?;
        let _generics = self.try_parse_generic_params()?;
        let open_tm = self.current().clone();
        self.expect(TokenType::LParen)?;
        let params = self.parse_param_list()?;
        self.expect_closing(TokenType::RParen, open_tm.line, open_tm.col, "protocol method parameters")?;
        // The SAME return-type parse as a free fn (#1569): a protocol method
        // is a fn declaration, so `-> R!` / `-> R!E` carry the fallibility
        // marker exactly as they do outside a protocol (the checker already
        // accepts a declaration/impl spelling mismatch, so only the parse was
        // missing).
        let return_type = self.parse_fn_return_type()?;
        Ok(ProtocolMethod { name, params, return_type, effect })
    }

    fn parse_test_where_def(&mut self) -> Result<Decl, String> {
        use crate::ast::TestWhereScope;
        let span = self.current_span();
        let scope = if self.check(TokenType::Local) { self.advance(); TestWhereScope::Local }
            else { self.advance(); TestWhereScope::Module }; // Mod
        self.expect(TokenType::Test)?;
        // consume contextual 'where'
        if self.current().token_type == TokenType::Ident && self.current().value == "where" {
            self.advance();
        }
        self.expect(TokenType::LBrace)?;
        let mut clauses = Vec::new();
        self.skip_newlines();
        while self.current().token_type != TokenType::RBrace && self.current().token_type != TokenType::EOF {
            let clause = self.parse_test_where_binding()?;
            clauses.push(clause);
            while self.current().token_type == TokenType::Semicolon
                || self.current().token_type == TokenType::Comma
                || self.current().token_type == TokenType::Newline
            { self.advance(); }
        }
        self.expect(TokenType::RBrace)?;
        Ok(Decl::TestWhereDef { scope, clauses, span: Some(span) })
    }

    fn parse_test_decl(&mut self) -> Result<Decl, String> {
        let span = self.current_span();
        self.expect(TokenType::Test)?;
        let name = self.current().value.clone();
        self.expect(TokenType::String)?;
        let where_clauses = self.parse_test_where_clauses()?;
        let body = self.parse_brace_expr()?;
        Ok(Decl::Test { name, body, where_clauses, span: Some(span) })
    }

    fn parse_test_where_clauses(&mut self) -> Result<Vec<crate::ast::TestWhere>, String> {
        let mut clauses = Vec::new();
        loop {
            self.skip_newlines();
            if self.current().token_type == TokenType::Ident && self.current().value == "where" {
                self.advance(); // consume 'where'
                self.skip_newlines();
                // Table syntax: where [ "case" [...], "case" [...] ]
                if self.current().token_type == TokenType::LBracket {
                    self.advance();
                    self.skip_newlines();
                    while self.current().token_type != TokenType::RBracket && self.current().token_type != TokenType::EOF {
                        let case = self.parse_test_where_case()?;
                        clauses.push(case);
                        self.skip_newlines();
                        if self.current().token_type == TokenType::Comma { self.advance(); }
                        self.skip_newlines();
                    }
                    self.expect(TokenType::RBracket)?;
                } else {
                    let clause = self.parse_single_test_where()?;
                    clauses.push(clause);
                }
            } else {
                break;
            }
        }
        Ok(clauses)
    }

    fn parse_single_test_where(&mut self) -> Result<crate::ast::TestWhere, String> {
        // Table-driven [...] is handled in parse_test_where_clauses directly
        // where "case name" [...] — standalone case (outside table)
        if self.current().token_type == TokenType::String {
            let next_tt = self.peek_at(1).map(|t| t.token_type);
            if matches!(next_tt, Some(TokenType::LBracket)) {
                return self.parse_test_where_case();
            }
        }
        self.parse_test_where_binding()
    }

    fn parse_test_where_case(&mut self) -> Result<crate::ast::TestWhere, String> {
        use crate::ast::TestWhere;
        let case_name = self.current().value.clone();
        self.expect(TokenType::String)?;
        self.expect(TokenType::LBracket)?;
        let mut bindings = Vec::new();
        self.skip_newlines();
        while self.current().token_type != TokenType::RBracket && self.current().token_type != TokenType::EOF {
            let binding = self.parse_test_where_binding()?;
            bindings.push(binding);
            while self.current().token_type == TokenType::Comma || self.current().token_type == TokenType::Newline {
                self.advance();
            }
        }
        self.expect(TokenType::RBracket)?;
        Ok(TestWhere::Case { name: case_name, bindings })
    }

    fn parse_test_where_binding(&mut self) -> Result<crate::ast::TestWhere, String> {
        use crate::ast::TestWhere;
        use almide_base::intern::sym;
        // Collect path segments: name or name.name.name
        let first = self.expect_ident()?;
        let mut path = vec![sym(&first)];
        while self.current().token_type == TokenType::Dot {
            self.advance();
            let seg = self.expect_ident()?;
            path.push(sym(&seg));
        }
        // Call response: path(args) => expr
        if self.current().token_type == TokenType::LParen {
            self.advance();
            let mut params = Vec::new();
            while self.current().token_type != TokenType::RParen && self.current().token_type != TokenType::EOF {
                let pat = self.parse_pattern()?;
                params.push(pat);
                if self.current().token_type == TokenType::Comma { self.advance(); }
            }
            self.expect(TokenType::RParen)?;
            self.expect(TokenType::FatArrow)?;
            let response = self.parse_expr()?;
            return Ok(TestWhere::CallResponse { target: path, params, response });
        }
        // Value binding or override: path = expr
        self.expect(TokenType::Eq)?;
        let value = self.parse_expr()?;
        if path.len() == 1 {
            Ok(TestWhere::Bind { name: path[0], value })
        } else {
            Ok(TestWhere::Override { path, value })
        }
    }

    pub(super) fn parse_visibility(&mut self) -> Visibility {
        if self.check(TokenType::Local) { self.advance(); Visibility::Local }
        else if self.check(TokenType::Mod) { self.advance(); Visibility::Mod }
        else { Visibility::Public }
    }

    pub(crate) fn parse_param_list(&mut self) -> Result<Vec<Param>, String> {
        let mut params = Vec::new();
        if self.check(TokenType::RParen) { return Ok(params); }

        self.take_self_param(&mut params);

        let mut has_default = false;
        while !self.check(TokenType::RParen) {
            self.skip_newlines();
            if self.check(TokenType::RParen) { break; }
            params.push(self.parse_one_param(&mut has_default)?);
            if self.check(TokenType::Comma) {
                self.advance();
                self.skip_newlines();
            } else { break; }
        }
        self.skip_newlines();
        Ok(params)
    }

    /// The implicit `self` receiver, if the list opens with one. It carries the
    /// `Self` type and no attributes; a following comma is consumed too.
    ///
    /// `mut self` is the same receiver with the mutable-borrow mode (#1589):
    /// exactly the param `mut self: Self` spells, so the shorthand parses
    /// everywhere the typed form does. A `mut self:` with an explicit type is
    /// left to the ordinary param parse.
    fn take_self_param(&mut self, params: &mut Vec<Param>) {
        let is_mut = self.check(TokenType::Mut)
            && self.peek_at(1).is_some_and(|t| t.value == "self")
            && !self.peek_at(2).is_some_and(|t| t.token_type == TokenType::Colon);
        if !is_mut && !self.check_ident("self") {
            return;
        }
        if is_mut {
            self.advance();
        }
        params.push(Param {
            name: sym("self"),
            ty: TypeExpr::Simple { name: sym("Self") },
            default: None,
            attrs: Vec::new(),
            is_mut,
        });
        self.advance();
        if self.check(TokenType::Comma) {
            self.advance();
        }
    }

    /// One `[@attr…] [mut] name: Ty [= default]`.
    ///
    /// `has_default` latches once a default is seen: every later parameter must
    /// carry one too, so a call site can always omit a suffix of the list.
    fn parse_one_param(&mut self, has_default: &mut bool) -> Result<Param, String> {
        // Param-level attributes (e.g. @builtin(vertex_index), @location(0)).
        let mut attrs = Vec::new();
        while self.check(TokenType::At) {
            attrs.push(self.parse_attribute()?);
            self.skip_newlines();
        }
        let is_mut = self.check(TokenType::Mut);
        if is_mut {
            self.advance();
        }
        let name = self.expect_any_param_name()?;
        self.expect(TokenType::Colon)?;
        let ty = self.parse_type_expr()?;
        if self.check(TokenType::Eq) {
            self.advance();
            *has_default = true;
            let default = Some(Box::new(self.parse_expr()?));
            return Ok(Param { name, ty, default, attrs, is_mut });
        }
        if *has_default {
            return Err(format!(
                "parameter '{}' must have a default value (all parameters after the first default must also have defaults)",
                name
            ));
        }
        Ok(Param { name, ty, default: None, attrs, is_mut })
    }
}
