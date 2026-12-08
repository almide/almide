use crate::decline_site::DeclineSite;
use crate::*;

use super::package_keys;

/// The module a program fn belongs to: its qualified key minus `.<fn name>`
/// (`collect_program_fns` keys a module fn `"{module}.{fn}"`). A module name
/// can itself be dotted (`gramide.lex`, a dependency's submodule), and a fn
/// name can be too (`Cfg.get`), so neither the first nor the last dot splits
/// it (#2904: `gramide.lex`'s own calls resolved against `gramide`).
pub(crate) fn fn_module<'a>(qual: Option<&'a str>, f: &IrFunction) -> Option<&'a str> {
    qual?.strip_suffix(f.name.as_str())?.strip_suffix('.')
}

/// Where a program function's wall points (#2807): its qualified name, its
/// module, and the line of the expression that refused — the body's first
/// line when the refusing node carried no span (a signature-level refusal).
pub(super) fn fn_site(entry: &(&IrFunction, Option<String>, u32), refused_at: Option<usize>) -> DeclineSite {
    let (f, qual, _) = entry;
    // A re-keyed package module (#2865) is shown under the key its source wrote.
    let module = qual
        .as_ref()
        .and_then(|q| q.rsplit_once('.').map(|(m, _)| package_keys::display_key(m).to_string()));
    let function = match &module {
        Some(m) => format!("{m}.{}", f.name.as_str()),
        None => qual.clone().unwrap_or_else(|| f.name.as_str().to_string()),
    };
    DeclineSite { function, module, line: refused_at.or(f.body.span.map(|s| s.line)), top_let: false }
}
