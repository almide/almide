use crate::lexer::TokenType;
use super::{HintContext, HintResult};

/// Detect operator mistakes: wrong operators from other languages.
pub fn check(ctx: &HintContext) -> Option<HintResult> {
    let expected = match ctx.expected.as_ref() {
        Some(e) => e,
        None => return check_standalone(ctx),
    };

    match (expected, &ctx.got.token_type, ctx.got.value.as_str()) {
        (TokenType::Then, TokenType::Eq, _) => Some(HintResult {
            message: None,
            hint: "Did you mean '=='? Use '==' for comparison. Write: if x == 5 then ...".into(),
        }),
        (TokenType::Then, _, _) => Some(HintResult {
            message: None,
            hint: "if requires 'then', not '{'. Write: if x > 0 then \"positive\" else \"negative\"".into(),
        }),
        (TokenType::Else, _, _) => Some(HintResult {
            message: None,
            hint: "if expressions MUST have an else branch. Use 'guard ... else' for early returns instead.".into(),
        }),
        (TokenType::Arrow, TokenType::Eq, _) => Some(HintResult {
            message: None,
            hint: "Use '->' for return type, not '='. Write: fn name() -> Type = body".into(),
        }),
        (TokenType::RParen, TokenType::LAngle, _)
        | (TokenType::LParen, TokenType::LAngle, _)
        | (TokenType::Eq, TokenType::LAngle, _) => Some(HintResult {
            message: None,
            hint: "Use [] for generics, not <>. Example: fn id[T](x: T) -> T, List[String], Result[T, E]".into(),
        }),
        _ => None,
    }
}

fn check_standalone(ctx: &HintContext) -> Option<HintResult> {
    match (&ctx.got.token_type, ctx.got.value.as_str()) {
        (TokenType::PipePipe, _) => Some(HintResult {
            message: Some("'||' is not valid in Almide".into()),
            hint: "Use 'or' for logical OR. Example: if a or b then ...".into(),
        }),
        (TokenType::AmpAmp, _) => Some(HintResult {
            message: Some("'&&' is not valid in Almide".into()),
            hint: "Use 'and' for logical AND. Example: if a and b then ...".into(),
        }),
        (TokenType::Bang, _) => Some(HintResult {
            message: Some("'!' is not valid in Almide".into()),
            hint: "Use 'not' for boolean negation. Write: not x".into(),
        }),
        (TokenType::Pipe, _) => {
            if let Some(next) = ctx.next {
                if matches!(next.token_type, TokenType::Ident | TokenType::Underscore) {
                    return Some(HintResult {
                        message: Some("'|x|' closure syntax is not valid in Almide".into()),
                        hint: "Use '(x) => expr' for lambdas. Example: list.map(xs, (x) => x + 1)".into(),
                    });
                }
            }
            None
        }
        (TokenType::Semicolon, _) => Some(HintResult {
            message: Some("Semicolons are not used in Almide".into()),
            hint: "Remove the ';'. Almide uses newlines to separate statements.".into(),
        }),
        (TokenType::Colon, _) => {
            if let Some(next) = ctx.next {
                if matches!(next.token_type, TokenType::Colon) {
                    return Some(HintResult {
                        message: Some("'::' is not valid in Almide".into()),
                        hint: "Almide uses '.' for module access, not '::'. Write `list.map(...)` instead of `list::map(...)`".into(),
                    });
                }
            }
            None
        }
        _ => None,
    }
}
