#[test]
fn a_string_list_specialization_is_admitted() {
    for call in ["list.contains_str", "list.min_str"] {
        assert_eq!(almide_mir::native_floor::refusal(call), None, "`{call}` is not on the native floor");
    }
}

#[test]
fn an_int_or_float_list_stays_refused() {
    for call in ["list.contains", "list.min", "list.unique", "list.unique_float"] {
        let why = almide_mir::native_floor::refusal(call);
        assert!(
            why.as_deref().is_some_and(|w| w.contains("equality or ordering")),
            "`{call}` must stay refused for its equality/ordering bound, got {why:?}"
        );
    }
}
