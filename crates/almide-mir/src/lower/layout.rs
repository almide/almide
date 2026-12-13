use crate::lower::is_heap_ty;
use almide_lang::types::Ty;

pub(crate) const BLOCK_HEADER: u32 = 12;
pub(crate) const BLOCK_LEN_OFFSET: u32 = 4;
pub(crate) const SLOT_SIZE: u32 = 8;

pub(crate) fn slot_offset(i: usize) -> u32 {
    BLOCK_HEADER + (i as u32) * SLOT_SIZE
}

fn all_scalar(field_tys: &[Ty]) -> bool {
    !field_tys.is_empty() && field_tys.iter().all(|t| !is_heap_ty(t))
}

pub(crate) fn scalar_slots(field_tys: &[Ty]) -> Option<usize> {
    if all_scalar(field_tys) {
        Some(field_tys.len())
    } else {
        None
    }
}
