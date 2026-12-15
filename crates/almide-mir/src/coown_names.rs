/// CO-OWN PRODUCERS — rc_inc each loaded element to co-own it into a fresh container (the `coown_fill`
/// half of CoownLoop.v). Their balancing release is a recursive drop in [`COOWN_DROPS`].
pub const COOWN_PRODUCERS: &[&str] = &[
    "__varr_copy",
    "__vfill",
    "__lc_copy_rc",
    "__flat_copy_sub_rc",
    "__copy_slots_rc",
    "__ldls_share",
    "value_get",
    "__vobj_fill",
    "__lsv_copy",
    "__lsv_insert_fill",
    "__lsh_copy",
    "__lsh_insert_fill",
    "__lshu_val",
    "__flmh_copy_step",
    "__ls_insert_fill",
    "__lsuv_val",
    "__lsu_val_str",
    "__sort_copy_rc",
    "__filterrc_fill",
    "__sbfr_init",
    "__sbr_init",
    "__sbsr_init",
    "__ivh_set_copy",
    "__hvl_set_copy",
    "__hvl_set_append",
    "__msv_set_copy",
    "__msv_set_append",
    "__msv_remove_copy",
    "__hobj_set_copy",
    "__hobj_set_append",
    "__mlo_set_copy",
    "__mlo_set_append",
    "__ivh_drop_vals",
    "__hvl_drop_slots",
    "__vmerge_fill_a",
    "__vmerge_app_b",
    "__mx_share_fill",
    "__repeat_fill_rc",
    "__enum_fill_h",
    "__zip_fill_rc",
    "__lpart_fill_rc",
    "__otl_fill_rc",
    "__zip_fill_rcb",
    "__zip_fill_rca",
    "__take_h_fill",
    "__rev_h_fill",
    "__uh_acquire",
    "__skv_entries_fill",
    "__vu_fill",
    "__ordc_copy_rc",
    "__ordc_some_tss",
    "__ordc_some_tsstr",
    "__ordc_some_lint",
    "__ordc_some_lstr",
    "__ordc_some_oint",
    "__mtc_entries_hvalt_fill",
];

/// RECURSIVE-DROP CONSUMERS — rc_dec each element at the container's death (the `rec_drop` half of
/// CoownLoop.v). Plus every generated `__drop_*` (per-type ADT recursive frees), admitted by prefix.
pub const COOWN_DROPS: &[&str] = &[
    "__drop_value",
    "__drop_list_value",
    "__svdrop_list",
    "__ssdrop_list",
    "__isdrop_list",
    "__drop_list_str_value",
    "__drop_result_lv",
    "__vdrop_obj",
];

/// BOTH a producer and a consumer in one routine — they rc_dec the replaced element AND rc_inc the new
/// one (a set/replace co-own that releases the old ref and acquires the new). Listed separately so the
/// producer↔consumer documentation stays exact.
pub const COOWN_SET_REPLACE: &[&str] = &[
    "__set_slot_str",
    "list_set_str",
    "__lsv_set",
    "list_set_value",
    "__lsh_set",
    "list_set_heapelem",
];

/// Every routine permitted to name `prim.rc_inc` / `prim.rc_dec` (the union of the three roles above).
/// `calls_p4.rs` gates on `is_coown_rc_routine(name) || name.starts_with("__drop_")`.
pub fn is_coown_rc_routine(name: &str) -> bool {
    COOWN_PRODUCERS.contains(&name)
        || COOWN_DROPS.contains(&name)
        || COOWN_SET_REPLACE.contains(&name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coown_names_documented() {
        for p in COOWN_PRODUCERS {
            assert!(
                !COOWN_DROPS.contains(p),
                "{p} is in both PRODUCERS and DROPS"
            );
            assert!(
                !COOWN_SET_REPLACE.contains(p),
                "{p} is in both PRODUCERS and SET_REPLACE"
            );
        }
        for d in COOWN_DROPS {
            assert!(
                !COOWN_SET_REPLACE.contains(d),
                "{d} is in both DROPS and SET_REPLACE"
            );
        }
        assert!(!COOWN_PRODUCERS.is_empty() && !COOWN_DROPS.is_empty());
        for d in COOWN_DROPS {
            assert!(
                d.starts_with("__"),
                "drop {d} must be an internal __ routine"
            );
        }
        for name in COOWN_PRODUCERS
            .iter()
            .chain(COOWN_DROPS)
            .chain(COOWN_SET_REPLACE)
        {
            assert!(
                is_coown_rc_routine(name),
                "{name} not admitted by is_coown_rc_routine"
            );
        }
    }
}
