//! Hold the exact short copy of `bytes.copy_from` / `bytes.copy_within`
//! (bytes_copy.rs, #5014) to Rust's `copy_within` (memmove) for every length
//! on both sides of its 16-byte inline cutoff, every source and destination
//! alignment, an overlapping move in EITHER direction, and windows that end
//! at the last byte of linear memory.
use wasm_encoder::{
    CodeSection, ExportKind, ExportSection, Function, FunctionSection, MemorySection, MemoryType, Module,
    TypeSection, ValType,
};

const PAGE: usize = 65536;
const PAYLOAD: usize = almide_layout::PAYLOAD as usize;

/// `copy(dst, src, len)`, where `dst` and `src` are the block-relative window
/// starts the emitter hands the shape (payload address minus the header).
fn module() -> Vec<u8> {
    let mut m = Module::new();
    let mut types = TypeSection::new();
    types.ty().function([ValType::I32; 3], Vec::<ValType>::new());
    m.section(&types);
    let mut funcs = FunctionSection::new();
    funcs.function(0);
    m.section(&funcs);
    let mut mem = MemorySection::new();
    mem.memory(MemoryType {
        minimum: 1,
        maximum: Some(1),
        memory64: false,
        shared: false,
        page_size_log2: None,
    });
    m.section(&mem);
    let mut exports = ExportSection::new();
    exports
        .export("memory", ExportKind::Memory, 0)
        .export("copy", ExportKind::Func, 0);
    m.section(&exports);
    let mut code = CodeSection::new();
    let mut f = Function::new([]);
    {
        let mut i = f.instructions();
        crate::bytes_copy::emit_exact_copy(
            &mut i,
            &|i| {
                i.local_get(0);
            },
            &|i| {
                i.local_get(1);
            },
            &|i| {
                i.local_get(2);
            },
        );
        i.end();
    }
    code.function(&f);
    m.section(&code);
    m.finish()
}

struct Probe {
    store: wasmtime::Store<()>,
    memory: wasmtime::Memory,
    copy: wasmtime::TypedFunc<(i32, i32, i32), ()>,
}

impl Probe {
    fn new() -> Self {
        let engine = wasmtime::Engine::default();
        let mut store = wasmtime::Store::new(&engine, ());
        let m = wasmtime::Module::new(&engine, module()).expect("the module compiles");
        let inst = wasmtime::Instance::new(&mut store, &m, &[]).expect("the module instantiates");
        let memory = inst.get_memory(&mut store, "memory").expect("the module exports its memory");
        let copy = inst
            .get_typed_func::<(i32, i32, i32), ()>(&mut store, "copy")
            .expect("the export has the expected signature");
        Probe { store, memory, copy }
    }

    /// Fill the window `[lo, lo + span)` with a pattern no two cases share, move `len`
    /// bytes from address `src` to address `dst`, and compare the whole
    /// window with the same move done by `copy_within` — a byte written
    /// outside the destination fails the case as surely as a byte missing
    /// from it.
    fn check(&mut self, (lo, span): (usize, usize), dst: usize, src: usize, len: usize, seed: usize) {
        let mut expected: Vec<u8> = (0..span).map(|i| ((i * 151 + seed * 37 + 11) % 251) as u8).collect();
        self.memory.write(&mut self.store, lo, &expected).expect("the window is inside the memory");
        self.copy
            .call(&mut self.store, ((dst - PAYLOAD) as i32, (src - PAYLOAD) as i32, len as i32))
            .expect("the copy does not trap");
        expected.copy_within(src - lo..src - lo + len, dst - lo);
        let mut got = vec![0u8; span];
        self.memory.read(&self.store, lo, &mut got).expect("the window is inside the memory");
        assert_eq!(got, expected, "dst {dst} src {src} len {len}");
    }
}

#[test]
fn exact_copy_matches_memmove_for_disjoint_windows_at_every_alignment() {
    let mut p = Probe::new();
    let mut seed = 0;
    for len in 0..=40 {
        for s in 0..8 {
            for d in 0..8 {
                seed += 1;
                // destination below the source and above it
                p.check((1024, 2048), 1024 + 8 + d, 2048 + s, len, seed);
                p.check((1024, 2048), 2048 + d, 1024 + 8 + s, len, seed);
            }
        }
    }
}

#[test]
fn exact_copy_is_a_memmove_for_overlapping_windows_in_both_directions() {
    let mut p = Probe::new();
    let mut seed = 0;
    for len in 0..=40 {
        for gap in 0..=17 {
            for a in 0..8 {
                seed += 1;
                let at = 4096 + a;
                // toward lower addresses, then toward higher ones
                p.check((4096, 128), at, at + gap, len, seed);
                p.check((4096, 128), at + gap, at, len, seed);
            }
        }
    }
}

#[test]
fn exact_copy_reads_and_writes_no_byte_past_the_end_of_memory() {
    let mut p = Probe::new();
    for len in 0..=40 {
        let lo = PAGE - 256;
        // source ends at the last byte of memory
        p.check((lo, 256), lo + 8, PAGE - len, len, len);
        // destination ends at the last byte of memory
        p.check((lo, 256), PAGE - len, lo + 8, len, len + 100);
    }
}

/// The equalities above hold through `memory.copy` too, so they would not
/// notice the inline tiers going away. This reads the emitted body: it opens
/// with `len <= 16`, and its only `memory.copy` sits on the `else` of that
/// outermost `if` — the arm no length up to the cutoff enters.
#[test]
fn memory_copy_is_only_on_the_arm_past_the_cutoff() {
    use wasmparser::Operator as Op;
    let bytes = module();
    let mut ops = Vec::new();
    for payload in wasmparser::Parser::new(0).parse_all(&bytes) {
        if let wasmparser::Payload::CodeSectionEntry(body) = payload.expect("the module parses") {
            let mut r = body.get_operators_reader().expect("the body reads");
            while !r.eof() {
                ops.push(r.read().expect("an operator"));
            }
        }
    }
    assert!(
        matches!(
            &ops[..4],
            [Op::LocalGet { local_index: 2 }, Op::I32Const { value: 16 }, Op::I32LeU, Op::If { .. }]
        ),
        "the body opens with `len <= 16`: {:?}",
        &ops[..4]
    );
    let (mut depth, mut long_arm) = (0usize, false);
    let mut copies = Vec::new();
    for op in &ops {
        match op {
            Op::If { .. } | Op::Block { .. } | Op::Loop { .. } => depth += 1,
            Op::Else if depth == 1 => long_arm = true,
            Op::End => depth = depth.saturating_sub(1),
            Op::MemoryCopy { .. } => copies.push(long_arm && depth == 1),
            _ => {}
        }
    }
    assert_eq!(copies, [true], "one memory.copy, on the long arm");
}
