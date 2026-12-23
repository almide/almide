use wasm_encoder::{
    BlockType, CodeSection, ConstExpr, EntityType, ExportKind, Function,
    FunctionSection, GlobalSection, GlobalType, ImportSection, MemArg, MemorySection, MemoryType,
    Module, TypeSection, ValType,
};

use crate::component_alloc::{shim_cabi_realloc, shim_reserve};
use crate::wasi::{
    mem, mem8, parse_module, reencode_body, type_index, Parsed, Remap, MSG, MSG3, OOM_MSG,
    PARK_SPAN, UNSUPPORTED_MSG,
};

const I_GET_STDIN: u32 = 0;
const I_GET_STDOUT: u32 = 1;
const I_GET_STDERR: u32 = 2;
const I_EXIT: u32 = 3;
const I_BLOCKING_READ: u32 = 4;
const I_WRITE_FLUSH: u32 = 5;
const I_CLOCK_NOW: u32 = 6;
const I_RANDOM: u32 = 7;
const I_MONO_NOW: u32 = 8;
const IMPORTS: u32 = 9;
const SHIFT: u32 = IMPORTS - 5;

const RET: u64 = 32;

fn mem64(offset: u64) -> MemArg {
    MemArg { offset, align: 3, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None }
}

pub fn to_p2(bytes: &[u8]) -> anyhow::Result<Vec<u8>> {
    let parsed = parse_module(bytes)?;
    let Parsed {
        mut types,
        func_types,
        tables,
        old_mem_min,
        old_mem_max,
        more_memories,
        parsed_globals,
        global_count,
        heap_global,
        exports: _,
        main_index,
        elements,
        mut data,
        bodies,
        foreign_imports: _,
    } = parsed;
    if !more_memories.is_empty() {
        anyhow::bail!("a program built with --buf-memory keeps a Buf in a memory of its own, which a WASI component cannot hold yet: build it as a core module");
    }
    let main_index = main_index.ok_or_else(|| anyhow::anyhow!("no main export"))?;
    let heap_global = heap_global.ok_or_else(|| anyhow::anyhow!("no __heap export"))?;
    let n_funcs = func_types.len() as u32;
    let shim_base = IMPORTS + n_funcs;
    let f_realloc = shim_base + 5;
    let f_run = shim_base + 6;
    let f_reserve = shim_base + 7;
    let f_eprintln = shim_base + 1;

    let heap_init = parsed_globals[heap_global as usize]
        .1
        .ok_or_else(|| anyhow::anyhow!("__heap init not i32"))? as u32 as u64;
    let park: u64 = heap_init;
    let (g_plen, g_ppos) = (global_count, global_count + 1);
    let (g_stdin, g_stdout, g_stderr) = (global_count + 2, global_count + 3, global_count + 4);
    let mut globals = GlobalSection::new();
    for (idx, (gt, i32v, i64v, f64v)) in parsed_globals.iter().enumerate() {
        let init = if idx as u32 == heap_global {
            ConstExpr::i32_const((heap_init + PARK_SPAN) as i32)
        } else if let Some(v) = i32v {
            ConstExpr::i32_const(*v)
        } else if let Some(v) = i64v {
            ConstExpr::i64_const(*v)
        } else {
            ConstExpr::f64_const(f64::from_bits(f64v.expect("global init")).into())
        };
        globals.global(*gt, &init);
    }
    let mutable_i32 = GlobalType { val_type: ValType::I32, mutable: true, shared: false };
    globals.global(mutable_i32, &ConstExpr::i32_const(0));
    globals.global(mutable_i32, &ConstExpr::i32_const(0));
    globals.global(mutable_i32, &ConstExpr::i32_const(-1));
    globals.global(mutable_i32, &ConstExpr::i32_const(-1));
    globals.global(mutable_i32, &ConstExpr::i32_const(-1));

    let t_get = type_index(&mut types, &[], &[ValType::I32]);
    let t_exit = type_index(&mut types, &[ValType::I32], &[]);
    let t_read =
        type_index(&mut types, &[ValType::I32, ValType::I64, ValType::I32], &[]);
    let t_write = type_index(
        &mut types,
        &[ValType::I32, ValType::I32, ValType::I32, ValType::I32],
        &[],
    );
    let t_now = type_index(&mut types, &[ValType::I32], &[]);
    let t_random = type_index(&mut types, &[ValType::I64, ValType::I32], &[]);
    let t_mono = type_index(&mut types, &[], &[ValType::I64]);
    let t_print = type_index(&mut types, &[ValType::I32, ValType::I32], &[]);
    let t_fs = type_index(&mut types, &[ValType::I32; 5], &[ValType::I64]);
    let t_hread = type_index(&mut types, &[ValType::I32], &[]);
    let t_realloc = type_index(&mut types, &[ValType::I32; 4], &[ValType::I32]);
    let t_run = type_index(&mut types, &[], &[ValType::I32]);

    let mut type_sec = TypeSection::new();
    for (p, r) in &types {
        type_sec.ty().function(p.iter().copied(), r.iter().copied());
    }

    let mut imports = ImportSection::new();
    imports.import("wasi:cli/stdin@0.2.3", "get-stdin", EntityType::Function(t_get));
    imports.import("wasi:cli/stdout@0.2.3", "get-stdout", EntityType::Function(t_get));
    imports.import("wasi:cli/stderr@0.2.3", "get-stderr", EntityType::Function(t_get));
    imports.import("wasi:cli/exit@0.2.3", "exit", EntityType::Function(t_exit));
    imports.import(
        "wasi:io/streams@0.2.3",
        "[method]input-stream.blocking-read",
        EntityType::Function(t_read),
    );
    imports.import(
        "wasi:io/streams@0.2.3",
        "[method]output-stream.blocking-write-and-flush",
        EntityType::Function(t_write),
    );
    imports.import("wasi:clocks/wall-clock@0.2.3", "now", EntityType::Function(t_now));
    imports.import("wasi:random/random@0.2.3", "get-random-bytes", EntityType::Function(t_random));
    imports.import("wasi:clocks/monotonic-clock@0.2.3", "now", EntityType::Function(t_mono));

    let mut functions = FunctionSection::new();
    for ti in &func_types {
        functions.function(*ti);
    }
    for ti in [t_print, t_print, t_exit, t_fs, t_hread, t_realloc, t_run, t_exit] {
        functions.function(ti);
    }

    let mut memories = MemorySection::new();
    memories.memory(MemoryType {
        minimum: old_mem_min + PARK_SPAN / 65536,
        maximum: old_mem_max.map(|m| m.max(old_mem_min) + PARK_SPAN / 65536),
        memory64: false,
        shared: false,
        page_size_log2: None,
    });

    let exports = {
        let mut e = wasm_encoder::ExportSection::new();
        e.export("memory", ExportKind::Memory, 0);
        e.export("wasi:cli/run@0.2.3#run", ExportKind::Func, f_run);
        e.export("cabi_realloc", ExportKind::Func, f_realloc);
        e
    };

    let mut code = CodeSection::new();
    let mut remap = Remap { shim_base, shift: SHIFT };
    for b in bodies {
        code.function(&reencode_body(&b, &mut remap, I_EXIT)?);
    }
    code.function(&shim_print(g_stdout, I_GET_STDOUT, park, true));
    code.function(&shim_print(g_stderr, I_GET_STDERR, park, true));
    code.function(&shim_exit());
    code.function(&shim_fs_call(park, g_plen, g_ppos, g_stdin, g_stdout, g_stderr, f_reserve));
    code.function(&shim_host_read(g_plen, g_ppos));
    code.function(&shim_cabi_realloc(heap_global));
    code.function(&shim_run(main_index + SHIFT));
    code.function(&shim_reserve(
        heap_global,
        f_eprintln,
        I_EXIT,
        (park + MSG3) as u32,
        OOM_MSG.len() - 1,
    ));

    let mut element_sec = wasm_encoder::ElementSection::new();
    for e in elements {
        use wasm_encoder::reencode::Reencode as _;
        remap
            .parse_element(&mut element_sec, e)
            .map_err(|e| anyhow::anyhow!("element reencode: {e:?}"))?;
    }

    data.active(0, &ConstExpr::i32_const((park + MSG) as i32), UNSUPPORTED_MSG.iter().copied());
    data.active(0, &ConstExpr::i32_const((park + MSG3) as i32), OOM_MSG.iter().copied());

    let mut m = Module::new();
    m.section(&type_sec)
        .section(&imports)
        .section(&functions)
        .section(&tables)
        .section(&memories)
        .section(&globals)
        .section(&exports)
        .section(&element_sec)
        .section(&code)
        .section(&data);
    let mut core = crate::wasi::prune(&m.finish())?;
    wasmparser::validate(&core)?;

    let mut resolve = wit_parser::Resolve::default();
    for (name, text) in [
        ("io.wit", include_str!("../wit/deps/io/package.wit")),
        ("clocks.wit", include_str!("../wit/deps/clocks/package.wit")),
        ("random.wit", include_str!("../wit/deps/random/package.wit")),
        ("cli.wit", include_str!("../wit/deps/cli/package.wit")),
    ] {
        resolve
            .push_str(name, text)
            .map_err(|e| anyhow::anyhow!("wit {name}: {e}"))?;
    }
    let pkg = resolve
        .push_str("world.wit", include_str!("../wit/world.wit"))
        .map_err(|e| anyhow::anyhow!("wit world: {e}"))?;
    let world = resolve
        .select_world(&[pkg], Some("p2-command"))
        .map_err(|e| anyhow::anyhow!("world: {e}"))?;
    wit_component::embed_component_metadata(
        &mut core,
        &resolve,
        world,
        wit_component::StringEncoding::UTF8,
        false,
    )
    .map_err(|e| anyhow::anyhow!("embed: {e}"))?;
    let component = wit_component::ComponentEncoder::default()
        .module(&core)
        .map_err(|e| anyhow::anyhow!("module: {e}"))?
        .encode()
        .map_err(|e| anyhow::anyhow!("encode: {e}"))?;
    Ok(component)
}

fn load_handle(i: &mut wasm_encoder::InstructionSink<'_>, g: u32, get_import: u32) {
    i.global_get(g).i32_const(0).i32_lt_s();
    i.if_(BlockType::Empty);
    i.call(get_import).global_set(g);
    i.end();
    i.global_get(g);
}

fn shim_print(g_handle: u32, get_import: u32, park: u64, newline: bool) -> Function {
    let (ptr, len) = (0u32, 1u32);
    let chunk = 2u32;
    let mut f = Function::new([(1, ValType::I32)]);
    let mut i = f.instructions();
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(len).i32_eqz().br_if(1);
    i.local_get(len).i32_const(4096).i32_lt_u();
    i.if_(BlockType::Result(ValType::I32));
    i.local_get(len);
    i.else_();
    i.i32_const(4096);
    i.end();
    i.local_set(chunk);
    load_handle(&mut i, g_handle, get_import);
    i.local_get(ptr).local_get(chunk);
    i.i32_const((park + RET) as i32);
    i.call(I_WRITE_FLUSH);
    i.local_get(ptr).local_get(chunk).i32_add().local_set(ptr);
    i.local_get(len).local_get(chunk).i32_sub().local_set(len);
    i.br(0).end().end();
    if newline {
        i.i32_const(park as i32).i32_const(0x0A).i32_store8(mem8(0));
        load_handle(&mut i, g_handle, get_import);
        i.i32_const(park as i32).i32_const(1);
        i.i32_const((park + RET) as i32);
        i.call(I_WRITE_FLUSH);
    }
    i.end();
    f
}

fn shim_exit() -> Function {
    let mut f = Function::new([]);
    let mut i = f.instructions();
    i.local_get(0).i32_const(0).i32_ne();
    i.call(I_EXIT);
    i.unreachable();
    i.end();
    f
}

fn shim_fs_call(
    park: u64,
    g_plen: u32,
    g_ppos: u32,
    g_stdin: u32,
    g_stdout: u32,
    g_stderr: u32,
    f_reserve: u32,
) -> Function {
    let (op, _a_ptr, a_len, b_ptr, b_len) = (0u32, 1u32, 2u32, 3u32, 4u32);
    let n = 6u32;
    let mut f = Function::new([(4, ValType::I32)]);
    let mut i = f.instructions();

    for (code, g_stream, get_stream) in [(30, g_stdout, I_GET_STDOUT), (73, g_stderr, I_GET_STDERR)] {
        i.local_get(op).i32_const(code).i32_eq().if_(BlockType::Empty);
        i.block(BlockType::Empty).loop_(BlockType::Empty);
        i.local_get(b_len).i32_eqz().br_if(1);
        i.local_get(b_len).i32_const(4096).i32_lt_u();
        i.if_(BlockType::Result(ValType::I32));
        i.local_get(b_len);
        i.else_();
        i.i32_const(4096);
        i.end();
        i.local_set(n);
        load_handle(&mut i, g_stream, get_stream);
        i.local_get(b_ptr).local_get(n);
        i.i32_const((park + RET) as i32);
        i.call(I_WRITE_FLUSH);
        i.local_get(b_ptr).local_get(n).i32_add().local_set(b_ptr);
        i.local_get(b_len).local_get(n).i32_sub().local_set(b_len);
        i.br(0).end().end();
        i.i64_const(0).return_();
        i.end();
    }

    stdin_take_arm(&mut i, park, (g_plen, g_ppos, g_stdin), f_reserve, (op, a_len));

    i.local_get(op).i32_const(32).i32_eq().if_(BlockType::Empty);
    i.local_get(b_len).call(f_reserve);
    i.local_get(b_len).i64_extend_i32_u();
    i.i32_const((park + RET) as i32);
    i.call(I_RANDOM);
    i.i32_const((park + RET) as i32).i32_load(mem(0)).global_set(g_ppos);
    i.i32_const((park + RET) as i32).i32_load(mem(4)).global_set(g_plen);
    i.global_get(g_plen).i64_extend_i32_u().return_();
    i.end();

    i.local_get(op).i32_const(34).i32_eq().if_(BlockType::Empty);
    i.i32_const((park + RET) as i32);
    i.call(I_CLOCK_NOW);
    i.i32_const((park + RET) as i32).i64_load(mem64(0));
    i.i64_const(1_000_000_000).i64_mul();
    i.i32_const((park + RET) as i32).i64_load32_u(mem(8));
    i.i64_add().return_();
    i.end();

    i.local_get(op).i32_const(60).i32_eq().if_(BlockType::Empty);
    i.call(I_MONO_NOW).return_();
    i.end();

    i.local_get(op).i32_const(74).i32_eq().if_(BlockType::Empty);
    i.i64_const(0).return_();
    i.end();

    i.local_get(op).i32_const(76).i32_eq().if_(BlockType::Empty);
    i.i64_const(0).return_();
    i.end();

    load_handle(&mut i, g_stderr, I_GET_STDERR);
    i.i32_const((park + MSG) as i32);
    i.i32_const(UNSUPPORTED_MSG.len() as i32);
    i.i32_const((park + RET) as i32);
    i.call(I_WRITE_FLUSH);
    i.i32_const(1).call(I_EXIT);
    i.unreachable();
    i.end();
    f
}

fn stdin_take_arm(
    i: &mut wasm_encoder::InstructionSink<'_>,
    park: u64,
    (g_plen, g_ppos, g_stdin): (u32, u32, u32),
    f_reserve: u32,
    (op, a_len): (u32, u32),
) {
    let (n, start, total) = (6u32, 7u32, 8u32);
    let ret = (park + RET) as i32;
    i.local_get(op).i32_const(35).i32_eq().if_(BlockType::Empty);
    i.i32_const(0).local_set(start);
    i.i32_const(0).local_set(total);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(total).local_get(a_len).i32_ge_s().br_if(1);
    i.local_get(a_len).local_get(total).i32_sub().call(f_reserve);
    load_handle(i, g_stdin, I_GET_STDIN);
    i.local_get(a_len).local_get(total).i32_sub().i64_extend_i32_u();
    i.i32_const(ret);
    i.call(I_BLOCKING_READ);
    i.i32_const(ret).i32_load(mem(0)).br_if(1);
    i.i32_const(ret).i32_load(mem(8)).local_tee(n).i32_eqz().br_if(1);
    i.local_get(total).i32_eqz().if_(BlockType::Empty);
    i.i32_const(ret).i32_load(mem(4)).local_set(start);
    i.end();
    i.local_get(start).local_get(total).i32_add();
    i.i32_const(ret).i32_load(mem(4));
    i.local_get(n).memory_copy(0, 0);
    i.local_get(total).local_get(n).i32_add().local_set(total);
    i.br(0);
    i.end().end();
    i.local_get(start).global_set(g_ppos);
    i.local_get(total).global_set(g_plen);
    i.local_get(total).i64_extend_i32_u().return_();
    i.end();
}

fn shim_host_read(g_plen: u32, g_ppos: u32) -> Function {
    let mut f = Function::new([]);
    let mut i = f.instructions();
    i.local_get(0);
    i.global_get(g_ppos);
    i.global_get(g_plen);
    i.memory_copy(0, 0);
    i.end();
    f
}

fn shim_run(main_index: u32) -> Function {
    let mut f = Function::new([]);
    let mut i = f.instructions();
    i.call(main_index);
    i.i32_const(0);
    i.end();
    f
}
