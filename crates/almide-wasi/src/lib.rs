//! `to_wasi` (#1588): rewrite an emitted almide module into a
//! self-sufficient WASI preview-1 command that runs on STOCK runtimes
//! (`wasmtime run mod.wasm`, wasmer, browsers with a p1 shim) — no
//! bespoke host.
//!
//! The transform is a POST-PASS, so the emitter and its verified
//! envelope stay untouched:
//!   - the 5 `almide.*` imports are replaced by 5 WASI imports
//!     (fd_write / proc_exit / random_get / clock_time_get / fd_read),
//!     plus the environ/args quartet ONLY when the module's emitted op
//!     set reaches it (below); every non-import index shifts by the
//!     import delta, and the element section re-encodes through the
//!     same Remap (#1716). A final pass (`prune.rs`, #3114, #3136) then
//!     drops every function no export reaches — the emitter's unreached
//!     helper slots and the shims nothing calls — and the imports, globals
//!     and types only dead code named: hello, world keeps fd_write alone;
//!   - every call to an old import retargets to one of 5 appended SHIM
//!     functions implementing the almide host contract over WASI;
//!   - one PARK span is appended to linear memory for iovecs, the
//!     stdin/entropy buffer (grown on demand), the unsupported-op
//!     message and the env overlay log; globals carry the park length
//!     and capacity (and the overlay length, when an env service ships).
//!
//! Supported host surface (the non-host-variant corpus): console
//! output (println/eprintln/io.print/io.write), exit codes, stdin
//! read-to-end, entropy, the wall clock, and — through the spliced fs
//! service (`fs_service.rs`, #2742) — the fs ops with `env.os` /
//! `fs.temp_dir` / `env.cwd`. Other ops (process, http) take the
//! DEFINED refusal: a named message on stderr + exit 1 — never a silent
//! wrong answer (the target-availability doctrine, #1423).
//!
//! The env/args SERVICES are reachability-gated (#1841, the #1712
//! discipline applied to the transform): `env.get` (op 26) ships the
//! environ pair of imports + its scan shim, `env.set` (op 37) its
//! overlay-append shim, `env.args` (op 29) the args
//! pair of imports + its frames shim — each only when the emitted op
//! set names the op. A hello-world artifact carries none of them
//! (two imports, five shims), and an op that never reached the module
//! cannot be called, so the gate is a selection over the op table the
//! build path already audits against `P1_SERVED_OPS`, not an analysis.
//! The fs service rides the same gate: it ships when an fs op is in the
//! set, with its own page past the park and only the functions and WASI
//! imports the ops present reach.

use wasm_encoder::reencode::{Reencode, RoundtripReencoder};
use wasm_encoder::{
    BlockType, CodeSection, ConstExpr, DataSection, ElementSection, EntityType, ExportKind,
    ExportSection, Function, FunctionSection, GlobalSection, GlobalType, ImportSection, MemArg,
    MemorySection, MemoryType, Module, TableSection, TypeSection, ValType,
};
use wasmparser::{Parser, Payload};

/// The host ops `shim_fs_call` SERVES on a stock WASI runtime. The build
/// path audits an artifact's emitted op set against this before shipping
/// (an unserved op = a runtime refusal on a runtime the developer never
/// ran — the env.set lesson): extend the shim and this list TOGETHER.
pub const P1_SERVED_OPS: &[i32] = &[
    1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28,
    29, 30, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 51, 52, 60, 61, 62, 63, 64, 73,
    66,
    164,
    171, 172,
    77,
    74,
    76,
    80, 81, 82, 83, 84, 85, 86, 87, 88, 89, 90,
    146, 147, 148, 149, 150, 151,
    120, 121, 122, 123, 124, 125,
];

pub mod env_overlay;
pub mod fs_service;
mod limit;
mod proc_service;
mod prune;
pub mod race;
mod services;
use limit::Limit;
pub use services::P1Services;
pub use proc_service::{is_proc_op, LIMIT_CASE, proc_case, proc_op_of_case, wants_proc, PROC_CHILD_OPS, PROC_OPS};
pub use fs_service::{fs_op_name, FS_SERVICE_OPS};
/// The last pass every shipped form runs (p1 here, p2/p3 in almide-wasm-run).
pub use prune::prune;

pub const UNSUPPORTED_MSG: &[u8] = b"Error: host op unsupported in the WASI build\n";
/// C-197's line, for the shim-side stagings that ask the machine for pages
/// (#2120). The guest allocator prints the same words from its own path.
pub const OOM_MSG: &[u8] = b"Error: out of memory\n";
/// C-350's preview-1 wall (#2780): `proc_exit` on a stock runtime traps on
/// 126 and above, so the exit shim refuses that band with this line. The IR
/// rewrite the incumbent renderer takes prints the same words
/// (`almide_ir::exit_code::PREVIEW1_WALL_MSG`, held equal by
/// `tests/exit_code_range_test.rs`).
pub const EXIT_WALL_MSG: &[u8] = b"Error: a WASI preview-1 build cannot exit with a code in 126..=255\n";
/// The first code the wall refuses.
pub const EXIT_WALL_FROM: i32 = 126;
pub const IOV: u64 = 0;
pub const NREAD: u64 = 16;
pub const NL: u64 = 24;
pub const MSG: u64 = 64;
/// The second message slot, clear of MSG's text and below DATA.
pub const MSG2: u64 = 256;
/// The third: the shim-side out-of-memory line.
pub const MSG3: u64 = 384;
/// The fourth: the exit shim's preview-1 wall line.
pub const MSG4: u64 = 512;
const _: () = assert!(MSG3 + OOM_MSG.len() as u64 <= MSG4 && MSG4 + EXIT_WALL_MSG.len() as u64 <= DATA);
pub const DATA: u64 = 1024;
/// The env.set overlay log's first buffer (#1716, `env_overlay.rs`):
/// [klen u32][vlen u32][key][val] entries, one per name. Its page sits above
/// the staging span the other ops use; a log that outgrows it moves to the
/// heap.
pub const OVL: u64 = 4 * 65536;
const _: () = assert!((OVL - DATA) as i64 == almide_wasm::WASI_STAGING_ROOM);
const _: () = assert!(OVL + env_overlay::OVERLAY_BYTES == PARK_SPAN);
/// The park span: five pages carved out at the original heap base — four
/// for iovecs/messages/stdin, one for the env overlay log.
pub const PARK_SPAN: u64 = 5 * 65536;

pub struct Remap {
    pub shim_base: u32,
    /// How far NON-import function indices move (0 for the p1 build — it
    /// keeps the import count at five; the p2 build imports eight, so
    /// every original index >= 5 shifts by three).
    pub shift: u32,
}

impl Reencode for Remap {
    type Error = std::convert::Infallible;
    fn function_index(&mut self, func: u32) -> Result<u32, wasm_encoder::reencode::Error<Self::Error>> {
        Ok(if func < 5 { self.shim_base + func } else { func + self.shift })
    }
}

pub fn mem(offset: u64) -> MemArg {
    MemArg { offset, align: 2, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None }
}

pub fn mem8(offset: u64) -> MemArg {
    MemArg { offset, align: 0, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None }
}

/// Find a function type's index, or append it.
pub fn type_index(
    types: &mut Vec<(Vec<ValType>, Vec<ValType>)>,
    params: &[ValType],
    results: &[ValType],
) -> u32 {
    if let Some(i) = types.iter().position(|(p, r)| p == params && r == results) {
        return i as u32;
    }
    types.push((params.to_vec(), results.to_vec()));
    types.len() as u32 - 1
}

/// Everything `to_wasi` needs out of the source module, in one parse pass.
pub struct Parsed<'a> {
    pub types: Vec<(Vec<ValType>, Vec<ValType>)>,
    pub func_types: Vec<u32>,
    pub tables: TableSection,
    pub old_mem_min: u64,
    /// The source module's declared memory MAXIMUM (the #1729 heap-cap,
    /// baked by the structural emitter) — carried through the transform,
    /// widened by the PARK_SPAN pages this shim appends.
    pub old_mem_max: Option<u64>,
    /// The memories after the first (a placed Buf's, #5598), carried
    /// through unchanged.
    pub more_memories: Vec<MemoryType>,
    pub parsed_globals: Vec<(GlobalType, Option<i32>, Option<i64>, Option<u64>)>,
    pub global_count: u32,
    pub heap_global: Option<u32>,
    /// Raw export rows — Func indices are ORIGINAL and must be shifted by
    /// the transform's import delta when rebuilt (#1716).
    pub exports: Vec<(String, ExportKind, u32)>,
    pub main_index: Option<u32>,
    /// Raw element segments: each transform re-encodes them through its
    /// own `Remap`, so funcref table entries shift with the import count
    /// (the #1688 silent-corruption class — a verbatim roundtrip under a
    /// nonzero shift retargets every closure).
    pub elements: Vec<wasmparser::Element<'a>>,
    /// Function imports past the five `almide.*` ones — the program's
    /// `@extern(wasm, module, name)` declarations (#2275), carried through
    /// verbatim behind the WASI imports: `(module, name, type index)`.
    pub foreign_imports: Vec<(String, String, u32)>,
    pub data: DataSection,
    pub bodies: Vec<wasmparser::FunctionBody<'a>>,
}

fn parse_global(
    g: wasmparser::Global<'_>,
) -> anyhow::Result<(GlobalType, Option<i32>, Option<i64>, Option<u64>)> {
    let mut init_i32: Option<i32> = None;
    let mut init_i64: Option<i64> = None;
    let mut init_f64: Option<u64> = None;
    for opr in g.init_expr.get_operators_reader() {
        match opr? {
            wasmparser::Operator::I32Const { value } => init_i32 = Some(value),
            wasmparser::Operator::I64Const { value } => init_i64 = Some(value),
            wasmparser::Operator::F64Const { value } => init_f64 = Some(value.bits()),
            wasmparser::Operator::End => {}
            other => anyhow::bail!("non-const global init {other:?}"),
        }
    }
    let gt = GlobalType {
        val_type: RoundtripReencoder.val_type(g.ty.content_type).expect("valtype"),
        mutable: g.ty.mutable,
        shared: g.ty.shared,
    };
    Ok((gt, init_i32, init_i64, init_f64))
}

fn parse_export(e: wasmparser::Export<'_>, p: &mut Parsed<'_>) -> anyhow::Result<()> {
    let kind = match e.kind {
        wasmparser::ExternalKind::Func => {
            if e.name == "main" {
                p.main_index = Some(e.index);
            }
            ExportKind::Func
        }
        wasmparser::ExternalKind::Memory => ExportKind::Memory,
        wasmparser::ExternalKind::Global => {
            if e.name == "__heap" {
                p.heap_global = Some(e.index);
            }
            ExportKind::Global
        }
        wasmparser::ExternalKind::Table => ExportKind::Table,
        wasmparser::ExternalKind::Tag => ExportKind::Tag,
        other => anyhow::bail!("unexpected export kind {other:?}"),
    };
    p.exports.push((e.name.to_string(), kind, e.index));
    Ok(())
}

pub fn parse_module(bytes: &[u8]) -> anyhow::Result<Parsed<'_>> {
    let mut p = Parsed {
        types: Vec::new(),
        func_types: Vec::new(),
        tables: TableSection::new(),
        old_mem_min: 0,
        old_mem_max: None,
        more_memories: Vec::new(),
        parsed_globals: Vec::new(),
        global_count: 0,
        heap_global: None,
        exports: Vec::new(),
        main_index: None,
        elements: Vec::new(),
        foreign_imports: Vec::new(),
        data: DataSection::new(),
        bodies: Vec::new(),
    };
    for payload in Parser::new(0).parse_all(bytes) {
        match payload? {
            Payload::TypeSection(r) => {
                for t in r.into_iter_err_on_gc_types() {
                    let ft = t?;
                    let conv = |v: &[wasmparser::ValType]| -> Vec<ValType> {
                        v.iter()
                            .map(|x| RoundtripReencoder.val_type(*x).expect("core valtype"))
                            .collect()
                    };
                    p.types.push((conv(ft.params()), conv(ft.results())));
                }
            }
            Payload::ImportSection(r) => {
                for i in r.into_imports() {
                    let i = i?;
                    if let wasmparser::TypeRef::Func(ti) = i.ty
                        && i.module != "almide"
                    {
                        p.foreign_imports.push((i.module.to_string(), i.name.to_string(), ti));
                    }
                }
            }
            Payload::FunctionSection(r) => {
                for ti in r {
                    p.func_types.push(ti?);
                }
            }
            Payload::TableSection(r) => {
                for t in r {
                    let t = t?;
                    p.tables.table(RoundtripReencoder.table_type(t.ty).expect("table type"));
                }
            }
            Payload::MemorySection(r) => {
                for (k, m) in r.into_iter().enumerate() {
                    let m = m?;
                    if k == 0 {
                        p.old_mem_min = m.initial;
                        p.old_mem_max = m.maximum;
                    } else {
                        p.more_memories.push(MemoryType {
                            minimum: m.initial,
                            maximum: m.maximum,
                            memory64: m.memory64,
                            shared: m.shared,
                            page_size_log2: m.page_size_log2,
                        });
                    }
                }
            }
            Payload::GlobalSection(r) => {
                for g in r {
                    p.parsed_globals.push(parse_global(g?)?);
                    p.global_count += 1;
                }
            }
            Payload::ExportSection(r) => {
                for e in r {
                    parse_export(e?, &mut p)?;
                }
            }
            Payload::ElementSection(r) => {
                for e in r {
                    p.elements.push(e?);
                }
            }
            Payload::DataSection(r) => {
                let mut re = RoundtripReencoder;
                for d in r {
                    re.parse_data(&mut p.data, d?).expect("data");
                }
            }
            Payload::CodeSectionEntry(b) => p.bodies.push(b),
            _ => {}
        }
    }
    Ok(p)
}

fn exit_can_exceed_preview1(bodies: &[wasmparser::FunctionBody<'_>]) -> anyhow::Result<bool> {
    use wasmparser::Operator as Op;
    const ALMIDE_EXIT: u32 = 2;
    let in_range = |c: i64| (0..i64::from(EXIT_WALL_FROM)).contains(&c);
    for b in bodies {
        let mut top: Option<(i64, bool)> = None;
        for op in b.get_operators_reader()? {
            top = match op? {
                Op::Call { function_index } if function_index == ALMIDE_EXIT => {
                    if !matches!(top, Some((c, false)) if in_range(c)) {
                        return Ok(true);
                    }
                    None
                }
                Op::I32Const { value } => Some((i64::from(value), false)),
                Op::I64Const { value } => Some((value, true)),
                Op::I32WrapI64 => match top {
                    Some((c, true)) if in_range(c) => Some((c, false)),
                    _ => None,
                },
                _ => None,
            };
        }
    }
    Ok(false)
}

pub fn to_wasi(bytes: &[u8], host_ops: &[i32]) -> anyhow::Result<Vec<u8>> {
    to_wasi_mapped(bytes, host_ops).map(|(out, _)| out)
}

/// [`to_wasi`] plus, per defined function of `bytes` (in order), the
/// position of the defined function it became (`None`: pruned) — what a
/// debug build's line table (#1315) follows its functions by.
pub fn to_wasi_mapped(bytes: &[u8], host_ops: &[i32]) -> anyhow::Result<(Vec<u8>, Vec<Option<u32>>)> {
    let services = P1Services::from_ops(host_ops);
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
        exports: export_rows,
        main_index,
        elements,
        foreign_imports,
        mut data,
        bodies,
    } = parsed;
    let main_index = main_index.ok_or_else(|| anyhow::anyhow!("no main export"))?;
    let heap_global = heap_global.ok_or_else(|| anyhow::anyhow!("no __heap export"))?;
    let heap_init = parsed_globals[heap_global as usize]
        .1
        .ok_or_else(|| anyhow::anyhow!("__heap init not i32"))? as u32 as u64;
    let park: u64 = heap_init;
    let fs = fs_service::FsSplice::plan(host_ops, (park + PARK_SPAN) as u32, services.environ())?;
    let fs_span: u64 = fs.as_ref().map_or(0, |_| fs_service::FS_PAGE);
    let limited = host_ops.iter().any(|op| almide_wasm::host_ops::WAIT_LIMIT.contains(op));
    let limited_stdin = limited && host_ops.contains(&35);
    let shift: u32 = services.extra_imports() + u32::from(limited_stdin) + fs.as_ref().map_or(0, fs_service::FsSplice::fresh_imports);
    let imports_count: u32 = 5 + shift + foreign_imports.len() as u32;
    let shim_base = imports_count + func_types.len() as u32;
    let g_plen = global_count;
    let g_ppos = (services.stages_outside_park() || host_ops.contains(&35)).then_some(global_count + 1);
    let g_ovl = (services.env_get || services.env_set || services.env_vars).then(|| {
        let g = global_count + 1 + u32::from(g_ppos.is_some());
        env_overlay::OverlayLog { g_len: g, g_base: g + 1, g_cap: g + 2 }
    });
    let mut globals = GlobalSection::new();
    for (idx, (gt, i32v, i64v, f64v)) in parsed_globals.iter().enumerate() {
        let init = if idx as u32 == heap_global {
            ConstExpr::i32_const((heap_init + PARK_SPAN + fs_span) as i32)
        } else if let Some(v) = i32v {
            ConstExpr::i32_const(*v)
        } else if let Some(v) = i64v {
            ConstExpr::i64_const(*v)
        } else {
            ConstExpr::f64_const(f64::from_bits(f64v.expect("global init")).into())
        };
        globals.global(*gt, &init);
    }

    let t_fd_rw = type_index(
        &mut types,
        &[ValType::I32, ValType::I32, ValType::I32, ValType::I32],
        &[ValType::I32],
    );
    let t_exit = type_index(&mut types, &[ValType::I32], &[]);
    let t_random = type_index(&mut types, &[ValType::I32, ValType::I32], &[ValType::I32]);
    let t_clock =
        type_index(&mut types, &[ValType::I32, ValType::I64, ValType::I32], &[ValType::I32]);
    let t_print = type_index(&mut types, &[ValType::I32, ValType::I32], &[]);
    let t_fs = type_index(&mut types, &[ValType::I32; 5], &[ValType::I64]);
    let t_read = type_index(&mut types, &[ValType::I32], &[]);
    let t_proc = services.proc.then(|| type_index(&mut types, &[ValType::I32; 6], &[]));
    let raced = race::races(host_ops);
    let race_types = raced.then(|| race::Race::declare(&mut types, t_fs));
    let t_realloc = (services.realloc() || limited_stdin || raced).then(|| type_index(&mut types, &[ValType::I32; 4], &[ValType::I32]));
    let fs_types = fs.as_ref().map(|f| f.register_types(&mut types));

    let mut type_sec = TypeSection::new();
    for (p, r) in &types {
        type_sec.ty().function(p.iter().copied(), r.iter().copied());
    }

    let mut imports = ImportSection::new();
    const W: &str = "wasi_snapshot_preview1";
    imports.import(W, "fd_write", EntityType::Function(t_fd_rw));
    imports.import(W, "proc_exit", EntityType::Function(t_exit));
    imports.import(W, "random_get", EntityType::Function(t_random));
    imports.import(W, "clock_time_get", EntityType::Function(t_clock));
    imports.import(W, "fd_read", EntityType::Function(t_fd_rw));
    let mut next_import = 5u32;
    let environ_imports = services.environ().then(|| {
        imports.import(W, "environ_sizes_get", EntityType::Function(t_random));
        imports.import(W, "environ_get", EntityType::Function(t_random));
        next_import += 2;
        (next_import - 2, next_import - 1)
    });
    let args_imports = services.args.then(|| {
        imports.import(W, "args_sizes_get", EntityType::Function(t_random));
        imports.import(W, "args_get", EntityType::Function(t_random));
        next_import += 2;
        (next_import - 2, next_import - 1)
    });
    let fs_import_at = fs.as_ref().zip(fs_types.as_ref()).map(|(f, t)| f.import(&mut imports, t, &mut next_import, environ_imports));
    let proc_import = t_proc.map(|t_call| {
        imports.import("almide:process/spawn", "call", EntityType::Function(t_call));
        next_import += 1;
        next_import - 1
    });
    let poll_import = limited_stdin.then(|| {
        imports.import(W, "poll_oneoff", EntityType::Function(t_fd_rw));
        next_import += 1;
        next_import - 1
    });
    for (module, name, ti) in &foreign_imports {
        imports.import(module, name, EntityType::Function(*ti));
        next_import += 1;
    }
    debug_assert_eq!(next_import, imports_count);

    let mut functions = FunctionSection::new();
    for ti in &func_types {
        functions.function(*ti);
    }
    for ti in [t_print, t_print, t_exit, t_fs, t_read] {
        functions.function(ti);
    }
    let mut next_shim = shim_base + 5;
    let mut service_slot = |present: bool| {
        present.then(|| {
            functions.function(t_fs);
            next_shim += 1;
            next_shim - 1
        })
    };
    let f_env_get = service_slot(services.env_get);
    let f_env_set = service_slot(services.env_set);
    let f_args = service_slot(services.args);
    let f_env_vars = service_slot(services.env_vars);
    let f_proc = service_slot(services.proc);
    let f_realloc = t_realloc.map(|t_realloc| {
        functions.function(t_realloc);
        next_shim += 1;
        next_shim - 1
    });
    let race_first = next_shim;
    let fs_first = next_shim + race_types.map_or(0, |types| {
        race::Race::functions(&mut functions, types);
        race::Race::FUNCTIONS
    });
    let f_fs = fs.as_ref().zip(fs_types.as_ref()).map(|(f, t)| f.declare(&mut functions, t, fs_first));
    let forward: Vec<(i32, u32)> = [(26, f_env_get), (37, f_env_set), (29, f_args), (77, f_env_vars)]
        .into_iter()
        .filter_map(|(c, t)| t.map(|t| (c, t)))
        .chain(f_proc.into_iter().flat_map(|t| PROC_OPS.chain(PROC_CHILD_OPS).filter(|op| host_ops.contains(op)).map(move |op| (op, t))))
        .chain(fs.as_ref().zip(f_fs).map(|(f, d)| f.forward(d)).unwrap_or_default())
        .collect();

    let mut memories = MemorySection::new();
    memories.memory(MemoryType {
        minimum: old_mem_min + (PARK_SPAN + fs_span) / 65536,
        maximum: old_mem_max.map(|m| m.max(old_mem_min) + (PARK_SPAN + fs_span) / 65536),
        memory64: false,
        shared: false,
        page_size_log2: None,
    });
    for m in more_memories {
        memories.memory(m);
    }

    globals.global(
        GlobalType { val_type: ValType::I32, mutable: true, shared: false },
        &ConstExpr::i32_const(0),
    );
    if g_ppos.is_some() {
        globals.global(
            GlobalType { val_type: ValType::I32, mutable: true, shared: false },
            &ConstExpr::i32_const((park + DATA) as i32),
        );
    }
    if g_ovl.is_some() {
        for init in [0, (park + OVL) as i32, env_overlay::OVERLAY_BYTES as i32] {
            globals.global(GlobalType { val_type: ValType::I32, mutable: true, shared: false }, &ConstExpr::i32_const(init));
        }
    }
    let g_limit = global_count + 1 + u32::from(g_ppos.is_some()) + 3 * u32::from(g_ovl.is_some());
    let limit = limited.then(|| Limit {
        g_limit,
        back: poll_import.zip(f_realloc).map(|(i_poll, f_alloc)| limit::Back {
            g_limit, g_buf: g_limit + 1, g_cap: g_limit + 2, g_len: g_limit + 3, g_at: g_limit + 4, g_mark: g_limit + 5, f_alloc, i_poll,
        }),
        proc: proc_import.map(|i_call| (i_call, proc_service::LIMIT_CASE)),
    });
    let race = f_realloc.filter(|_| raced).map(|f_alloc| race::Race {
        globals: g_limit + limit.map_or(0, Limit::globals),
        functions: race_first,
        f_alloc,
        f_print: [shim_base, shim_base + 1],
        f_call: shim_base + 3,
    });
    let fs_first_global = g_limit + race.map_or(0, |_| race::Race::GLOBALS) + limit.map_or(0, Limit::globals);
    limit.iter().for_each(|l| l.emit_globals(&mut globals));
    race.iter().for_each(|_| race::Race::emit_globals(&mut globals));
    fs.iter().for_each(|f| f.emit_globals(&mut globals));

    let mut exports = ExportSection::new();
    // The chunk functions and their allocator are called by the embedded host
    // alone (op 74 answers 0 here), so neither is a name of this artifact.
    let site = |name: &str| name.starts_with(almide_wasm::fan_shape::SITE_PREFIX) || name == almide_wasm::fan_shape::RELEASE_EXPORT;
    let lent = export_rows.iter().any(|(n, ..)| site(n)) && !export_rows.iter().any(|(n, ..)| n == almide_wasm::host_exports::RELEASE_EXPORT);
    for (name, kind, idx) in export_rows.iter().filter(|(n, ..)| !site(n) && !(lent && n == almide_wasm::host_exports::ALLOC_EXPORT)) {
        let idx = if *kind == ExportKind::Func { *idx + shift } else { *idx };
        exports.export(name, *kind, idx);
    }
    exports.export(almide_wasm::host_exports::START_EXPORT, ExportKind::Func, main_index + shift);
    f_realloc.filter(|_| services.realloc()).into_iter().for_each(|f| {
        exports.export(almide_wasm::host_exports::REALLOC_EXPORT, ExportKind::Func, f);
    });

    let mut code = CodeSection::new();
    let mut remap = Remap { shim_base, shift };
    let exit_wall = exit_can_exceed_preview1(&bodies)?;
    for b in bodies {
        code.function(&reencode_body(&b, &mut remap, race.map_or(1, |_| shim_base + 2))?);
    }
    code.function(&shim_print(1, park, race));
    code.function(&shim_print(2, park, race));
    code.function(&shim_exit(park, exit_wall, race));
    if host_ops.is_empty() {
        let mut stub = Function::new([]);
        stub.instructions().unreachable().end();
        code.function(&stub);
        code.function(&stub);
    } else {
        code.function(&shim_fs_call(park, (g_plen, g_ppos, heap_global), &forward, host_ops, (limit, race)));
        code.function(&shim_host_read(park, g_plen, g_ppos));
    }
    if f_env_get.is_some() {
        let (i_sizes, i_get) = environ_imports.expect("env_get service imports its pair");
        code.function(&shim_env_get(park, g_plen, g_ppos.expect("env.get stages"), g_ovl.expect("env service global"), i_sizes, i_get));
    }
    if f_env_set.is_some() {
        code.function(&shim_env_set(park, g_ovl.expect("env service global"), heap_global));
    }
    if f_args.is_some() {
        let (i_sizes, i_get) = args_imports.expect("args service imports its pair");
        code.function(&shim_args(park, g_plen, g_ppos.expect("args stages"), i_sizes, i_get));
    }
    if f_env_vars.is_some() {
        let (i_sizes, i_get) = environ_imports.expect("env.vars imports the environ pair");
        let log = g_ovl.expect("env service global");
        code.function(&shim_env_vars(park, g_plen, g_ppos.expect("env.vars stages"), log, i_sizes, i_get));
    }
    f_proc.and(proc_import).into_iter().for_each(|i_call| {
        code.function(&proc_service::shim_proc(park, g_plen, g_ppos.expect("the proc service stages"), i_call));
    });
    if f_realloc.is_some() {
        code.function(&proc_service::shim_cabi_realloc(heap_global));
    }
    race.iter().for_each(|r| r.push(&mut code));
    if let (Some(f), Some(t), Some(import_at)) = (&fs, &fs_types, fs_import_at) {
        let to = fs_service::SpliceTargets {
            import_at,
            g_plen,
            g_ppos: g_ppos.expect("the fs service stages"),
            heap: heap_global,
            first_global: fs_first_global,
            first_func: fs_first,
        };
        f.emit(&mut code, &mut data, t, &to)?;
    }

    let mut element_sec = ElementSection::new();
    for e in elements {
        remap
            .parse_element(&mut element_sec, e)
            .map_err(|e| anyhow::anyhow!("element reencode: {e:?}"))?;
    }

    if !host_ops.is_empty() {
        data.active(0, &ConstExpr::i32_const((park + MSG) as i32), UNSUPPORTED_MSG.iter().copied());
    }
    if f_env_get.is_some() || f_env_set.is_some() || f_args.is_some() || f_env_vars.is_some() || host_ops.contains(&35) {
        data.active(0, &ConstExpr::i32_const((park + MSG3) as i32), OOM_MSG.iter().copied());
    }

    if exit_wall {
        data.active(0, &ConstExpr::i32_const((park + MSG4) as i32), EXIT_WALL_MSG.iter().copied());
    }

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
    let (out, fmap) = prune::prune_mapped(&m.finish())?;
    wasmparser::validate(&out)?;
    let kept_imports = fmap.as_ref().map_or(imports_count, |m| m[..imports_count as usize].iter().flatten().count() as u32);
    let defined = (0..func_types.len() as u32)
        .map(|d| match &fmap {
            None => Some(d),
            Some(m) => m[(imports_count + d) as usize].map(|f| f - kept_imports),
        })
        .collect();
    Ok((out, defined))
}

/// Hand-rolled body reencode: call indices remap through the shims, and
/// every `unreachable` gets a `proc_exit(1)` injected in front — the
/// almide host CONTRACT maps any trap to exit 1 (W-7's semantic-abort/
/// engine-fault split), and a stock WASI runtime would otherwise surface
/// 128+SIGABRT. The trailing `unreachable` stays for stack-polymorphic
/// validity.
pub fn reencode_body(b: &wasmparser::FunctionBody<'_>, remap: &mut Remap, exit_fn: u32) -> anyhow::Result<Function> {
    let locals: Vec<(u32, ValType)> = b
        .get_locals_reader()?
        .into_iter()
        .map(|l| {
            let (n, ty) = l.expect("local");
            (n, RoundtripReencoder.val_type(ty).expect("valtype"))
        })
        .collect();
    let mut f = Function::new(locals);
    for op in b.get_operators_reader()? {
        let op = op?;
        if matches!(op, wasmparser::Operator::Unreachable) {
            f.instructions().i32_const(1).call(exit_fn);
        }
        let inst = remap.instruction(op).expect("instruction reencode");
        f.instruction(&inst);
    }
    Ok(f)
}

include!("wasi_shims.rs");
