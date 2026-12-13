#[test]
fn a_mut_param_call_as_scrutinee_or_condition_lowers() {
    let src = include_str!("fixtures/mut_param_value_scrutinee.almd");
    let fns = almide_mir::pipeline::lowered_functions(src).expect("the fixture must reach the lowering");
    for name in ["drain", "grown"] {
        let f = fns.iter().find(|f| f.name == name).unwrap_or_else(|| panic!("`{name}` walls (#4080)"));
        assert_eq!(almide_mir::verify_ownership(f), Ok(()), "`{name}`");
    }
}
