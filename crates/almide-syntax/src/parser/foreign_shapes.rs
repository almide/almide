use crate::lexer::{Token, TokenType as T};
use super::Parser;

pub(crate) struct ForeignShape {
    pub message: &'static str,
    pub hint: String,
}

pub(crate) fn shape(message: &'static str, hint: impl Into<String>) -> Option<ForeignShape> {
    Some(ForeignShape { message, hint: hint.into() })
}

impl Parser {
    pub(super) fn back(&self, n: usize) -> Option<&Token> {
        self.pos.checked_sub(n).and_then(|i| self.tokens.get(i))
    }

    pub(super) fn back_is(&self, n: usize, kind: T) -> bool {
        self.back(n).is_some_and(|t| t.token_type == kind)
    }

    pub(super) fn starts_statement(&self, at: usize) -> bool {
        at == 0
            || matches!(
                self.tokens[at - 1].token_type,
                T::Newline | T::Semicolon | T::LBrace | T::Comment | T::Then | T::Else | T::FatArrow
            )
    }

    fn written_back_to_statement_start(&self, last: usize) -> Option<String> {
        let mut at = last;
        while !self.starts_statement(at) {
            at -= 1;
        }
        let tokens = &self.tokens[at..=last];
        let place = tokens.first()?.token_type == T::Ident
            && tokens.iter().all(|t| {
                matches!(t.token_type, T::Ident | T::TypeName | T::Dot | T::LBracket | T::RBracket | T::Int)
            });
        place.then(|| tokens.iter().map(|t| t.value.as_str()).collect())
    }

    pub(crate) fn foreign_assignment(&self) -> Option<ForeignShape> {
        let op = self.back(1)?;
        let eq = self.current();
        let joined = op.line == eq.line && op.end_col == eq.col;
        let operator = match op.token_type {
            T::Plus | T::Minus | T::Star | T::Slash | T::Percent | T::QuestionQuestion if joined => op.value.as_str(),
            T::RParen => return self.tuple_target(),
            T::Int if self.back_is(2, T::Dot) => {
                return shape(
                    "an element of a tuple cannot be assigned",
                    "A tuple has no slot to write. Build a new one: `t = (value, t.1)` — or use a record, whose fields can be assigned: `r.x = value`.",
                );
            }
            _ => return None,
        };
        let target = self.pos.checked_sub(2).and_then(|last| self.written_back_to_statement_start(last));
        let name = target.as_deref().unwrap_or("x");
        if op.token_type == T::QuestionQuestion {
            return shape(
                "Almide has no `??=`",
                format!("Give the fallback where the value is read: `let value = {name} ?? fallback`. To store it back: `{name} = some({name} ?? fallback)`."),
            );
        }
        shape(
            "Almide has no compound assignment",
            format!("Write the target on both sides: `{name} = {name} {operator} ...`."),
        )
    }

    fn tuple_target(&self) -> Option<ForeignShape> {
        let mut depth = 0usize;
        let mut at = self.pos;
        while at > 0 {
            at -= 1;
            match self.tokens[at].token_type {
                T::RParen => depth += 1,
                T::LParen => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                _ => {}
            }
        }
        if depth != 0 || !self.starts_statement(at) {
            return None;
        }
        shape(
            "a tuple is not an assignment target",
            "Bind the new values, then assign each name: `let (x, y) = (b, a)`, then `a = x` and `b = y`. A `let` or `var` can take a tuple apart; an assignment cannot.",
        )
    }

    pub(crate) fn foreign_value(&self) -> Option<ForeignShape> {
        match self.current().token_type {
            T::DotDotDot if self.back_is(1, T::LBracket) || self.back_is(1, T::Comma) => shape(
                "a list literal has no spread",
                "Join lists with `+`: `[0] + xs + [9]`. `...` spreads a record only: `{ ...base, field: value }`.",
            ),
            T::Comma | T::RBrace if self.in_field_shorthand() => {
                let field = self.back(1).map_or("x", |t| t.value.as_str());
                shape(
                    "a record field is written `name: value`",
                    format!("Almide has no field shorthand. Write `{field}: {field}`."),
                )
            }
            _ => self.foreign_operand(),
        }
    }

    fn in_field_shorthand(&self) -> bool {
        if !self.back_is(1, T::Ident) || !(self.back_is(2, T::LBrace) || self.back_is(2, T::Comma)) {
            return false;
        }
        let mut depth = 0usize;
        for at in (0..self.pos).rev() {
            match self.tokens[at].token_type {
                T::RBrace | T::RParen | T::RBracket => depth += 1,
                T::LParen | T::LBracket if depth == 0 => return false,
                T::LBrace if depth == 0 => return at > 0 && self.tokens[at - 1].token_type == T::TypeName,
                T::LBrace | T::LParen | T::LBracket => depth -= 1,
                _ => {}
            }
        }
        false
    }

    pub(crate) fn foreign_binding(&self) -> Option<ForeignShape> {
        let after_let = self.back_is(1, T::Let) || self.back_is(1, T::Var);
        match self.current().token_type {
            T::Some | T::Ok if after_let && self.peek_at(1).is_some_and(|t| t.token_type == T::LParen) => {
                let name = self.peek_at(2).filter(|t| t.token_type == T::Ident).map_or("x", |t| t.value.as_str());
                let form = if self.back_is(2, T::If) {
                    format!("if let {name} = value {{ ... }} else {{ ... }}")
                } else if self.back_is(2, T::Guard) {
                    format!("guard let {name} = value else ...")
                } else {
                    return None;
                };
                shape(
                    "`let` here takes the payload's name, not a pattern",
                    format!("It unwraps the value itself. Write the name alone: `{form}`."),
                )
            }
            T::TypeName => self.foreign_case_binding(),
            T::LBrace if self.back_is(1, T::LParen) || (self.back_is(1, T::Comma) && !self.back_is(2, T::RBrace)) => shape(
                "a lambda parameter is a name or a tuple, not a record pattern",
                "Name it and read its fields: `(item) => item.x ...`.",
            ),
            T::LBracket if after_let => shape(
                "a `let` cannot take a list apart",
                "A list may have another length. Say what happens then: `match xs { [a, b] => ..., _ => ... }`.",
            ),
            T::LBrace if self.back_is(1, T::For) => shape(
                "a `for` takes a name or a tuple, not a record pattern",
                "Name the element and take it apart in the body: `for item in items { let { a, b } = item ... }`.",
            ),
            T::Colon if self.back_is(1, T::Ident) && (self.back_is(2, T::LBrace) || self.back_is(2, T::Comma)) => {
                let field = self.back(1).map_or("x", |t| t.value.as_str());
                shape(
                    "a record pattern here takes field names only",
                    format!("It cannot rename a field or go into it. Read the field instead: `let name = record.{field}`."),
                )
            }
            _ => None,
        }
    }
}
