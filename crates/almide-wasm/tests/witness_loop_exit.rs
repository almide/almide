use std::collections::BTreeMap;

const FIXTURES: [&str; 7] = [
    "guard_value_exit_in_loop",
    "effect_unwrap_in_loop",
    "fuel_cut_releases_frame",
    "fuel_dyn_charge",
    "guard_jump_in_value_fn",
    "effect_unit_yields_result",
    "nested_unwrap_propagation",
];

fn witnesses(fixture: &str) -> BTreeMap<String, String> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let rel = format!("spec/wasm_cross/{fixture}.almd");
    let text = std::fs::read_to_string(root.join(&rel)).expect("fixture readable");
    let ir = almide_spine::s5::lower_to_ir(&rel, &text).expect("front");
    almide_wasm::witness::start_collecting();
    let _ = almide_wasm::emit_program(&ir).expect("the structural leg lowers the fixture");
    almide_wasm::witness::take().into_iter().collect()
}

fn accepted(cert: &str) -> bool {
    almide_verify::check(almide_verify::Property::Ownership, cert.as_bytes())
}

const PINNED: [(&str, &str, &str); 14] = [
    ("guard_value_exit_in_loop", "effect_int_for", "\nad\n\n{|im}\nim\n"),
    ("guard_value_exit_in_loop", "effect_int_nested", "\nad\n\n{|im}\nim\n"),
    ("guard_value_exit_in_loop", "effect_int_while", "\n{|im}\nim\n"),
    ("guard_value_exit_in_loop", "effect_str_for", "\n{ibamd|ibd}\nad\n\n\n{|im}\n\n{|im}\nim\n"),
    ("guard_value_exit_in_loop", "effect_unit_for", "\nad\n\n{|im}\nim\n"),
    ("guard_value_exit_in_loop", "effect_unit_while", "\n{|im}\nim\n"),
    ("guard_value_exit_in_loop", "pure_unit_for", "\nad\n"),
    ("effect_unwrap_in_loop", "sum_parse", "\nad\n\nam\n\n{ibadm|ibd}\nim\n"),
    ("effect_unwrap_in_loop", "sum_positive", "\nad\n\n{|am}\n\nibd\n\n{ibadmx|}{|ibd}\nim\n"),
    ("fuel_cut_releases_frame", "build", "i{dx|}{dx|}m{x|}\n{x|}\n\n{|id}\n\n{|id}\n\n{|im}\n\n{ibd|im}\n{|ibd}\n"),
    ("fuel_dyn_charge", "build", "i{dx|}{dx|}m{x|}\n{x|}\n\n{|id}\n\n{|id}\n\n{|im}\n\n{ibd|im}\n{|ibd}\n"),
    ("guard_jump_in_value_fn", "effect_int_for", "\nad\n\n{|im}\n\nib{admx|}d\nim\n"),
    ("effect_unit_yields_result", "walk", "\nad\n\n{ibadm|ibd}\nim\n"),
    ("nested_unwrap_propagation", "sum_all", "\nad\n\nam\n\n{ibadm|ibd}\nim\n"),
];

#[test]
fn an_exit_inside_a_loop_body_witnesses_on_the_line_of_each_holder() {
    let mut by_fixture: BTreeMap<&str, BTreeMap<String, String>> = BTreeMap::new();
    for f in FIXTURES {
        by_fixture.insert(f, witnesses(f));
    }
    for (fixture, name, want) in PINNED {
        let w = &by_fixture[fixture];
        let cert = w.get(name).unwrap_or_else(|| panic!("{fixture}/{name} is witnessed: {w:?}"));
        assert!(!cert.starts_with('!'), "{fixture}/{name} no longer declines loop-exit: {cert:?}");
        assert!(accepted(cert), "{fixture}/{name}: the portable checker must accept {cert:?}");
        assert_eq!(cert, want, "{fixture}/{name}: the pinned certificate");
    }

    for (bad, what) in [
        ("\n{ibamd|ib}\n\n\n{|im}\n\n{|im}\nim\n", "frame-held block leaked on the loop exit"),
        ("\n{ibamd|ibdd}\n\n\n{|im}\n\n{|im}\nim\n", "frame-held block released twice on the loop exit"),
        ("\n\n{|im}\n\nib{amx|}d\nim\n", "iteration-born block leaked on the loop exit"),
        ("\n\n{|im}\n\nib{addmx|}d\nim\n", "iteration-born block released twice on the loop exit"),
        ("i{dx|}{dx|}m{dx|}\n{x|}\n\n{|im}\n\n{ibd|im}\n{|ibd}\n", "moved-on block released by the loop exit"),
        ("i{dx|}{dx|}m{x|}\n{x|}\n\n{|im}\n\n{ib|im}\n{|ibd}\n", "received block leaked on the loop exit"),
        ("i{dx|}{dx|}m{x|}\n{x|}\n\n{|im}\n\n{ibdd|im}\n{|ibd}\n", "received block released twice on the loop exit"),
    ] {
        assert!(!accepted(bad), "{what}: the checker must refuse {bad:?}");
    }
}
