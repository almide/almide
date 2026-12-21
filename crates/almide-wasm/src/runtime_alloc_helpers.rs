use wasm_encoder::{Function, ValType};

use super::*;
use crate::work::FnWork;

pub(crate) fn helper_params(h: &Helper) -> Option<Vec<ValType>> {
    match h {
        Helper::IncEntries { .. } | Helper::DeepDropPush { .. } => return Some(vec![ValType::I32, ValType::I32]),
        Helper::DeepDropDrain { .. } => return Some(Vec::new()),
        Helper::BytesAppendZeros => return Some(vec![ValType::I32, ValType::I64]),
        _ => {}
    }
    matches!(
        h,
        Helper::DropList { .. }
            | Helper::IncElems
            | Helper::CopyElems { .. }
            | Helper::CowElems { .. }
            | Helper::DropShape { .. }
            | Helper::IncShape { .. }
            | Helper::DropMapSpine { .. }
            | Helper::DropEntries { .. }
            | Helper::CopyEntries { .. }
            | Helper::DropEnv { .. }
            | Helper::DropFn { .. }
            | Helper::DropCell { .. }
            | Helper::DropHttpCall
    )
    .then(|| vec![ValType::I32])
}

pub(crate) fn helper_result(h: &Helper) -> Option<ValType> {
    match h {
        Helper::DropList { .. }
        | Helper::IncElems
        | Helper::DropShape { .. }
        | Helper::IncShape { .. }
        | Helper::DropMapSpine { .. }
        | Helper::DropEntries { .. }
        | Helper::IncEntries { .. }
        | Helper::DropEnv { .. }
        | Helper::DropFn { .. }
        | Helper::DropCell { .. }
        | Helper::DeepDropPush { .. }
        | Helper::DeepDropDrain { .. }
        | Helper::DropHttpCall => None,
        _ => Some(ValType::I32),
    }
}

pub(crate) fn drop_shape_items(
    slots: &[(u32, u32)],
    tagged: Option<&(u32, Vec<(u32, Vec<(u32, u32)>)>)>,
) -> Vec<crate::witness::rc::DropItem> {
    use crate::witness::rc::DropItem;
    let at = |off: u32| almide_layout::PAYLOAD + off;
    let mut items: Vec<DropItem> = slots.iter().map(|&(off, dec)| DropItem::Field(at(off), dec)).collect();
    if let Some((tag_off, cases)) = tagged {
        for (tag, cslots) in cases {
            items.push(DropItem::Case(at(*tag_off), *tag, cslots.iter().map(|&(off, dec)| (at(off), dec)).collect()));
        }
    }
    items
}

pub(crate) fn drop_layout_of(h: &Helper) -> Option<Vec<crate::witness::rc::DropItem>> {
    use crate::witness::rc::DropItem;
    Some(match h {
        Helper::DropList { elem_dec } => vec![DropItem::Elems(4, vec![(0, *elem_dec)])],
        Helper::DropMapSpine { side_clear } => vec![DropItem::Side(crate::G_MAPIDX, *side_clear)],
        Helper::DropEntries { stride, slots, side_clear } => {
            vec![
                DropItem::Elems(*stride, slots.iter().flatten().copied().collect()),
                DropItem::Side(crate::G_MAPIDX, *side_clear),
            ]
        }
        Helper::DropEnv { slots } => drop_shape_items(slots, None),
        Helper::DropCell { elem_dec } => {
            drop_shape_items(&elem_dec.map(|d| (0, d)).into_iter().collect::<Vec<_>>(), None)
        }
        _ => return None,
    })
}

pub(crate) fn helper_body(h: &Helper, work: &FnWork) -> Option<Function> {
    Some(match h {
        Helper::DropList { elem_dec } => emit_drop_list(*elem_dec),
        Helper::IncElems => emit_inc_elems(),
        Helper::CopyElems { inc_elems } => emit_copy_elems(*inc_elems),
        Helper::DropMapSpine { side_clear } => emit_drop_map_spine(*side_clear),
        Helper::DropEntries { stride, slots, side_clear } => emit_drop_entries(*stride, *slots, *side_clear),
        Helper::IncEntries { stride, slots } => emit_inc_entries(*stride, *slots),
        Helper::CopyEntries { inc_entries } => emit_copy_entries(*inc_entries),
        Helper::DropEnv { slots } => emit_drop_shape(slots, None),
        Helper::DropFn { ti } => emit_drop_fn(*ti),
        Helper::DropHttpCall => emit_drop_http_call(),
        Helper::DeepDropPush { .. } | Helper::DeepDropDrain { .. } => crate::deep_walk::emit_deep_drop_shared(h),
        Helper::DropCell { elem_dec } => emit_drop_shape(&elem_dec.map(|d| (0, d)).into_iter().collect::<Vec<_>>(), None),
        Helper::DropShape { .. } | Helper::IncShape { .. } => {
            let mut bodies = work.drop_bodies.borrow_mut();
            let built = bodies.iter_mut().find(|(k, _)| k == h).and_then(|(_, f)| f.take());
            built.unwrap_or_else(|| {
                let mut f = Function::new([]);
                f.instructions().unreachable().end();
                f
            })
        }
        _ => return None,
    })
}
