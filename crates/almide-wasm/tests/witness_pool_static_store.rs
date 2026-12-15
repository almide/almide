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

#[test]
fn a_stored_nullary_case_of_a_generic_instance_witnesses_as_a_view_share() {
    let w = witnesses("sized_display_matrix");
    let pinned = [
        ("recursive_generic_int8", "im\nim\nibd\nim\n"),
        ("recursive_generic_uint64", "im\nim\nibd\nim\n"),
        ("recursive_generic_float32", "im\nim\nibd\nid\nim\n"),
    ];
    for (name, want) in pinned {
        let cert = w.get(name).unwrap_or_else(|| panic!("{name} is witnessed: {w:?}"));
        assert!(!cert.starts_with('!'), "{name} no longer declines store:borrowed-temp: {cert:?}");
        assert!(accepted(cert), "{name}: the portable checker must accept {cert:?}");
        assert_eq!(cert, want, "{name}");
    }
    for name in ["int16", "int32", "uint8", "uint16", "uint32"] {
        let name = format!("recursive_generic_{name}");
        assert_eq!(w[&name], "im\nim\nibd\nim\n", "{name}");
    }
    assert!(accepted("am\nim\nibd\nim\n"), "the view-share line stays accepted");
    for (bad, what) in [("a\nim\nibd\nim\n", "share left over"), ("aam\nim\nibd\nim\n", "double share")] {
        assert!(!accepted(bad), "{what}: the checker must refuse {bad:?}");
    }
}
