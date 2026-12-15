mod harness;
use harness::run_wasm;

fn measured(src: &str) -> (String, u64) {
    let ir = almide_spine::s5::lower_to_ir("bytes_field_push_linear.almd", src).expect("front");
    let wasm = {
        let _armed = almide_wasm::alloc_count::CountGuard::set();
        almide_wasm::emit_program(&ir).expect("emit")
    };
    let r = run_wasm(&wasm).expect("run");
    (r.stdout, r.alloc_count.expect("counters").bytes)
}

fn nested(n: usize) -> (String, u64) {
    measured(&format!(
        "type Rec = {{ b: Bytes, n: Int }}\n\ntype Outer = {{ r: Rec, tag: String }}\n\nfn fill(mut o: Outer, k: Int) -> Unit = {{\n  for i in 0..<k {{\n    bytes.push(o.r.b, i % 256)\n  }}\n}}\n\neffect fn main() -> Unit = {{\n  var o: Outer = {{ r: {{ b: bytes.new(), n: 0 }}, tag: \"t\" }}\n  for i in 0..<{n} {{\n    bytes.push(o.r.b, i % 256)\n  }}\n  fill(o, {n})\n  println(\"${{bytes.len(o.r.b)}}\")\n}}\n"
    ))
}

fn pushed(n: usize) -> (String, u64) {
    let src = format!(
        "type Rec = {{ b: Bytes, n: Int }}\n\neffect fn main() -> Unit = {{\n  var r: Rec = {{ b: bytes.new(), n: 0 }}\n  for i in 0..<{n} {{\n    bytes.push(r.b, i % 256)\n  }}\n  println(\"${{bytes.len(r.b)}}\")\n}}\n"
    );
    measured(&src)
}

#[test]
fn pushes_onto_a_record_field_allocate_linearly() {
    let (out_small, small) = pushed(1000);
    let (out_large, large) = pushed(8000);
    assert_eq!(out_small, "1000\n");
    assert_eq!(out_large, "8000\n");
    assert!(
        large < small * 12,
        "8x the pushes requested {large} bytes against {small}: the field's block is copied on every push"
    );
}

#[test]
fn pushes_onto_a_nested_field_and_through_a_mut_param_allocate_linearly() {
    let (out_small, small) = nested(1000);
    let (out_large, large) = nested(8000);
    assert_eq!(out_small, "2000\n");
    assert_eq!(out_large, "16000\n");
    assert!(
        large < small * 12,
        "8x the pushes requested {large} bytes against {small}: the nested field's block is copied on every push"
    );
}
