use almide_base::intern::sym;
use crate::ast::{Expr, ExprKind, Span, Stmt};
use crate::lexer::TokenType;
use super::Parser;

impl Parser {
    pub(crate) fn failed_statement(&mut self, start: usize, span: Option<Span>) -> Stmt {
        let written = &self.tokens[start..self.pos.max(start)];
        let (mutable, rest) = match written.iter().map(|t| t.token_type).take(2).collect::<Vec<_>>()[..] {
            [TokenType::Let, TokenType::Mut] => (true, &written[2..]),
            [TokenType::Let, _] => (false, &written[1..]),
            [TokenType::Var, _] => (true, &written[1..]),
            _ => return Stmt::Error { span },
        };
        let name = match rest {
            [name, next, ..] if name.token_type == TokenType::Ident
                && matches!(next.token_type, TokenType::Eq | TokenType::Colon) => sym(&name.value),
            _ => return Stmt::Error { span },
        };
        let value = Expr::new(self.next_id(), span, ExprKind::Error);
        if mutable {
            Stmt::Var { name, ty: None, value, span }
        } else {
            Stmt::Let { name, ty: None, value, span }
        }
    }

    pub(crate) fn recover_to_sync_point(&mut self, in_block: bool) {
        loop {
            let tt = &self.current().token_type;
            match tt {
                TokenType::EOF => break,
                TokenType::RBrace if in_block => break,
                TokenType::Newline => {
                    self.advance();
                    if matches!(self.current().token_type,
                        TokenType::Let | TokenType::Var | TokenType::Guard
                        | TokenType::If | TokenType::Match | TokenType::For
                        | TokenType::While
                        | TokenType::Ident | TokenType::TypeName
                        | TokenType::RBrace | TokenType::EOF
                        | TokenType::Fn | TokenType::Effect
                        | TokenType::Type | TokenType::Test | TokenType::Pub
                        | TokenType::Protocol
                        | TokenType::Local | TokenType::Mod
                        | TokenType::At
                    ) {
                        break;
                    }
                }
                _ => { self.advance(); }
            }
        }
    }

    pub(crate) fn skip_to_next_decl(&mut self) {
        loop {
            let tt = &self.current().token_type;
            if self.at_scoped_fn_head() {
                break;
            }
            match tt {
                TokenType::EOF => break,
                TokenType::Fn | TokenType::Effect
                | TokenType::Pub | TokenType::Local | TokenType::Mod
                | TokenType::Type | TokenType::Protocol
                | TokenType::Test | TokenType::At => {
                    break;
                }
                TokenType::Newline => {
                    self.advance();
                    if matches!(self.current().token_type,
                        TokenType::Fn | TokenType::Effect
                        | TokenType::Pub | TokenType::Local | TokenType::Mod
                        | TokenType::Type | TokenType::Protocol
                        | TokenType::Test | TokenType::At
                        | TokenType::EOF
                    ) || self.at_scoped_fn_head() {
                        break;
                    }
                }
                _ => { self.advance(); }
            }
        }
    }
}
