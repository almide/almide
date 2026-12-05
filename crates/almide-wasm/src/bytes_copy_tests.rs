//! Hold the exact copy of `bytes.copy_from` / `bytes.copy_within`
//! (bytes_copy.rs, #5014 and #5022) to Rust's `copy_within` (memmove) for
//! every length across its 16-byte inline tiers, the window move's three
//! vector tiers and the `memory.copy` past them, every source and
//! destination alignment, an overlapping move in EITHER direction — the gaps
//! on both sides of "the windows touch" included — and windows that end at
//! the last byte of linear memory.
use wasm_encoder::{
    CodeSection, ExportKind, ExportSection, Function, FunctionSection, MemorySection, MemoryType, Module,
    TypeSection, ValType,
};

const PAGE: usize = 65536;
const PAYLOAD: usize = almide_layout::PAYLOAD as usize;

/// The window move's index in the test module: the function after `copy`.
const MOVE: u32 = 1;

/// Past the window move's longest vector copy (128), so every sweep below
/// crosses the inline tiers, each vector tier and `memory.copy`.
const LONGEST: usize = 140;

/// `copy(dst, src, len)`, where `dst` and `src` are the block-relative window
/// starts the emitter hands the shape (payload address minus the header),
/// and after it the window move the shape calls past 16 bytes.
fn module() -> Vec<u8> {
    let mut m = Module::new();
    let mut types = TypeSection::new();
    types.ty().function([ValType::I32; 3], Vec::<ValType>::new());
    m.section(&types);
    let mut funcs = FunctionSection::new();
    funcs.function(0).function(0);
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
            MOVE,
        );
        i.end();
    }
    code.function(&f);
    code.function(&crate::bytes_copy::emit_window_move());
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
    for len in 0..=LONGEST {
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
    for len in 0..=LONGEST {
        // Every small gap; a vector apart, where one load of a tier reads
        // what another stores; and the gaps on both sides of "the windows
        // touch": one byte of overlap, none, one byte apart.
        let near = [15, 16, 17, 31, 32, 33, len / 2, len.saturating_sub(16), len.saturating_sub(1), len, len + 1];
        for gap in (0..=9).chain(near) {
            for a in [0, 3, 7] {
                seed += 1;
                let at = 4096 + a;
                // toward lower addresses, then toward higher ones
                p.check((4096, 1024), at, at + gap, len, seed);
                p.check((4096, 1024), at + gap, at, len, seed);
            }
        }
    }
}

#[test]
fn exact_copy_reads_and_writes_no_byte_past_the_end_of_memory() {
    let mut p = Probe::new();
    for len in 0..=LONGEST {
        let lo = PAGE - 1024;
        // source ends at the last byte of memory
        p.check((lo, 1024), lo + 8, PAGE - len, len, len);
        // destination ends at the last byte of memory
        p.check((lo, 1024), PAGE - len, lo + 8, len, len + 1000);
    }
}

/// Each function's declared local types and its operators, in module order.
fn bodies(bytes: &[u8]) -> Vec<(Vec<wasmparser::ValType>, Vec<wasmparser::Operator<'_>>)> {
    let mut out = Vec::new();
    for payload in wasmparser::Parser::new(0).parse_all(bytes) {
        if let wasmparser::Payload::CodeSectionEntry(body) = payload.expect("the module parses") {
            let mut runs = body.get_locals_reader().expect("the locals read");
            let locals = (0..runs.get_count()).map(|_| runs.read().expect("a run of locals").1).collect();
            let mut r = body.get_operators_reader().expect("the body reads");
            let mut ops = Vec::new();
            while !r.eof() {
                ops.push(r.read().expect("an operator"));
            }
            out.push((locals, ops));
        }
    }
    out
}

/// The equalities above hold through `memory.copy` too, so they would not
/// notice the inline tiers or the vector tiers going away. This reads the
/// emitted bodies. The site opens with `len <= 16` and holds no vector; on
/// the `else` of that outermost `if` — the arm no length up to the cutoff
/// enters — it tests `len <= 128`, calls the window move on that test's own
/// arm and runs its one `memory.copy` on the other. The window move has no
/// vector local and no bulk copy; its three tiers load 2, 4 and 8 vectors,
/// each tier loading all of its vectors before it stores one.
#[test]
fn the_tiers_are_where_the_shape_says() {
    use wasmparser::Operator as Op;
    let bytes = module();
    let fns = bodies(&bytes);
    let (site, (locals, routine)) = (&fns[0].1, &fns[MOVE as usize]);
    assert!(
        matches!(
            &site[..4],
            [Op::LocalGet { local_index: 2 }, Op::I32Const { value: 16 }, Op::I32LeU, Op::If { .. }]
        ),
        "the site opens with `len <= 16`: {:?}",
        &site[..4]
    );
    assert!(
        site.windows(4).any(|w| matches!(
            w,
            [Op::LocalGet { local_index: 2 }, Op::I32Const { value: 128 }, Op::I32LeU, Op::If { .. }]
        )),
        "the site tests `len <= 128` before it calls the window move"
    );
    // On the long arm, at the depth of its `len <= 128` test: the call before
    // that test's `else`, the bulk copy after it.
    let (mut depth, mut long_arm, mut past_vectors) = (0usize, false, false);
    let (mut calls, mut copies) = (Vec::new(), Vec::new());
    for op in site {
        match op {
            Op::If { .. } | Op::Block { .. } | Op::Loop { .. } => depth += 1,
            Op::Else if depth == 1 => long_arm = true,
            Op::Else if depth == 2 && long_arm => past_vectors = true,
            Op::End => depth = depth.saturating_sub(1),
            Op::Call { function_index } => calls.push((*function_index, long_arm && depth == 2 && !past_vectors)),
            Op::MemoryCopy { .. } => copies.push(long_arm && depth == 2 && past_vectors),
            Op::V128Load { .. } | Op::V128Store { .. } => panic!("the site holds {op:?}"),
            _ => {}
        }
    }
    assert_eq!(calls, [(MOVE, true)], "one call of the window move, for 17..=128 bytes");
    assert_eq!(copies, [true], "one memory.copy, past 128 bytes");

    assert!(locals.iter().all(|t| *t == wasmparser::ValType::I32), "no vector local: {locals:?}");
    // (loads, stores) of each arm, split at every `else`
    let mut arms = vec![(0usize, 0usize)];
    for op in routine {
        match op {
            Op::V128Load { .. } => {
                let arm = arms.last_mut().expect("an arm");
                assert_eq!(arm.1, 0, "a tier loads a vector after it has stored one");
                arm.0 += 1;
            }
            Op::V128Store { .. } => arms.last_mut().expect("an arm").1 += 1,
            Op::Else => arms.push((0, 0)),
            Op::MemoryCopy { .. } | Op::Call { .. } => panic!("the window move holds {op:?}"),
            _ => {}
        }
    }
    assert_eq!(arms, [(2, 2), (4, 4), (8, 8)], "the three tiers' loads and stores");
}
