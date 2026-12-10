use crate::lexer::TokenType;
use crate::ast::*;
use crate::intern::{Sym, sym};
use super::Parser;

/// Builtin type spellings from C / Rust / Python / TS and the Almide type
/// each means: a syntax table read by the parser's recovery, not a property
/// of any stdlib function.
const FOREIGN_BUILTIN_TYPES: &[(&str, &str)] = &[
    ("int", "Int"), ("integer", "Int"), ("long", "Int"), ("i64", "Int"),
    ("isize", "Int"), ("usize", "Int"), ("number", "Int"),
    ("i8", "Int8"), ("i16", "Int16"), ("i32", "Int32"),
    ("u8", "UInt8"), ("u16", "UInt16"), ("u32", "UInt32"), ("u64", "UInt64"),
    ("float", "Float"), ("double", "Float"), ("f64", "Float"), ("f32", "Float32"),
    ("string", "String"), ("str", "String"),
    ("bool", "Bool"), ("boolean", "Bool"),
    ("void", "Unit"), ("unit", "Unit"),
];
impl Parser {
    pub(crate) fn parse_type_expr(&mut self) -> Result<TypeExpr, String> {
        self.enter_depth()?;
        let result = self.parse_type_expr_inner();
        self.exit_depth();
        if result.is_ok()
            && let Some(error) = self.reject_retired_range(
                "a type", "Range types do not exist. Use an element type such as `List[Int]`; construct ranges in expressions with `start..<end` or `start...end`.")
        {
            return Err(error);
        }
        result
    }
    fn parse_type_expr_inner(&mut self) -> Result<TypeExpr, String> {
        // Compile-time literal value in type position (e.g., Array[Float, 128])
        if self.check(TokenType::Int) {
            let value = self.current().value.parse::<i64>().unwrap_or(0);
            self.advance();
            return Ok(TypeExpr::ConstLit { value });
        }
        // `effect (A) -> B` / `effect fn(A) -> B` (#1055): an EFFECT-typed fn
        // slot. The prefix wraps whichever fn-type spelling follows; a lambda
        // checked against it gets effect-fn body ergonomics.
        if self.check(TokenType::Effect) {
            self.advance();
            let inner = self.nested(|p| p.parse_type_expr_inner())?;
            return match inner {
                TypeExpr::Fn { params, ret, .. } => {
                    Ok(TypeExpr::Fn { params, ret, is_effect: true })
                }
                other => Err(format!(
                    "`effect` in type position must prefix a fn type — \
                     `effect (A) -> B` or `effect fn(A) -> B` — got {other:?}"
                )),
            };
        }
        if self.check(TokenType::Pipe) { return self.parse_variant_type(); }
        if self.check(TokenType::LBrace) { return self.parse_record_type(); }
        if self.check(TokenType::Fn) { return self.parse_fn_type(); }
        // `Fn(...)  -> ...` — "Fn" lexes as TokenType::TypeName (uppercase-first
        // identifier), not the `fn` keyword, so it never hit the check above.
        if self.check(TokenType::TypeName) && self.current().value == "Fn"
            && self.peek_at(1).map(|t| t.token_type == TokenType::LParen).unwrap_or(false)
        {
            self.advance(); // consume "Fn"
            return self.parse_fn_type_body();
        }
        if self.check(TokenType::LParen) { return self.parse_tuple_type(); }
        // Module-qualified type: one or more lowercase segments ending in the
        // type name — `binary.Instr`, or the package-submodule form
        // `snaidhm.ttf.CubicBez` the drop/repr generators render for
        // cross-package types (#881).
        if self.check(TokenType::Ident) && self.peek_dot_type_name() {
            let mut path = self.advance_and_get_sym().to_string();
            self.advance(); // skip '.'
            while self.check(TokenType::Ident) && self.peek_at(1).is_some_and(|t| t.token_type == TokenType::Dot) {
                path.push('.');
                path.push_str(&self.advance_and_get_sym());
                self.advance(); // skip '.' (guaranteed by peek_dot_type_name)
            }
            let type_name = self.expect_type_name()?;
            let qualified = sym(&format!("{}.{}", path, type_name));
            return self.parse_type_name_suffix(qualified);
        }
        let name = match self.respell_foreign_builtin_type() {
            Some(name) => name,
            None => self.expect_type_name()?,
        };
        self.parse_type_name_suffix(name)
    }

    /// A builtin type spelled the C / Rust / Python / TS way (`int`, `i64`,
    /// `string`, `bool`, `f64`, `u8`, …): one error naming the Almide type,
    /// which the position then reads as — before, the param's or binding's
    /// type error dropped the declaration and failed every use of it.
    fn respell_foreign_builtin_type(&mut self) -> Option<Sym> {
        let tok = self.current();
        if tok.token_type != TokenType::Ident { return None; }
        let almide = FOREIGN_BUILTIN_TYPES.iter().find(|(foreign, _)| *foreign == tok.value)?.1;
        let diag = self.diag_error(
            format!("'{}' is not an Almide type: use '{almide}'", tok.value),
            "Almide type names start with an uppercase letter: Int, Float, String, Bool, Unit, Int32, UInt8, ….",
            "type",
        ).with_try(format!("x: {almide}"));
        self.errors.push(diag);
        self.advance();
        Some(sym(almide))
    }

    /// ADR-0009 D1 (#1108 Phase 2b): a fn TYPE's return may carry the
    /// fallibility marker — `(A) -> B!` ≡ `(A) -> Result[B, String]`. Same
    /// pseudo-generic carrier as the declaration-position marker; `?` binds
    /// first (`-> B?!` = Result[Option[B], String]), matching the decl rule.
    ///
    /// ADR-0012 D2 (#1193): the marker may carry a TYPED error — `-> B!E` ≡
    /// `Result[B, E]`, spelled as the 2-arg pseudo-generic. Bare `!` stays
    /// the 1-arg form (the resolver's `!String` default), so every existing
    /// spelling keeps its meaning. Same-line only, one token of lookahead.
    fn wrap_fallible_ret_suffix(&mut self, ret: TypeExpr) -> Result<TypeExpr, String> {
        if self.check(TokenType::Bang) && !self.newline_before_current() {
            self.advance();
            if self.marker_error_follows() {
                let e = self.parse_marker_error_type()?;
                return Ok(TypeExpr::Generic { name: sym("!"), args: vec![ret, e] });
            }
            Ok(TypeExpr::Generic { name: sym("!"), args: vec![ret] })
        } else {
            Ok(ret)
        }
    }

    /// Whether a `T!E` typed-error atom starts at the CURRENT token (just
    /// past the consumed `!`): a type name, or a module-qualified one, on
    /// the SAME line. Everything that legally followed a bare `!` before
    /// ADR-0012 (`=`, `{`, `,`, `)`, newline) fails this test, which is what
    /// keeps the grammar unambiguous with one token of lookahead.
    pub(crate) fn marker_error_follows(&self) -> bool {
        !self.newline_before_current()
            && (self.check(TokenType::TypeName)
                || (self.check(TokenType::Ident) && self.peek_dot_type_name()))
    }

    /// ADR-0012 D2 (#1193): the E of a `-> T!E` marker — a (possibly
    /// module-qualified) NAMED type with optional generic args, nothing
    /// else. Deliberately narrower than [`Self::parse_type_expr`]: no `?`/`!`
    /// suffix on E (the ADR's grammar rule), no inline variants, no
    /// fn/tuple/record forms — an error domain is a named type.
    pub(crate) fn parse_marker_error_type(&mut self) -> Result<TypeExpr, String> {
        let name = if self.check(TokenType::Ident) && self.peek_dot_type_name() {
            let mut path = self.advance_and_get_sym().to_string();
            self.advance(); // skip '.' (guaranteed by peek_dot_type_name)
            while self.check(TokenType::Ident) && self.peek_at(1).is_some_and(|t| t.token_type == TokenType::Dot) {
                path.push('.');
                path.push_str(&self.advance_and_get_sym());
                self.advance(); // skip '.' (guaranteed by peek_dot_type_name)
            }
            let type_name = self.expect_type_name()?;
            sym(&format!("{}.{}", path, type_name))
        } else {
            self.expect_type_name()?
        };
        if self.check(TokenType::LBracket) {
            let args = self.parse_type_args()?;
            return Ok(TypeExpr::Generic { name, args });
        }
        Ok(TypeExpr::Simple { name })
    }

    /// ADR-0010: `T?` marks Option — `?` binds to the just-parsed type ATOM
    /// (a named type or a parenthesized/tuple type) and never crosses `->`,
    /// so `(A) -> B?` is a fn returning Option[B] and an optional fn value
    /// spells `((A) -> B)?`. Carried as the pseudo-generic `?` so the
    /// formatter prints the surface spelling back; the resolver maps it to
    /// Option[T]. Nested Option spells `(T?)?` — `T??` lexes as the `??`
    /// operator token, so a single suffix check is exactly right.
    fn wrap_option_suffix(&mut self, ty: TypeExpr) -> TypeExpr {
        if self.check(TokenType::Question) && !self.newline_before_current() {
            self.advance();
            TypeExpr::Generic { name: sym("?"), args: vec![ty] }
        } else {
            ty
        }
    }

    /// Parse suffix after a type name (generic args, tuple constructor, inline variant).
    fn parse_type_name_suffix(&mut self, name: Sym) -> Result<TypeExpr, String> {
        if self.check(TokenType::LBracket) {
            let args = self.parse_type_args()?;
            self.skip_newlines_if_followed_by(TokenType::Pipe);
            if self.check(TokenType::Pipe) {
                return self.try_parse_inline_variant(name, Vec::new());
            }
            return Ok(self.wrap_option_suffix(TypeExpr::Generic { name, args }));
        }
        if self.check(TokenType::LParen) {
            self.advance();
            let mut fields = Vec::new();
            if !self.check(TokenType::RParen) {
                fields.push(self.parse_type_expr()?);
                while self.check(TokenType::Comma) {
                    self.advance();
                    fields.push(self.parse_type_expr()?);
                }
            }
            self.expect(TokenType::RParen)?;
            self.skip_newlines_if_followed_by(TokenType::Pipe);
            return self.try_parse_inline_variant(name, fields);
        }
        self.skip_newlines_if_followed_by(TokenType::Pipe);
        if self.check(TokenType::Pipe) {
            return self.try_parse_inline_variant(name, Vec::new());
        }
        Ok(self.wrap_option_suffix(TypeExpr::Simple { name }))
    }
    fn parse_tuple_type(&mut self) -> Result<TypeExpr, String> {
        self.expect(TokenType::LParen)?;
        if self.check(TokenType::RParen) {
            self.advance();
            // () -> T is a function type with no params
            if self.check(TokenType::Arrow) {
                self.advance();
                let ret = self.parse_type_expr()?;
                let ret = self.wrap_fallible_ret_suffix(ret)?;
                return Ok(TypeExpr::Fn { params: vec![], ret: Box::new(ret), is_effect: false });
            }
            return Ok(TypeExpr::Simple { name: sym("Unit") });
        }
        let first = self.parse_type_expr()?;
        if self.check(TokenType::RParen) {
            self.advance();
            // (T) -> U is a function type with one param
            if self.check(TokenType::Arrow) {
                self.advance();
                let ret = self.parse_type_expr()?;
                let ret = self.wrap_fallible_ret_suffix(ret)?;
                return Ok(TypeExpr::Fn { params: vec![first], ret: Box::new(ret), is_effect: false });
            }
            // ADR-0010: a parenthesized type is an atom, so `?` may follow —
            // this is how the whole-fn and nested spellings parse:
            // `((A) -> B)?`, `(Int?)?`.
            return Ok(self.wrap_option_suffix(first));
        }
        let mut elements = vec![first];
        while self.check(TokenType::Comma) {
            self.advance();
            elements.push(self.parse_type_expr()?);
        }
        self.expect(TokenType::RParen)?;
        // (T, U) -> V is a function type with multiple params
        if self.check(TokenType::Arrow) {
            self.advance();
            let ret = self.parse_type_expr()?;
            let ret = self.wrap_fallible_ret_suffix(ret)?;
            return Ok(TypeExpr::Fn { params: elements, ret: Box::new(ret), is_effect: false });
        }
        // ADR-0010: a tuple is a parenthesized atom — `(String, Int)?`.
        Ok(self.wrap_option_suffix(TypeExpr::Tuple { elements }))
    }
    fn parse_variant_type(&mut self) -> Result<TypeExpr, String> {
        let mut cases = Vec::new();
        while self.check(TokenType::Pipe) {
            self.advance();
            self.skip_newlines();
            let case_name = self.expect_type_name()?;
            if self.check(TokenType::LParen) {
                self.advance();
                let mut fields = Vec::new();
                if !self.check(TokenType::RParen) {
                    fields.push(self.parse_type_expr()?);
                    while self.check(TokenType::Comma) {
                        self.advance();
                        fields.push(self.parse_type_expr()?);
                    }
                }
                self.expect(TokenType::RParen)?;
                cases.push(VariantCase::Tuple { name: case_name, fields });
            } else if self.check(TokenType::LBrace) {
                self.advance();
                let fields = self.parse_field_type_list()?;
                self.expect(TokenType::RBrace)?;
                cases.push(VariantCase::Record { name: case_name, fields });
            } else {
                cases.push(VariantCase::Unit { name: case_name });
            }
            // Conditional, not a bare `skip_newlines()`: after the LAST case the
            // next lines belong to the next declaration, and a bare skip eats the
            // `Comment` tokens (`skip_newlines` discards them) so `parse()`'s
            // `skip_newlines_collect_comments` finds nothing and the comment is
            // gone from `comment_map` — the formatter then cannot print what the
            // parser never recorded. `almide fmt` therefore DELETED any comment
            // following a leading-`|` variant declaration, and was non-idempotent
            // for the leading-`|`-less spelling (pass 1 inserts the `|`, pass 2
            // takes this path and eats the comment). Restoring on a non-`|`
            // lookahead leaves those tokens for the caller.
            self.skip_newlines_if_followed_by(TokenType::Pipe);
        }
        Ok(TypeExpr::Variant { cases, comments: Vec::new(), multiline: false })
    }
    fn try_parse_inline_variant(&mut self, first_name: Sym, first_args: Vec<TypeExpr>) -> Result<TypeExpr, String> {
        let mut cases = Vec::new();
        let mut all_simple = first_args.is_empty();
        if !first_args.is_empty() {
            cases.push(VariantCase::Tuple { name: first_name.clone(), fields: first_args });
        } else {
            cases.push(VariantCase::Unit { name: first_name.clone() });
        }
        let mut simple_names = vec![first_name];
        self.skip_newlines_if_followed_by(TokenType::Pipe);
        while self.check(TokenType::Pipe) {
            self.advance();
            self.skip_newlines();
            let case_name = self.expect_type_name()?;
            if self.check(TokenType::LParen) {
                all_simple = false;
                self.advance();
                let mut fields = Vec::new();
                if !self.check(TokenType::RParen) {
                    fields.push(self.parse_type_expr()?);
                    while self.check(TokenType::Comma) {
                        self.advance();
                        fields.push(self.parse_type_expr()?);
                    }
                }
                self.expect(TokenType::RParen)?;
                cases.push(VariantCase::Tuple { name: case_name, fields });
            } else if self.check(TokenType::LBrace) {
                all_simple = false;
                self.advance();
                let fields = self.parse_field_type_list()?;
                self.expect(TokenType::RBrace)?;
                cases.push(VariantCase::Record { name: case_name, fields });
            } else {
                cases.push(VariantCase::Unit { name: case_name.clone() });
                simple_names.push(case_name);
            }
            // Same restore-on-miss rule as `parse_variant_type` — this is the
            // leading-`|`-less spelling, and its trailing lines belong to the
            // next declaration once no `|` continues the type.
            self.skip_newlines_if_followed_by(TokenType::Pipe);
        }
        if all_simple {
            let members = simple_names.into_iter()
                .map(|n| TypeExpr::Simple { name: n })
                .collect();
            Ok(TypeExpr::Union { members })
        } else {
            Ok(TypeExpr::Variant { cases, comments: Vec::new(), multiline: false })
        }
    }
    fn parse_record_type(&mut self) -> Result<TypeExpr, String> {
        self.expect(TokenType::LBrace)?;
        // A comment inside a record body belongs to the field below it, so it
        // is collected rather than skipped (#1090).
        let mut pending = self.skip_newlines_take_comments();
        let mut fields = Vec::new();
        let mut open = false;
        while !self.check(TokenType::RBrace) {
            pending.extend(self.skip_newlines_take_comments());
            if self.check(TokenType::DotDot) {
                self.advance();
                open = true;
                self.skip_newlines();
                break;
            }
            // Collect field-level attributes (e.g. @builtin(position), @location(0))
            let mut attrs = Vec::new();
            while self.check(TokenType::At) {
                attrs.push(self.parse_attribute()?);
                pending.extend(self.skip_newlines_take_comments());
            }
            let field_name = self.expect_any_name()?;
            let alias = self.parse_field_alias()?;
            self.expect(TokenType::Colon)?;
            let field_type = self.parse_type_expr()?;
            let default = if self.check(TokenType::Eq) {
                self.advance();
                Some(self.parse_expr()?)
            } else {
                None
            };
            let comments = std::mem::take(&mut pending);
            let mut field = FieldType { name: field_name, ty: field_type, default, alias, attrs, comments, trailing_comments: Vec::new() };
            self.take_field_gap_comments(&mut field, &mut pending);
            if self.check(TokenType::Comma) { self.advance(); self.take_field_gap_comments(&mut field, &mut pending); }
            fields.push(field);
        }
        self.expect(TokenType::RBrace)?;
        if open { Ok(TypeExpr::OpenRecord { fields }) }
        else { Ok(TypeExpr::Record { fields }) }
    }
    pub(crate) fn parse_field_type_list(&mut self) -> Result<Vec<FieldType>, String> {
        let mut fields = Vec::new();
        let mut pending: Vec<String> = Vec::new();
        while !self.check(TokenType::RBrace) {
            pending.extend(self.skip_newlines_take_comments());
            let mut attrs = Vec::new();
            while self.check(TokenType::At) {
                attrs.push(self.parse_attribute()?);
                pending.extend(self.skip_newlines_take_comments());
            }
            let field_name = self.expect_any_name()?;
            let alias = self.parse_field_alias()?;
            self.expect(TokenType::Colon)?;
            let field_type = self.parse_type_expr()?;
            let default = if self.check(TokenType::Eq) {
                self.advance();
                Some(self.parse_expr()?)
            } else {
                None
            };
            let comments = std::mem::take(&mut pending);
            let mut field = FieldType { name: field_name, ty: field_type, default, alias, attrs, comments, trailing_comments: Vec::new() };
            self.take_field_gap_comments(&mut field, &mut pending);
            if self.check(TokenType::Comma) { self.advance(); self.take_field_gap_comments(&mut field, &mut pending); }
            fields.push(field);
        }
        Ok(fields)
    }
    /// The newline/comment run after a record field (before or after its
    /// comma): a comment ending the field's own line stays with that field as
    /// TRAILING; an own-line one introduces the next field (#3393 — binding
    /// it forward made fmt print `rooms: T, // why` above the next field).
    fn take_field_gap_comments(&mut self, field: &mut FieldType, pending: &mut Vec<String>) {
        for c in self.walk_newline_run() {
            if c.own_line { pending.push(c.text) } else { field.trailing_comments.push(c.text) }
        }
    }
    /// Parse optional `as "alias"` after field name.
    fn parse_field_alias(&mut self) -> Result<Option<Sym>, String> {
        if self.check_ident("as") {
            self.advance();
            if self.check(TokenType::String) {
                let alias = self.advance_and_get_sym();
                Ok(Some(alias))
            } else {
                let tok = self.current();
                Err(format!("expected string literal after 'as' at line {}:{}", tok.line, tok.col))
            }
        } else {
            Ok(None)
        }
    }
    fn parse_fn_type(&mut self) -> Result<TypeExpr, String> {
        self.expect(TokenType::Fn)?;
        self.parse_fn_type_body()
    }

    /// `(" Params ")" "->" TypeExpr` — shared by the `fn` keyword and the
    /// `Fn` TypeName spellings; the caller has already consumed the head token.
    fn parse_fn_type_body(&mut self) -> Result<TypeExpr, String> {
        self.expect(TokenType::LParen)?;
        let mut params = Vec::new();
        if !self.check(TokenType::RParen) {
            params.push(self.parse_type_expr()?);
            while self.check(TokenType::Comma) {
                self.advance();
                params.push(self.parse_type_expr()?);
            }
        }
        self.expect(TokenType::RParen)?;
        self.expect(TokenType::Arrow)?;
        let ret = self.parse_type_expr()?;
        let ret = self.wrap_fallible_ret_suffix(ret)?;
        Ok(TypeExpr::Fn { params, ret: Box::new(ret), is_effect: false })
    }
    pub(crate) fn parse_type_args(&mut self) -> Result<Vec<TypeExpr>, String> {
        self.expect(TokenType::LBracket)?;
        let mut args = Vec::new();
        if !self.check(TokenType::RBracket) {
            args.push(self.parse_type_expr()?);
            while self.check(TokenType::Comma) {
                self.advance();
                args.push(self.parse_type_expr()?);
            }
        }
        self.expect(TokenType::RBracket)?;
        Ok(args)
    }
    pub(crate) fn try_parse_generic_params(&mut self) -> Result<Option<Vec<GenericParam>>, String> {
        if !self.check(TokenType::LBracket) { return Ok(None); }
        self.advance();
        let mut params = Vec::new();
        if !self.check(TokenType::RBracket) {
            params.push(self.parse_generic_param()?);
            while self.check(TokenType::Comma) {
                self.advance();
                params.push(self.parse_generic_param()?);
            }
        }
        self.expect(TokenType::RBracket)?;
        Ok(Some(params))
    }
    fn parse_generic_param(&mut self) -> Result<GenericParam, String> {
        let name = self.expect_type_name()?;
        let mut bounds = Vec::new();
        let mut refs = Vec::new();
        let mut spans = Vec::new();
        let mut structural_bound = None;
        if self.check(TokenType::Colon) {
            self.advance();
            if self.check(TokenType::LBrace) {
                structural_bound = Some(self.parse_record_type()?);
            } else {
                let (b, r, sp) = self.parse_protocol_ref()?;
                bounds.push(b); refs.push(r); spans.push(sp);
                while self.check(TokenType::Plus) {
                    self.advance();
                    let (b, r, sp) = self.parse_protocol_ref()?;
                    bounds.push(b); refs.push(r); spans.push(sp);
                }
            }
        }
        Ok(GenericParam {
            name,
            bounds: if bounds.is_empty() { None } else { Some(bounds) },
            bound_refs: protocol_refs_if_any(refs),
            bound_spans: spans,
            structural_bound,
        })
    }

    /// A protocol reference in a bound or a conformance list (#1589):
    /// `[module.]*Name[TypeArgs]?`. Returns the bare name (what every
    /// name-keyed consumer reads) and the qualifier + arguments beside it.
    /// The qualifier takes the same shape a module-qualified TYPE does —
    /// lowercase segments, then the capitalized name.
    pub(crate) fn parse_protocol_ref(&mut self) -> Result<(Sym, ProtocolRef, Span), String> {
        let start = self.current_span();
        let module = if self.check(TokenType::Ident) && self.peek_dot_type_name() {
            let mut path = self.advance_and_get_sym().to_string();
            self.advance(); // skip '.'
            while self.check(TokenType::Ident) && self.peek_at(1).is_some_and(|t| t.token_type == TokenType::Dot) {
                path.push('.');
                path.push_str(&self.advance_and_get_sym());
                self.advance(); // skip '.' (guaranteed by peek_dot_type_name)
            }
            Some(sym(&path))
        } else {
            None
        };
        let name = self.expect_type_name()?;
        let args = if self.check(TokenType::LBracket) { self.parse_type_args()? } else { Vec::new() };
        Ok((name, ProtocolRef { module, args }, self.span_to_prev_end(start)))
    }
}
