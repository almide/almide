use wasm_encoder::{
    CodeSection, ConstExpr, DataSection, ElementSection, Elements, EntityType, ExportKind,
    ExportSection, Function, FunctionSection, GlobalSection, GlobalType, ImportSection,
    MemorySection, MemoryType, Module, RefType, TableSection, TableType, TypeSection, ValType,
};

use crate::func::Pool;
use crate::work::FnWork;
use crate::helper_sig::HelperSig;
use crate::*;

pub(crate) struct AssembleIn<'a> {
    pub(crate) table: &'a FnTable,
    pub(crate) work: &'a FnWork,
    pub(crate) pool: &'a mut Pool,
    pub(crate) lowered: &'a [Result<(Function, std::collections::HashSet<usize>), String>],
    pub(crate) reachable: &'a std::collections::HashSet<usize>,
    pub(crate) main_fn: &'a Function,
    pub(crate) entry_fn_indices: &'a [u32],
    pub(crate) extra_fns: &'a [(u32, Function)],
    pub(crate) global_decls: &'a [(almide_ir::VarId, SliceTy)],
    pub(crate) export_fns: &'a [(String, u32)],
    pub(crate) region_exports: &'a [crate::region_export::RegionExport],
    pub(crate) main_index: u32,
}

#[derive(Default)]
struct HelperLits {
    true_base: u32,
    false_base: u32,
    oom_msg: u32,
    repeat_msg: u32,
    oom_probe: bool,
}

impl HelperLits {
    fn intern(pool: &mut Pool, used: &std::collections::HashSet<u32>) -> Self {
        let mut at = |idx: u32, s: &str| if used.contains(&idx) { pool.intern(s) } else { 0 };
        let true_base = at(F_APPEND_BOOL, "true");
        let false_base = at(F_APPEND_BOOL, "false");
        let oom_msg = at(F_ALLOC, "Error: out of memory");
        let repeat_msg = at(F_STR_REPEAT, "Error: repeat result too large");
        if crate::checked_alloc::armed() {
            crate::checked_alloc::set_message(at(F_ALLOC, crate::checked_alloc::TEXT));
            crate::checked_alloc::set_overrun_message(at(F_ALLOC, crate::checked_alloc::OVERRUN_TEXT));
        }
        Self { true_base, false_base, oom_msg, repeat_msg, oom_probe: false }
    }
}

fn static_helpers(lit: &HelperLits, counters: Option<u32>, ships: Option<&std::collections::HashSet<u32>>) -> Vec<(u32, Function, Option<HelperSig>)> {
    let rec = |idx: u32, body: fn() -> Function| {
        if ships.is_some_and(|s| s.contains(&idx)) { body() } else { crate::witness::bounds::muted(body) }
    };
    vec![
        (F_PRINTLN_BLOCK, emit_block_print(F_PRINTLN_IMPORT), None),
        (F_EPRINTLN_BLOCK, emit_block_print(F_EPRINTLN_IMPORT), None),
        (F_APPEND_COPY, emit_append_copy(), None),
        (F_ITOA, emit_itoa(), None),
        (F_APPEND_I64, emit_append_i64(), None),
        (F_APPEND_BOOL, emit_append_bool(lit.true_base, lit.false_base), None),
        (F_ALLOC, emit_alloc(lit.oom_msg, counters, crate::canonical_alloc::armed(), lit.oom_probe), None),
        (F_INT_TO_STRING, emit_int_to_string(), None),
        (F_CONCAT, emit_concat(), None),
        (F_STR_EQ, emit_str_eq(), None),
        (F_LIST_GET_8, emit_list_get(Scalar::Int), None),
        (F_LIST_GET_4, emit_list_get(Scalar::Str), None),
        crate::helper_sig::signed(F_LIST_PUSH_8, emit_list_push(Scalar::Int)),
        crate::helper_sig::signed(F_LIST_PUSH_4, emit_list_push(Scalar::Str)),
        (F_LIST_JOIN, emit_list_join(), None),
        (F_BLOCK_COPY, emit_block_copy(), None),
        (F_BUF_TO_BLOCK, emit_buf_to_block(), None),
        (F_STR_LEN_CHARS, rec(F_STR_LEN_CHARS, emit_str_len_chars), None),
        (F_SCAN_W64, emit_scan_w64(), None),
        (F_SCAN_W32, emit_scan_w32(), None),
        (F_SCAN_STR, emit_scan_str(), None),
        (F_F16_TO_F64, emit_f16_to_f64(), None),
        (F_CP_OFF, rec(F_CP_OFF, emit_cp_off), None),
        (F_STR_SLICE, emit_str_slice(), None),
        (F_STR_REPEAT, emit_str_repeat(lit.repeat_msg), None),
        (F_STR_CMP, emit_str_cmp(), None),
        (F_STR_REPLACE, emit_str_replace(), None),
        (F_COPY, emit_copy(), None),
        (F_FREE, emit_free(counters, crate::canonical_alloc::armed()), None),
        (F_INC, emit_inc(), None),
        (F_DEC_FLAT, emit_dec_flat(), None),
        crate::helper_sig::signed(F_COW, emit_cow()),
        crate::helper_sig::signed(F_STR_APPEND, emit_str_append()),
        crate::helper_sig::signed(F_BYTES_PUSH, emit_bytes_push()),
        (F_LINE_GROW, emit_line_grow(), None),
        (F_LINE_PRINTLN, emit_line_print(F_PRINTLN_IMPORT), None),
        (F_LINE_EPRINTLN, emit_line_print(F_EPRINTLN_IMPORT), None),
    ]
}

fn append_pool(module: &mut Module, pool: &[u8]) {
    let lead = pool.iter().position(|&b| b != 0).unwrap_or(pool.len());
    let end = pool.iter().rposition(|&b| b != 0).map_or(lead, |i| i + 1);
    if lead < end {
        let mut data = DataSection::new();
        data.active(0, &ConstExpr::i32_const(lead as i32), pool[lead..end].iter().copied());
        module.section(&data);
    }
}

#[allow(clippy::too_many_lines)]
pub(crate) fn assemble_module(a: AssembleIn<'_>) -> Result<Vec<u8>, EmitError> {
    let AssembleIn {
        table,
        work,
        pool,
        lowered,
        reachable,
        main_fn,
        entry_fn_indices,
        extra_fns,
        global_decls,
        export_fns,
        region_exports,
        main_index,
    } = a;
    let mut adapters: Vec<Function> = region_exports.iter().map(|e| crate::region_export::adapter(e, 0)).collect();
    let shares = region_exports.iter().any(crate::region_export::RegionExport::hands_out_share);
    let leases = crate::region_export::lease_slots(region_exports);
    let mut release = shares.then(|| crate::region_export::release(0, leases));
    let counters = crate::alloc_count::armed().then(|| G_FIXED_COUNT + global_decls.len() as u32);
    let used = used_static_helpers(
        &static_helpers(&HelperLits::default(), counters, None),
        lowered
            .iter()
            .enumerate()
            .filter_map(|(i, l)| match l {
                Ok((f, _)) if reachable.contains(&i) => Some(f),
                _ => None,
            })
            .chain(std::iter::once(main_fn))
            .chain(extra_fns.iter().map(|(_, f)| f))
            .chain(adapters.iter())
            .chain(release.iter()),
        if crate::host_exports::string_abi() { &[F_ALLOC, F_DEC_FLAT] } else { &[] },
    );
    let mut lits = HelperLits::intern(pool, &used);
    lits.oom_probe = work.host_ops.borrow().contains(&crate::fs_meta::OP_HTTP_SERVE_RUN);
    let line_start = (pool.data.len() as u32 + 15) & !15;
    let heap_start = u64::from(line_start) + LINE_BUF_MIN;
    let pages = heap_start.div_ceil(65536);

    let mut types = TypeSection::new();
    types.ty().function([ValType::I32, ValType::I32], []);
    types.ty().function([ValType::I32], []);
    types.ty().function([ValType::I32, ValType::I32, ValType::I32], [ValType::I32]);
    types.ty().function([ValType::I32, ValType::I64], [ValType::I32]);
    types.ty().function([], []);
    types.ty().function([ValType::I32, ValType::I32], [ValType::I32]);
    types.ty().function([ValType::I64], [ValType::I32]);
    types.ty().function([ValType::I32], [ValType::I32]);
    types.ty().function([ValType::I32, ValType::I64], [ValType::I32]);
    types.ty().function([ValType::I32], [ValType::I64]);
    types.ty().function([ValType::I32, ValType::I32, ValType::I32, ValType::I64], [ValType::I32]);
    types.ty().function([ValType::I32, ValType::I32, ValType::I32, ValType::I32], [ValType::I32]);
    types.ty().function([ValType::I32], [ValType::F64]);
    types.ty().function([ValType::I32, ValType::I64], [ValType::I32]);
    types.ty().function([ValType::I32, ValType::I64, ValType::I64], [ValType::I32]);
    types
        .ty()
        .function([ValType::I32; 5], [ValType::I64]);
    types.ty().function([ValType::I32], []);
    types.ty().function([ValType::I32; 3], []);
    for (i, info) in table.infos.iter().enumerate() {
        debug_assert_eq!(T_FN_BASE as usize + i, 18 + i);
        if info.refuse.is_some() {
            types.ty().function([], []);
        } else {
            let params: Vec<ValType> = info.params.iter().map(|t| t.val_type()).collect();
            let results: Vec<ValType> = info.ret.iter().map(|t| t.val_type()).collect();
            types.ty().function(params, results);
        }
    }
    for (ps, r) in work.itypes.borrow().iter() {
        types.ty().function(ps.clone(), r.iter().copied().collect::<Vec<_>>());
    }
    let adapter_ty = T_FN_BASE + table.infos.len() as u32 + work.itypes.borrow().len() as u32;
    for e in region_exports {
        types.ty().function(e.export_params(), e.export_results());
    }

    let mut imports = ImportSection::new();
    imports.import("almide", "println", EntityType::Function(0));
    imports.import("almide", "eprintln", EntityType::Function(0));
    imports.import("almide", "exit", EntityType::Function(1));
    imports.import("almide", "fs_call", EntityType::Function(15));
    imports.import("almide", "host_read", EntityType::Function(16));

    let mut functions = FunctionSection::new();
    functions.function(1);
    functions.function(1);
    functions.function(2);
    functions.function(6);
    functions.function(3);
    functions.function(5);
    functions.function(7);
    functions.function(6);
    functions.function(5);
    functions.function(5);
    functions.function(8);
    functions.function(8);
    functions.function(8);
    functions.function(5);
    functions.function(5);
    functions.function(7);
    functions.function(5);
    functions.function(9);
    functions.function(10);
    functions.function(11);
    functions.function(11);
    functions.function(12);
    functions.function(13);
    functions.function(14);
    functions.function(13);
    functions.function(5);
    functions.function(11);
    functions.function(17);
    functions.function(1);
    functions.function(1);
    functions.function(1);
    functions.function(7);
    functions.function(5);
    functions.function(8);
    functions.function(0);
    functions.function(0);
    functions.function(0);
    for i in 0..table.infos.len() {
        functions.function(T_FN_BASE + i as u32);
    }
    functions.function(T_MAIN);
    for (ti, _) in extra_fns {
        functions.function(*ti);
    }
    let adapter_base = main_index + 1 + extra_fns.len() as u32;
    for k in 0..adapters.len() as u32 {
        functions.function(adapter_ty + k);
    }
    if release.is_some() {
        functions.function(1);
    }

    let mut memories = MemorySection::new();
    let maximum = match crate::heap_cap::heap_cap() {
        0 => None,
        cap => Some(u64::from(cap).div_ceil(65536).max(pages)),
    };
    memories.memory(MemoryType {
        minimum: pages,
        maximum,
        memory64: crate::region_export::MEMORY64,
        shared: false,
        page_size_log2: None,
    });
    for _ in &work.placed_names {
        memories.memory(MemoryType {
            minimum: 0,
            maximum: (!work.placed_wide).then_some(crate::placed_bufs::MAX_PAGES),
            memory64: work.placed_wide,
            shared: false,
            page_size_log2: None,
        });
    }

    let mut globals = GlobalSection::new();
    globals.global(
        GlobalType { val_type: ValType::I32, mutable: false, shared: false },
        &ConstExpr::i32_const(line_start as i32),
    );
    globals.global(
        GlobalType { val_type: ValType::I32, mutable: true, shared: false },
        &ConstExpr::i32_const(heap_start as i32),
    );
    globals.global(
        GlobalType { val_type: ValType::I32, mutable: true, shared: false },
        &ConstExpr::i32_const(line_start as i32),
    );
    globals.global(
        GlobalType { val_type: ValType::I32, mutable: false, shared: false },
        &ConstExpr::i32_const(heap_start as i32),
    );
    for init in [i64::MAX, 0, 0, 0] {
        globals.global(
            GlobalType { val_type: ValType::I64, mutable: true, shared: false },
            &ConstExpr::i64_const(init),
        );
    }
    globals.global(
        GlobalType { val_type: ValType::I32, mutable: true, shared: false },
        &ConstExpr::i32_const(0),
    );
    globals.global(
        GlobalType { val_type: ValType::I64, mutable: true, shared: false },
        &ConstExpr::i64_const(i64::MAX),
    );
    globals.global(
        GlobalType { val_type: ValType::I32, mutable: true, shared: false },
        &ConstExpr::i32_const(0),
    );
    globals.global(
        GlobalType { val_type: ValType::I64, mutable: true, shared: false },
        &ConstExpr::i64_const(0),
    );
    globals.global(
        GlobalType { val_type: ValType::I32, mutable: true, shared: false },
        &ConstExpr::i32_const(0),
    );
    globals.global(
        GlobalType { val_type: ValType::I32, mutable: true, shared: false },
        &ConstExpr::i32_const(heap_start as i32),
    );
    globals.global(
        GlobalType { val_type: ValType::I32, mutable: true, shared: false },
        &ConstExpr::i32_const(0),
    );
    globals.global(
        GlobalType { val_type: ValType::I32, mutable: true, shared: false },
        &ConstExpr::i32_const(heap_start as i32),
    );

    let mut tables = TableSection::new();
    let mut elements = ElementSection::new();
    let n = entry_fn_indices.len() as u64 + 1;
    tables.table(TableType {
        element_type: RefType::FUNCREF,
        minimum: n,
        maximum: Some(n),
        table64: false,
        shared: false,
    });
    if !entry_fn_indices.is_empty() {
        elements.active(
            Some(0),
            &ConstExpr::i32_const(1),
            Elements::Functions(entry_fn_indices.to_vec().into()),
        );
    }

    for (_, sty) in global_decls {
        let vt = sty.val_type();
        let init = match vt {
            ValType::I64 => ConstExpr::i64_const(0),
            ValType::F64 => ConstExpr::f64_const(0.0.into()),
            _ => ConstExpr::i32_const(0),
        };
        globals.global(GlobalType { val_type: vt, mutable: true, shared: false }, &init);
    }
    crate::alloc_count::declare_globals(&mut globals, counters);
    if crate::fuel::omega_replay() >= 0 {
        globals.global(
            GlobalType { val_type: ValType::I64, mutable: true, shared: false },
            &ConstExpr::i64_const(0),
        );
    }
    if work.placed_wide {
        for _ in &work.placed_names {
            globals.global(GlobalType { val_type: ValType::I64, mutable: true, shared: false }, &ConstExpr::i64_const(0));
        }
    }
    debug_assert!(!work.deep_globals_used.get() || globals.len() == work.deep_global_base.get());
    crate::deep_walk::declare_globals(&mut globals, work);
    if release.is_some() {
        let g = globals.len();
        for _ in 0..crate::region_export::TABLE_GLOBALS + 2 * leases {
            globals.global(GlobalType { val_type: ValType::I32, mutable: true, shared: false }, &ConstExpr::i32_const(0));
        }
        adapters = region_exports.iter().map(|e| crate::region_export::adapter(e, g)).collect();
        release = Some(crate::region_export::release(g, leases));
    }

    let mut exports = ExportSection::new();
    exports.export("memory", ExportKind::Memory, 0);
    for (k, name) in work.placed_names.iter().enumerate() {
        exports.export(&format!("{}{name}", crate::placed_bufs::EXPORT_PREFIX), ExportKind::Memory, k as u32 + 1);
        if work.placed_wide {
            let len = format!("{}{name}{}", crate::placed_bufs::EXPORT_PREFIX, crate::placed_bufs::LEN_SUFFIX);
            exports.export(&len, ExportKind::Global, work.placed_len_base + k as u32);
        }
    }
    exports.export("main", ExportKind::Func, main_index);
    exports.export("__heap", ExportKind::Global, G_HEAP);
    if work.region_used.get() {
        exports.export("__heap_high", ExportKind::Global, G_HEAP_HIGH);
    }
    crate::alloc_count::export_globals(&mut exports, counters);
    export_serve_restore_state(&mut exports, work, globals.len());
    for (name, idx) in export_fns {
        exports.export(name, ExportKind::Func, *idx);
    }
    for (k, e) in region_exports.iter().enumerate() {
        exports.export(&e.name, ExportKind::Func, adapter_base + k as u32);
    }
    if release.is_some() {
        exports.export(crate::region_export::RELEASE_EXPORT, ExportKind::Func, adapter_base + adapters.len() as u32);
    }
    if crate::host_exports::string_abi() {
        exports.export(crate::host_exports::ALLOC_EXPORT, ExportKind::Func, F_ALLOC);
        exports.export(crate::host_exports::RELEASE_EXPORT, ExportKind::Func, F_DEC_FLAT);
    }

    let mut code = CodeSection::new();
    let static_helpers = static_helpers(&lits, counters, Some(&used));
    debug_assert!(
        static_helpers.iter().enumerate().all(|(i, (idx, _, _))| *idx == F_PRINTLN_BLOCK + i as u32),
        "static helper list must mirror the F_* slot order exactly"
    );
    for (idx, f, sig) in &static_helpers {
        if used.contains(idx) {
            code.function(f);
            if let Some(sig) = sig {
                crate::witness::rc::helper(*idx, sig);
            }
        } else {
            let mut stub = Function::new([]);
            stub.instructions().unreachable().end();
            code.function(&stub);
        }
    }
    for (i, l) in lowered.iter().enumerate() {
        match l {
            Ok((f, _)) if reachable.contains(&i) => {
                code.function(f);
            }
            _ => {
                let mut stub = Function::new([]);
                stub.instructions().unreachable().end();
                code.function(&stub);
            }
        }
    }
    code.function(main_fn);
    for (_, f) in extra_fns {
        code.function(f);
    }
    for f in adapters.iter().chain(release.iter()) {
        code.function(f);
    }

    let mut module = Module::new();
    module
        .section(&types)
        .section(&imports)
        .section(&functions)
        .section(&tables)
        .section(&memories)
        .section(&globals)
        .section(&exports);
    if !entry_fn_indices.is_empty() {
        module.section(&elements);
    }
    module.section(&code);
    append_pool(&mut module, &pool.data);
    Ok(module.finish())
}

#[path = "assembly_helpers.rs"]
mod helpers;
pub(crate) use helpers::resolve_extras;
use helpers::{export_serve_restore_state, used_static_helpers};
