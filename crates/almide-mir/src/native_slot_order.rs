use crate::render_native::var;
use crate::{MirFunction, ValueId};

const PAD: &str = "    ";

fn declared(line: &str) -> Option<u32> {
    let rest = line.strip_prefix(PAD)?.strip_prefix("let mut v")?;
    let (digits, rest) = rest.split_once(": ")?;
    rest.contains(" = ").then(|| digits.parse().ok())?
}

fn scalar_decl(line: &str, v: ValueId) -> Option<(&'static str, &str)> {
    let rest = line.strip_prefix(PAD)?.strip_prefix("let mut ")?.strip_prefix(var(v).as_str())?;
    let (ty, rest) = [("f64", ": f64 = "), ("i64", ": i64 = ")].into_iter().find_map(|(ty, head)| Some((ty, rest.strip_prefix(head)?)))?;
    Some((ty, rest.strip_suffix(';')?))
}

pub(crate) fn declare_in_source_order(func: &MirFunction, out: &mut String) {
    if func.slot_origins.is_empty() {
        return;
    }
    let mut lines: Vec<String> = out.lines().map(str::to_string).collect();
    let mut moved = false;
    for (&new, &origin) in &func.slot_origins {
        let head = format!("let mut {}:", var(new));
        let mut sites = lines.iter().enumerate().filter(|(_, l)| l.trim_start().starts_with(&head));
        let (Some((at, line)), None) = (sites.next(), sites.next()) else { continue };
        let Some((ty, value)) = scalar_decl(line, new) else { continue };
        let Some(to) = lines[..at].iter().position(|l| declared(l).is_some_and(|n| n > origin.0)) else { continue };
        lines[at] = format!("{PAD}{} = {value};", var(new));
        lines.insert(to, format!("{PAD}let mut {}: {ty};", var(new)));
        moved = true;
    }
    if moved {
        *out = lines.join("\n");
        out.push('\n');
    }
}


#[cfg(test)]
#[path = "native_slot_order_test.rs"]
mod tests;
