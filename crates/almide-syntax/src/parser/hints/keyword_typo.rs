use crate::lexer::TokenType;
use super::{HintContext, HintResult, HintScope};

/// Detect common keyword typos from other languages at the top level.
pub fn check(ctx: &HintContext) -> Option<HintResult> {
    if ctx.scope != HintScope::TopLevel {
        return None;
    }

    let value = ctx.got.value.as_str();

    if matches!(value, "def" | "func" | "function" | "fun" | "proc") {
        return Some(HintResult {
            message: Some(format!("'{}' is not a keyword in Almide", value)),
            hint: "Use 'fn name(...) -> Type = expr' or 'effect fn name(...) -> Result[T, E] = expr'.".into(),
        });
    }

    if matches!(value, "class" | "struct" | "enum" | "data" | "sealed" | "union") {
        return Some(HintResult {
            message: Some(format!("'{}' is not a keyword in Almide", value)),
            hint: "Use 'type Name = { field: Type, ... }' for record types, or 'type Name = | Case1 | Case2' for variants.".into(),
        });
    }

    if matches!(value, "interface" | "trait" | "abstract") {
        return Some(HintResult {
            message: Some(format!("'{}' is not a keyword in Almide", value)),
            hint: "Use 'protocol Name { ... }' for protocols.".into(),
        });
    }

    if value == "impl" {
        return Some(HintResult {
            message: Some("'impl' is not a keyword in Almide".into()),
            hint: "Implement a protocol with convention methods instead: 'fn Type.method(a: Type, ...) -> ... = expr'.".into(),
        });
    }

    if matches!(value, "const" | "val") {
        return Some(HintResult {
            message: Some(format!("'{}' is not a keyword in Almide", value)),
            hint: "Use 'let NAME = value' for top-level constants, or 'let' inside functions for local bindings.".into(),
        });
    }

    if matches!(value, "while" | "for" | "loop") {
        return Some(HintResult {
            message: Some(format!("'{}' cannot appear at the top level", value)),
            hint: "Almide has no top-level loops. Define a function with 'fn' or 'effect fn'.".into(),
        });
    }

    if value == "return" {
        return Some(HintResult {
            message: Some("'return' is not needed in Almide".into()),
            hint: "Almide functions return the last expression — no 'return' keyword needed.".into(),
        });
    }

    if value == "strict" && ctx.got.token_type == TokenType::Ident {
        return Some(HintResult {
            message: Some("'strict' declarations were removed from Almide".into()),
            hint: "The 'strict types' / 'strict effects' declaration enabled no checking — \
                   delete the line. Effect propagation is already always checked (E041/E042).".into(),
        });
    }

    if value == "import" && ctx.got.token_type == TokenType::Import {
        return Some(HintResult {
            message: None,
            hint: "All imports must come before other declarations.".into(),
        });
    }

    None
}
