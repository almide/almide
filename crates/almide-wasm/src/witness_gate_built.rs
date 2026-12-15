use almide_ir::{IrExpr, IrExprKind};

use super::{value_subset, Why};

pub(super) fn built_value_subset(e: &IrExpr) -> Option<Why> {
    match &e.kind {
        IrExprKind::MapLiteral { entries } => entries
            .iter()
            .find_map(|(k, v)| value_subset(k).or_else(|| value_subset(v)).map(|w| w.inside("map-entry"))),
        IrExprKind::Range { start, end, .. } => {
            value_subset(start).or_else(|| value_subset(end)).map(|w| w.inside("range-bound"))
        }
        IrExprKind::ToOption { expr } => value_subset(expr).map(|w| w.inside("to-option")),
        IrExprKind::SpreadRecord { base, fields } => value_subset(base)
            .map(|w| w.inside("spread-base"))
            .or_else(|| fields.iter().find_map(|(_, x)| value_subset(x).map(|w| w.inside("field")))),
        _ => None,
    }
}
