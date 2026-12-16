use std::collections::BTreeMap;

use almide_wasm::copy_sites::CopySite;

use crate::err;

const TOP: usize = 15;

pub(super) fn report(entry: &str, all: bool) {
    let mine: Vec<(String, CopySite)> = almide_wasm::copy_sites::take()
        .into_iter()
        .filter_map(|s| {
            let file = if s.module.is_empty() { Some(entry.to_string()) } else { almide_wasm::copy_sites::file_of(&s.module) };
            file.map(|f| (f, s))
        })
        .collect();
    let (checks, always): (Vec<_>, Vec<_>) = mine.into_iter().partition(|(_, s)| s.reason.only_if_shared());
    if always.is_empty() {
        err("copies: no place in this program always copies a whole block");
    } else {
        err(&format!("copies: {} place{} always {} a whole block", always.len(), plural(always.len()), verb(always.len())));
        for (file, s) in &always {
            err(&format!("  {file}:{}:{}  in {}: {}", s.line, s.col, s.func, s.reason.text()));
        }
    }
    if checks.is_empty() {
        return;
    }
    let mut by_fn: BTreeMap<(String, String), usize> = BTreeMap::new();
    for (file, s) in &checks {
        *by_fn.entry((file.clone(), s.func.clone())).or_default() += 1;
    }
    let mut ranked: Vec<_> = by_fn.into_iter().collect();
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    err(&format!(
        "copies: {} place{} in {} function{} {} a whole block only if it is shared when it runs",
        checks.len(),
        plural(checks.len()),
        ranked.len(),
        plural(ranked.len()),
        verb(checks.len())
    ));
    if all {
        for (file, s) in &checks {
            err(&format!("  {file}:{}:{}  in {}: {}", s.line, s.col, s.func, s.reason.text()));
        }
        return;
    }
    for ((file, func), n) in ranked.iter().take(TOP) {
        err(&format!("  {n:>5}  {func} ({file})"));
    }
    if ranked.len() > TOP {
        err(&format!("  … {} more functions; `--explain-copies=all` lists every place", ranked.len() - TOP));
    }
}

fn verb(n: usize) -> &'static str {
    if n == 1 { "copies" } else { "copy" }
}

fn plural(n: usize) -> &'static str {
    if n == 1 { "" } else { "s" }
}
