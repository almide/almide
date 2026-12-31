use crate::diagnostic::Diagnostic;
use crate::ir::IrProgram;

/// The E109, E110, E141 and E144 diagnostics of `ir`, in function-name order (stable across runs).
/// `file` names the entry source; a violation in an imported module names its
/// module in the message and carries no span, since the span is that module's.
pub fn effect_value_diagnostics(ir: &IrProgram, file: &str) -> Vec<Diagnostic> {
    let mut out = effect_fn_value_diagnostics(ir, file);
    out.extend(hand_decode_diagnostics(ir, file));
    out.extend(closure_cell_diagnostics(ir, file));
    out.extend(timeout_serves_diagnostics(ir, file));
    out
}

/// E144 (#3788): the body of a `fan.timeout`, or an arm of a `fan.min` over a duration, reaches a server.
pub fn timeout_serves_diagnostics(ir: &IrProgram, file: &str) -> Vec<Diagnostic> {
    almide_ir::timeout_serves::timeout_serves(ir)
        .into_iter()
        .map(|v| {
            let serve = format!("http.{}", v.serve);
            let mut d = Diagnostic::error(
                format!("{serve} cannot run inside a {} region", v.surface),
                format!(
                    "A server answers until it is told to stop, so a deadline would drop the requests it is answering. \
                     Call `{serve}` outside the region. To stop a server cleanly, send the process SIGTERM; to limit one \
                     request, use `fan.timeout` inside its handler"
                ),
                v.surface,
            )
            .with_code("E144");
            if !v.path.is_empty() {
                d = d.with_note(format!("path: {} -> {serve}", v.path.join(" -> ")));
            }
            match (&v.module, v.span) {
                (None, Some(span)) => d.at_span(file, span),
                (Some(m), _) => d.with_note(format!("declared in module `{m}`")),
                (None, None) => d,
            }
        })
        .collect()
}

/// E141 (#5620): a closure captures a `var` whose type can hold a function.
pub fn closure_cell_diagnostics(ir: &IrProgram, file: &str) -> Vec<Diagnostic> {
    use almide_frontend::closure_cell::{closure_cell_violations, CellCapture, ClosureCellViolation};
    closure_cell_violations(ir)
        .into_iter()
        .map(|v: ClosureCellViolation| {
            let (message, hint) = match &v.what {
                CellCapture::Var { keyword, var, ty } => (
                    format!("a closure captures `{keyword} {var}`, and its type `{ty}` can hold a function"),
                    format!(
                        "A function stored in `{var}` could hold the closure that holds `{var}`, and that memory would never be freed. \
                         For a function that calls itself, declare a top-level `fn` and pass what it captured as parameters. \
                         To read `{var}` in the closure, bind its value first (`let now = {var}`) and capture that. \
                         To add to `{var}`, write a `for` loop instead of a closure"
                    ),
                ),
                CellCapture::Bound { callee, param, ty } => (
                    format!("`{callee}` keeps a `var` of its type parameter `{param}` in a closure, and this call makes `{param}` hold a function (`{ty}`)"),
                    format!(
                        "A function stored in that `var` could hold the closure that holds it, and that memory would never be freed. \
                         Call `{callee}` with a type that holds no function"
                    ),
                ),
            };
            let mut d = Diagnostic::error(message, hint, v.function.clone()).with_code("E141");
            match (&v.module, v.site) {
                (None, Some(span)) => d = d.at_span(file, span),
                (Some(m), _) => d = d.with_note(format!("declared in module `{m}`")),
                (None, None) => {}
            }
            d
        })
        .collect()
}

/// E110, flow half (#4232): request data reaching a hand-written decode into
/// a type that is also sent out.
pub fn hand_decode_diagnostics(ir: &IrProgram, file: &str) -> Vec<Diagnostic> {
    use almide_frontend::request_flow::HandDecode;
    almide_frontend::request_flow::hand_decode_violations(ir)
        .into_iter()
        .map(|v| {
            let (message, hint) = match &v.why {
                HandDecode::SentOut { ty, proto } => (
                    format!("`{}` decodes request data into `{ty}`, and `{ty}` is also sent out (it is `{proto}`)", v.decode),
                    format!(
                        "Every field of a type decoded from a request is input, so the client sets any field of `{ty}` by posting it. \
                         Declare what the client may set as its own type, `type {ty}Input: Decode = {{ ... }}`, decode into it \
                         (`http.decode_json[{ty}Input](req)`, or `{ty}Input.decode(..)`), and build `{ty}` from it in code"
                    ),
                ),
                HandDecode::NestedSentOut { outer, field, inner, proto } => (
                    format!("`{}` decodes request data into `{outer}`, and its field `{field}` holds `{inner}`, which is also sent out (it is `{proto}`)", v.decode),
                    format!("Every record inside a type decoded from a request is input too. Declare an input copy, `type {inner}Input: Decode = {{ ... }}`, use it in `{outer}`, and build `{inner}` from it in code"),
                ),
                HandDecode::Forwarded { tv, holder } => (
                    format!("request data reaches `{}` through type parameter `{tv}` of `{holder}`, and `{holder}` is not an input sink", v.decode),
                    format!("Mark `{}` `@input_sink` so each of its callers' types is judged as an input type, or decode into a `: Decode` input type directly", holder.rsplit('.').next().unwrap_or(holder)),
                ),
            };
            let mut d = Diagnostic::error(message, hint, v.function.clone())
                .with_code("E110")
                .with_note(format!("path: {}", v.path));
            match (&v.module, v.site) {
                (None, Some(span)) => d = d.at_span(file, span),
                (Some(m), _) => d = d.with_note(format!("declared in module `{m}`")),
                (None, None) => {}
            }
            d
        })
        .collect()
}

/// E109 alone.
pub fn effect_fn_value_diagnostics(ir: &IrProgram, file: &str) -> Vec<Diagnostic> {
    let mut violations = crate::codegen::effect_flow::effect_value_violations(ir);
    violations.sort_by(|a, b| a.function.cmp(&b.function));
    violations
        .into_iter()
        .map(|v| {
            let subject = if v.function.ends_with("<top-level>") {
                "a top-level `let`".to_string()
            } else {
                format!("pure function `{}`", v.function)
            };
            let message = format!("{subject} runs an effect function it does not call by name");
            let hint = format!(
                "A plain `fn` cannot run an `effect fn`, even one it receives as a value — a callback, a \
                 record field, a list element (ADR-0009 D2). Mark `{}` as `effect fn` if it is meant to \
                 do I/O, or pass it a function that does none",
                v.function.rsplit('.').next().unwrap_or(&v.function),
            );
            let mut d = Diagnostic::error(message, hint, v.function.clone())
                .with_code("E109")
                .with_note(format!("path: {}", v.path));
            match (&v.module, v.site) {
                (None, Some(span)) => d = d.at_span(file, span),
                (Some(m), _) => d = d.with_note(format!("declared in module `{m}`")),
                (None, None) => {}
            }
            d
        })
        .collect()
}
