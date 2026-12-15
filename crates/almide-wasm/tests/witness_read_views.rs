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
fn read_views_witness_as_reads() {
    let w = witnesses("compound_eq");
    let cert = &w["os"];
    assert!(accepted(cert), "the portable checker must accept {cert:?}");
    assert_eq!(cert, "{ibbd|ibd}\n{|im}\n{|im}\nim\n");
    let w = witnesses("fs_read_directory_errno");
    for name in ["__almd_lift_3", "__almd_lift_7", "__almd_lift_9"] {
        let cert = w.get(name).unwrap_or_else(|| panic!("{name} is witnessed: {w:?}"));
        assert!(!cert.starts_with('!'), "{name} no longer declines: {cert:?}");
        assert!(accepted(cert), "{name}: the portable checker must accept {cert:?}");
    }
    for (bad, what) in [("{ibbdd|ibd}\n{|im}\n{|im}\nim\n", "released twice"), ("{ibb|ibd}\n{|im}\n{|im}\nim\n", "never released")] {
        assert!(!accepted(bad), "{what}: the checker must refuse {bad:?}");
    }
    a_named_produced_operand_block_is_read_through_its_tail();
}

fn a_named_produced_operand_block_is_read_through_its_tail() {
    let w = witnesses("string_codepoint");
    let cert = &w["report"];
    assert!(accepted(cert), "the portable checker must accept {cert:?}");
    assert!(cert.starts_with("ibbbbbbbbambambbbbbbbbd\nid\nibd\n"), "{cert:?}");
    let w = witnesses("generic_record_fn_field");
    assert!(accepted(&w["<lambda#0>"]), "the portable checker must accept {:?}", w["<lambda#0>"]);
    assert_eq!(w["<lambda#0>"], "ibd\nibd\nam\nibd\nim\nim\n");
    for fixture in ["env_set_overlay", "ord_recursive", "witness_straightline", "json_gltf_walk", "top_let_stored_in_container"] {
        let w = witnesses(fixture);
        let cert = &w["main"];
        assert!(!cert.starts_with('!'), "{fixture}/main no longer declines: {cert:?}");
        assert!(accepted(cert), "{fixture}/main: the portable checker must accept {cert:?}");
    }
    for (bad, what) in [("ibd\nib\nibd\nim\nim\n", "leaked temporary"), ("ibd\nibdd\nibd\nim\nim\n", "double release")] {
        assert!(!accepted(bad), "{what}: the checker must refuse {bad:?}");
    }
}
