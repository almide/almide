use almide_ir::{IrExpr, IrExprKind};

use super::{value_subset, Why};

pub(super) fn inline_callback_subset(module: &str, func: &str, args: &[IrExpr]) -> Option<Why> {
    let here = |t: &str| Some(Why::Here(format!("Lambda:{module}.{func}{t}")).inside("call-arg"));
    let arity = match (module, func, args) {
        ("list", "map" | "filter" | "find" | "any" | "all" | "count", [_, _]) => 1,
        ("list", "sort_by" | "flat_map" | "filter_map" | "take_while" | "drop_while" | "unique_by" | "group_by", [_, _]) | ("list", "update", [_, _, _]) => 1,
        ("list", "reduce", [_, _]) | ("list", "scan" | "zip_with", [_, _, _]) => 2,
        ("matrix", "map", [_, _]) => 1,
        ("set", "filter" | "map", [_, _]) | ("map", "map", [_, _]) | ("map", "update", [_, _, _]) => 1,
        ("map", "upsert", [_, _, _, _]) => 1,
        ("map", "find" | "filter" | "all" | "any" | "count", [_, _]) => 2,
        ("set", "fold", [_, _, _]) => 2,
        ("map", "fold", [_, _, _]) => 3,
        ("result", "unwrap_or_else" | "map" | "map_err" | "flat_map", [_, _])
        | ("option", "map" | "flat_map" | "filter", [_, _]) => 1,
        ("option", "unwrap_or_else" | "or_else", [_, _]) => 0,
        ("fan", "map" | "any" | "any_map", [_, _]) => 1,
        ("fs", "fold_lines", [_, _, _]) | ("fs", "fold_lines_chunked", [_, _, _, _]) => 2,
        ("fs", "fold_lines_range", [_, _, _, _, _]) => 2,
        ("fs", "for_each_line", [_, _]) => 1,
        ("fs", f, [_, _, _]) if almide_ir::mono_base_or_self(f).starts_with("__fallible_fold_lines") => 2,
        ("fs", f, [_, _]) if almide_ir::mono_base_or_self(f).starts_with("__fallible_for_each_line") => 1,
        ("list", "fold", [_, _, _]) => 2,
        _ => return args.iter().find_map(|a| value_subset(a).map(|w| w.inside("call-arg"))),
    };
    let (cb, rest) = args.split_last()?;
    let IrExprKind::Lambda { params, body, .. } = &cb.kind else {
        return here(":wrapped");
    };
    if params.len() != arity {
        return here(":arity");
    }
    let body = if module == "fan" { crate::fan::strip_callback_try(body) } else { body };
    if crate::fs_meta::expr_propagates(body) {
        if module == "fs" {
            return args.iter().find_map(|a| value_subset(a).map(|w| w.inside("call-arg")));
        }
        if (module, func) == ("list", "map") || module == "fan" {
            return args.iter().find_map(|a| value_subset(a).map(|w| w.inside("call-arg")));
        }
        return here(":propagating");
    }
    rest.iter()
        .find_map(|a| value_subset(a).map(|w| w.inside("call-arg")))
        .or_else(|| value_subset(body).map(|w| w.inside("callback")))
}
