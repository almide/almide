use std::collections::BTreeMap;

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

const FRAMES: [(&str, &str); 10] = [
    ("declaration_literal_domain", "main"),
    ("map_entries_reclaim", "counter"),
    ("map_index_order", "build"),
    ("map_index_order", "main"),
    ("map_set_in_place", "main"),
    ("map_set_index_threshold", "main"),
    ("nested_place_assign", "main"),
    ("place_assign_ascription", "main"),
    ("place_mutation", "main"),
    ("stdlib_call_temporaries_release", "main"),
];

#[test]
fn a_map_index_write_witnesses_through_the_in_place_window() {
    let mut by_fixture: BTreeMap<&str, BTreeMap<String, String>> = BTreeMap::new();
    for (f, _) in FRAMES {
        by_fixture.entry(f).or_insert_with(|| witnesses(f));
    }
    for (f, name) in FRAMES {
        let cert = &by_fixture[f][name];
        assert!(!cert.contains("MapInsert"), "{f}/{name} no longer declines stmt:MapInsert: {cert:?}");
        if cert.starts_with('!') {
            assert_eq!(cert, "!decline:forin-map\n", "{f}/{name}: only the later bucket");
        } else {
            assert!(accepted(cert), "{f}/{name}: the portable checker must accept {cert:?}");
        }
    }
    let build = &by_fixture["map_index_order"]["build"];
    assert_eq!(build, "im\n\nim\n\nibd\nibamd\n");
    let counter = &by_fixture["map_entries_reclaim"]["counter"];
    assert!(counter.starts_with("ibd\nibd\nim\nibabdbd\n"), "{counter:?}");
    for (bad, what) in [("im\n\nim\n\nib\nibamd\n", "old block kept"), ("im\n\nim\n\nibdd\nibamd\n", "old block released twice")] {
        assert!(!accepted(bad), "{what}: the checker must refuse {bad:?}");
    }
}
