use wasmparser::{Parser, Payload};

const HELLO: &str = r#"fn main() -> Unit = println("Hello, world")
"#;

const ALLOCATES: &str = r#"fn main() -> Unit = {
  let xs = [1, 2, 3]
  println("${list.len(xs)}")
}
"#;

const IMPORTS: usize = 5;
const CORE_SLOTS: [u32; 5] = [11, 33, 34, 35, 36];

fn body_sizes(bytes: &[u8]) -> Vec<usize> {
    let mut out = Vec::new();
    for payload in Parser::new(0).parse_all(bytes) {
        if let Payload::CodeSectionEntry(body) = payload.expect("parse") {
            let r = body.range();
            out.push((r.end - r.start) as usize);
        }
    }
    out
}

fn emit(name: &str, src: &str) -> Vec<u8> {
    let ir = almide_spine::s5::lower_to_ir(name, src).expect("lowers");
    let bytes = almide_wasm::emit_program(&ir).expect("emits");
    wasmparser::validate(&bytes).expect("valid");
    bytes
}

const STUB_LEN: usize = 3;

#[test]
fn a_program_that_never_allocates_stubs_the_rc_core() {
    let bytes = emit("hello", HELLO);
    let sizes = body_sizes(&bytes);
    for slot in CORE_SLOTS {
        let len = sizes[slot as usize - IMPORTS];
        assert!(
            len <= STUB_LEN,
            "core helper at slot {slot} shipped a real body ({len} bytes) for a non-allocating program (#1962)"
        );
    }
    assert!(
        bytes.len() < 1200,
        "hello without the RC core must be well under the 2.3 KB it carried; got {} bytes",
        bytes.len()
    );
}

#[test]
fn a_program_that_allocates_keeps_the_rc_core() {
    let bytes = emit("allocates", ALLOCATES);
    let sizes = body_sizes(&bytes);
    let alloc_len = sizes[11 - IMPORTS];
    assert!(
        alloc_len > STUB_LEN,
        "$alloc must ship its real body for an allocating program; got {alloc_len} bytes"
    );
}

#[test]
fn pruning_keeps_the_slot_layout() {
    let hello = body_sizes(&emit("hello", HELLO));
    let alloc = body_sizes(&emit("allocates", ALLOCATES));
    assert!(hello.len() >= 42 - IMPORTS && alloc.len() >= 42 - IMPORTS);
}
