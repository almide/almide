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

const FRAMES: [(&str, &str, Option<&str>); 10] = [
    ("destructure_owned_tuple_release", "main", None),
    ("effect_call_arg_credit", "main", None),
    ("effect_mut_generic_port", "main", None),
    ("effect_mut_generic_port", "Mem.put", None),
    ("mut_param_call_chain", "g", None),
    ("mut_param_call_chain", "main", None),
    ("mut_param_closure_capture_write", "main", None),
    ("mut_param_effect_never_err", "main", None),
    ("mut_param_effect_unpropagated", "main", None),
    ("mut_param_tail_recursion", "main", None),
];

#[test]
fn a_bang_over_a_move_mode_effect_call_witnesses_its_abi_carrier_as_owned() {
    let mut by_fixture: BTreeMap<&str, BTreeMap<String, String>> = BTreeMap::new();
    for (f, _, _) in FRAMES {
        by_fixture.entry(f).or_insert_with(|| witnesses(f));
    }
    for (f, name, later) in FRAMES {
        let w = &by_fixture[f];
        let cert = w.get(name).unwrap_or_else(|| panic!("{f}/{name} is witnessed: {w:?}"));
        match later {
            Some(r) => assert_eq!(cert, &format!("!decline:{r}\n"), "{f}/{name}: only the later bucket"),
            None => assert!(accepted(cert), "{f}/{name}: the portable checker must accept {cert:?}"),
        }
    }
    assert_eq!(by_fixture["mut_param_call_chain"]["g"], "\n");
    assert_eq!(by_fixture["effect_mut_generic_port"]["Mem.put"], "ibd\nam\nibbamd\nim\n");
    assert_eq!(by_fixture["mut_param_effect_never_err"]["main"], "ibm\nid\n{|ibd}\n{|ad}\n{|ibm}\n{|ibbd}\n");
    for (bad, what) in [("{i|im}\n{|im}\n", "leaked carrier"), ("{idd|im}\n{|im}\n", "double-released carrier")] {
        assert!(!accepted(bad), "{what}: the checker must refuse {bad:?}");
    }
}
