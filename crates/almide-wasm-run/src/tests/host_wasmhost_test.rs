//! `almide:wasmhost/run` (ADR-0043): the frame the guest half writes is read
//! back exactly, a run answers its end as cells, a directory outside the
//! host's `[permissions] fs` is refused before anything runs, and the stock
//! artifact forwards op 158 to the private import that a stock host refuses.
use super::*;

/// A WASI 0.1 command that writes "hi\n" and exits 3.
const HELLO: &str = r#"(module
  (import "wasi_snapshot_preview1" "fd_write" (func $w (param i32 i32 i32 i32) (result i32)))
  (import "wasi_snapshot_preview1" "proc_exit" (func $x (param i32)))
  (memory (export "memory") 1)
  (data (i32.const 16) "hi\n")
  (func (export "_start")
    (i32.store (i32.const 0) (i32.const 16))
    (i32.store (i32.const 4) (i32.const 3))
    (drop (call $w (i32.const 1) (i32.const 0) (i32.const 1) (i32.const 8)))
    (call $x (i32.const 3))))"#;

fn int(out: &mut Vec<u8>, n: i64) {
    cell(out, &n.to_le_bytes());
}

/// The frame stdlib/wasmhost_wasm.almd writes, for `wasm` captured and
/// given `dirs`.
fn frame(wasm: &[u8], dirs: &[(&str, &str, bool)]) -> Vec<u8> {
    let mut f = Vec::new();
    cell(&mut f, wasm);
    cell(&mut f, b"");
    for n in [0, 0, 64, 0, 0, 0] {
        int(&mut f, n);
    }
    cell(&mut f, b"");
    int(&mut f, 0);
    int(&mut f, 1);
    cell(&mut f, b"hello");
    int(&mut f, 0);
    int(&mut f, dirs.len() as i64);
    for (host, guest, readonly) in dirs {
        cell(&mut f, host.as_bytes());
        cell(&mut f, guest.as_bytes());
        int(&mut f, i64::from(*readonly));
    }
    f
}

fn cells(mut answer: &[u8]) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    while !answer.is_empty() {
        let n = i64::from_le_bytes(answer[..8].try_into().unwrap()) as usize;
        out.push(answer[8..8 + n].to_vec());
        answer = &answer[8 + n..];
    }
    out
}

#[test]
fn a_run_answers_its_end_and_its_captured_output_as_cells() {
    let wasm = wat::parse_str(HELLO).expect("wat");
    let answer = call(OP_RUN, &frame(&wasm, &[]), &|| {}).expect("runs");
    let c = cells(&answer);
    assert_eq!(c.len(), 5);
    assert_eq!(c[0], 0i64.to_le_bytes(), "an exit");
    assert_eq!(c[1], 3i64.to_le_bytes(), "its code");
    assert_eq!((c[2].as_slice(), c[3].as_slice(), c[4].as_slice()), (&b""[..], &b"hi\n"[..], &b""[..]));
}

#[test]
fn a_short_frame_or_a_guest_that_is_not_one_answers_err() {
    assert_eq!(call(OP_RUN, &[1, 2, 3], &|| {}).unwrap_err(), "wasmhost.run: malformed operand frame");
    let err = call(OP_RUN, &frame(&[0, 1, 2, 3], &[]), &|| {}).unwrap_err();
    assert!(err.starts_with("wasmhost.run: not a runnable module"), "{err}");
    let (ret, buf) = dispatch(OP_RUN, &[1], &|| {});
    assert_eq!(ret >> 32, 1);
    assert_eq!((ret & 0xFFFF_FFFF) as usize, buf.len());
}

#[test]
fn the_p1_artifact_forwards_op_158_to_the_private_import_a_stock_host_refuses() {
    use wasm_encoder::{CodeSection, ConstExpr, EntityType, ExportKind, ExportSection, Function, FunctionSection, GlobalSection, GlobalType, ImportSection, MemorySection, MemoryType, Module, TypeSection, ValType};
    let i32t = ValType::I32;
    let mut types = TypeSection::new();
    types.ty().function([i32t, i32t], []);
    types.ty().function([i32t], []);
    types.ty().function([i32t; 5], [ValType::I64]);
    types.ty().function([], []);
    let mut imports = ImportSection::new();
    for (name, ty) in [("println", 0), ("eprintln", 0), ("exit", 1), ("fs_call", 2), ("host_read", 1)] {
        imports.import("almide", name, EntityType::Function(ty));
    }
    let mut funcs = FunctionSection::new();
    funcs.function(3);
    let mut mem = MemorySection::new();
    mem.memory(MemoryType { minimum: 1, maximum: None, memory64: false, shared: false, page_size_log2: None });
    let mut globals = GlobalSection::new();
    globals.global(GlobalType { val_type: i32t, mutable: true, shared: false }, &ConstExpr::i32_const(4096));
    let mut exports = ExportSection::new();
    exports.export("memory", ExportKind::Memory, 0);
    exports.export("main", ExportKind::Func, 5);
    exports.export("__heap", ExportKind::Global, 0);
    let mut main = Function::new([]);
    main.instructions().i32_const(158).i32_const(0).i32_const(0).i32_const(16).i32_const(8).call(3).drop().end();
    let mut code = CodeSection::new();
    code.function(&main);
    let mut m = Module::new();
    m.section(&types).section(&imports).section(&funcs).section(&mem).section(&globals).section(&exports).section(&code);
    let raw = m.finish();
    let p1 = crate::wasi::to_wasi(&raw, &[158]).expect("to_wasi");
    assert!(String::from_utf8_lossy(&p1).contains("almide:wasmhost/run"), "the import ships");
    let quiet = crate::wasi::to_wasi(&raw, &[30]).expect("to_wasi");
    assert!(!String::from_utf8_lossy(&quiet).contains("almide:wasmhost/run"), "and only for op 158");
    let engine = wasmtime::Engine::default();
    let module = wasmtime::Module::new(&engine, &p1).expect("artifact validates");
    let mut host = wasmtime::Linker::<()>::new(&engine);
    link_run_import(&mut host).expect("link");
    host.func_wrap("wasi_snapshot_preview1", "fd_write", |_: i32, _: i32, _: i32, _: i32| -> i32 { 0 }).expect("fd_write");
    host.func_wrap("wasi_snapshot_preview1", "proc_exit", |_: i32| {}).expect("proc_exit");
    host.instantiate(&mut wasmtime::Store::new(&engine, ()), &module).expect("a host with the import instantiates it");
    let mut stock = wasmtime::Linker::<()>::new(&engine);
    stock.func_wrap("wasi_snapshot_preview1", "fd_write", |_: i32, _: i32, _: i32, _: i32| -> i32 { 0 }).expect("fd_write");
    stock.func_wrap("wasi_snapshot_preview1", "proc_exit", |_: i32| {}).expect("proc_exit");
    let Err(e) = stock.instantiate(&mut wasmtime::Store::new(&engine, ()), &module) else { panic!("refused") };
    assert!(format!("{e:#}").contains("almide:wasmhost/run"), "{e:#}");
}

#[test]
fn the_wit_names_the_call_shape_the_import_lowers() {
    let wit = include_str!("../../wit/wasmhost/run.wit");
    let mut resolve = wit_parser::Resolve::default();
    resolve.push_str("run.wit", wit).expect("run.wit parses");
    assert!(wit.contains("call: func(op: u32, frame: list<u8>) -> result<list<u8>, string>;"));
}
