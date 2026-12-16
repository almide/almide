use crate::lexer::TokenType as T;
use super::foreign_shapes::{shape, ForeignShape};
use super::Parser;

impl Parser {
    fn statement_start(&self) -> usize {
        let mut at = self.pos;
        while !self.starts_statement(at) {
            at -= 1;
        }
        at
    }

    pub(crate) fn open_second_binding(&mut self, keyword: T) {
        let names_one = self.peek_at(1).is_some_and(|t| t.token_type == T::Ident)
            && self.peek_at(2).is_some_and(|t| matches!(t.token_type, T::Eq | T::Colon));
        if !self.check(T::Comma) || !names_one {
            return;
        }
        let word = if keyword == T::Var { "var" } else { "let" };
        let diag = self.diag_error(
            format!("one `{word}` binds one name"),
            format!("Write one per line: `{word} a = 1`, then `{word} b = 2`. Or take a tuple apart: `{word} (a, b) = (1, 2)`."),
            word,
        );
        self.errors.push(diag);
        let comma = &mut self.tokens[self.pos];
        comma.token_type = keyword;
        comma.value = word.to_string();
    }

    fn in_a_binding(&self) -> Option<&'static str> {
        let at = self.statement_start();
        let open = self.tokens[at..self.pos].iter().fold(0i32, |depth, t| match t.token_type {
            T::LParen | T::LBracket | T::LBrace => depth + 1,
            T::RParen | T::RBracket | T::RBrace => depth - 1,
            _ => depth,
        });
        match self.tokens[at].token_type {
            _ if open != 0 => None,
            T::Let => Some("let"),
            T::Var => Some("var"),
            _ => None,
        }
    }

    pub(crate) fn foreign_expected(&self, expected: &T) -> Option<ForeignShape> {
        match (expected, self.current().token_type) {
            (T::Eq, T::Colon) if self.back_is(1, T::RParen) || self.back_is(1, T::RBrace) => shape(
                "a pattern in a `let` takes no type",
                "Give the type to the value: `let (a, b) = (value: (Int, String))`.",
            ),
            (T::Eq, T::Newline | T::Semicolon | T::RBrace | T::EOF) => {
                let keyword = self.in_a_binding()?;
                let name = self.tokens.get(self.statement_start() + 1).map_or("x", |t| t.value.as_str());
                let message = if keyword == "let" {
                    "a `let` takes its value where it is written"
                } else {
                    "a `var` takes its value where it is written"
                };
                shape(
                    message,
                    format!("Write `{keyword} {name} = ...` with the value. `if` and `match` are values too: `{keyword} {name} = if cond then a else b`."),
                )
            }
            (T::LBrace, T::Ident) if self.current().value == "where" => shape(
                "a `for` has no `where`",
                "Skip the others in the body: `guard cond else continue`. Or filter first: `for x in list.filter(xs, (x) => cond) { ... }`.",
            ),
            (T::LBrace, T::Then) if self.unwraps_in_this_head() => shape(
                "`if let` takes braces",
                "Write `if let x = value { ... } else { ... }`. `then` belongs to a plain `if cond then a else b`.",
            ),
            (T::RParen, T::DotDotDot) => shape(
                "a parameter takes one value",
                "Almide has no variadic parameter. Take a list, and pass one: `xs: List[Int]`, then `f([1, 2])`.",
            ),
            _ => None,
        }
    }

    fn unwraps_in_this_head(&self) -> bool {
        (1..=self.pos).map_while(|n| self.back(n)).take_while(|t| t.token_type != T::Newline).any(|t| t.token_type == T::Let)
    }

    pub(crate) fn foreign_operand(&self) -> Option<ForeignShape> {
        let tok = self.current();
        let next = self.peek_at(1);
        let next_is = |kinds: &[T]| next.is_some_and(|t| kinds.contains(&t.token_type));
        let after_open = self.back_is(1, T::LParen) || self.back_is(1, T::Comma);
        match tok.token_type {
            T::Dot if next_is(&[T::TypeName]) => {
                let case = next.map_or("Case", |t| t.value.as_str());
                shape("a case is written by its name alone", format!("Drop the dot: `{case}`."))
            }
            T::Arrow if self.back_is(1, T::RParen) => shape(
                "a lambda does not write its return type",
                "It is inferred: `(x: Int) => x * 2`. To state it, give the name a type: `let f: (Int) -> Int = (x) => ...`.",
            ),
            T::RBracket if self.back_is(1, T::DotDotDot) || self.back_is(1, T::DotDotLt) => shape(
                "a slice names both its ends",
                "Write `xs[n..<list.len(xs)]`, or `list.drop(xs, n)` for everything after the first `n`.",
            ),
            T::Plus | T::Star | T::Slash | T::Percent | T::LAngle | T::RAngle | T::EqEq
                if after_open && next_is(&[T::RParen, T::Comma]) =>
            {
                let op = &tok.value;
                shape("an operator is not a value", format!("Write it as a lambda: `(a, b) => a {op} b`."))
            }
            _ => None,
        }
    }

    pub(crate) fn foreign_character(&self, ch: char) -> Option<ForeignShape> {
        let next = self.peek_at(1)?;
        match ch {
            '$' if next.token_type == T::Int => shape(
                "Almide has no `$0`",
                "Name the parameter: `(x) => ...`. A callback goes inside the parentheses: `xs.map((x) => x * 2)`.",
            ),
            '\\' if next.token_type == T::Dot => {
                let field = self.peek_at(2).map_or("field", |t| t.value.as_str());
                shape("Almide has no key path", format!("Write a lambda that reads the field: `(v) => v.{field}`."))
            }
            _ => None,
        }
    }

    pub(crate) fn foreign_case_binding(&self) -> Option<ForeignShape> {
        if !(self.back_is(1, T::Let) || self.back_is(1, T::Var)) {
            return None;
        }
        self.peek_at(1).filter(|t| matches!(t.token_type, T::LParen | T::LBrace))?;
        let case = &self.current().value;
        shape(
            "`let` cannot take a case apart",
            format!("The value may be another case. Say what happens then: `match value {{ {case}(...) => ..., _ => ... }}`."),
        )
    }

    pub(crate) fn foreign_statement(&self) -> Option<ForeignShape> {
        let tok = self.current();
        let next = self.peek_at(1).filter(|t| t.line == tok.line)?;
        if tok.token_type != T::Ident {
            return None;
        }
        match next.token_type {
            T::Colon if self.peek_at(2).is_some_and(|t| matches!(t.token_type, T::For | T::While)) => shape(
                "a loop has no label",
                format!("Delete `{}:`. `break` and `continue` act on the innermost loop; to leave an outer one, set a `var` and test it, or put the loops in a function.", tok.value),
            ),
            T::LBrace if tok.value == "repeat" => shape(
                "Almide has no `repeat`",
                "Write `while true { ...; if not (cond) then break }`.",
            ),
            _ => None,
        }
    }

    pub(crate) fn foreign_optional_index(&self) -> Option<ForeignShape> {
        let question = self.current();
        let bracket = self.peek_at(1)?;
        if bracket.token_type != T::LBracket || question.end_col != bracket.col {
            return None;
        }
        let same_line = (2..).map_while(|n| self.peek_at(n)).take_while(|t| t.line == question.line);
        let mut depth = 1i32;
        for t in same_line {
            match t.token_type {
                T::LBracket | T::LParen | T::LBrace => depth += 1,
                T::RBracket | T::RParen | T::RBrace => depth -= 1,
                T::Colon if depth == 0 => return None,
                _ => {}
            }
        }
        shape(
            "`?.` reads a field; there is no `?[...]`",
            "Take the value out first: `list.get(o ?? [], i)` for a list, `map.get(o ?? [:], key)` for a map.",
        )
    }
}
