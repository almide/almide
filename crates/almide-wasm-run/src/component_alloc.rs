use wasm_encoder::{BlockType, Function, ValType};

pub(crate) fn shim_reserve(
    heap_global: u32,
    f_eprintln: u32,
    i_exit: u32,
    msg: u32,
    msg_len: usize,
) -> Function {
    let need = 0u32;
    let head = 1u32;
    let mut f = Function::new([(1, ValType::I32)]);
    let mut i = f.instructions();
    i.global_get(heap_global).i32_const(7).i32_add().i32_const(-8).i32_and();
    i.local_set(head);
    i.local_get(need);
    i.memory_size(0).i32_const(16).i32_shl().local_get(head).i32_sub();
    i.i32_gt_u();
    i.if_(BlockType::Empty);
    i.local_get(need).i32_const(0xFFFF).i32_add().i32_const(16).i32_shr_u();
    i.memory_grow(0);
    i.i32_const(-1).i32_eq();
    i.if_(BlockType::Empty);
    i.i32_const(msg as i32).i32_const(msg_len as i32).call(f_eprintln);
    i.i32_const(1).call(i_exit);
    i.unreachable();
    i.end();
    i.end();
    i.end();
    f
}

pub(crate) fn shim_realloc_checked(f_reserve: u32, f_realloc: u32) -> Function {
    let mut f = Function::new([]);
    let mut i = f.instructions();
    i.local_get(3).call(f_reserve);
    i.local_get(0).local_get(1).local_get(2).local_get(3);
    i.call(f_realloc);
    i.end();
    f
}

pub(crate) fn shim_cabi_realloc(heap_global: u32) -> Function {
    let (old_ptr, old_size, _align, new_size) = (0u32, 1u32, 2u32, 3u32);
    let result = 4u32;
    let mut f = Function::new([(1, ValType::I32)]);
    let mut i = f.instructions();
    i.local_get(old_ptr);
    i.global_get(heap_global).i32_const(7).i32_add().i32_const(-8).i32_and();
    i.local_get(old_ptr).i32_const(0).i32_ne();
    i.local_get(old_ptr).local_get(old_size).i32_add().global_get(heap_global).i32_eq();
    i.i32_and();
    i.select();
    i.local_set(result);
    i.local_get(result).local_get(new_size).i32_add();
    i.memory_size(0).i32_const(16).i32_shl();
    i.i32_gt_u();
    i.if_(BlockType::Empty);
    i.local_get(new_size).i32_const(0xFFFF).i32_add().i32_const(16).i32_shr_u();
    i.memory_grow(0);
    i.i32_const(-1).i32_eq();
    i.if_(BlockType::Empty);
    i.unreachable();
    i.end();
    i.end();
    i.local_get(result).local_get(new_size).i32_add().global_set(heap_global);
    i.local_get(old_ptr).i32_const(0).i32_ne();
    i.local_get(old_ptr).local_get(result).i32_ne();
    i.i32_and();
    i.if_(BlockType::Empty);
    i.local_get(result);
    i.local_get(old_ptr);
    i.local_get(old_size).local_get(new_size).i32_lt_u();
    i.if_(BlockType::Result(ValType::I32));
    i.local_get(old_size);
    i.else_();
    i.local_get(new_size);
    i.end();
    i.memory_copy(0, 0);
    i.end();
    i.local_get(result);
    i.end();
    f
}

#[cfg(test)]
mod tests {
    use super::*;
    use wasm_encoder::{
        CodeSection, ConstExpr, ExportKind, ExportSection, FunctionSection, GlobalSection,
        GlobalType, MemorySection, MemoryType, Module, TypeSection,
    };

    fn instance() -> (
        wasmtime::Store<()>,
        wasmtime::TypedFunc<(i32, i32, i32, i32), i32>,
        wasmtime::Memory,
    ) {
        let mut m = Module::new();
        let mut types = TypeSection::new();
        types.ty().function([ValType::I32; 4], [ValType::I32]);
        m.section(&types);
        let mut funcs = FunctionSection::new();
        funcs.function(0);
        m.section(&funcs);
        let mut mems = MemorySection::new();
        mems.memory(MemoryType {
            minimum: 1,
            maximum: None,
            memory64: false,
            shared: false,
            page_size_log2: None,
        });
        m.section(&mems);
        let mut globals = GlobalSection::new();
        globals.global(
            GlobalType {
                val_type: ValType::I32,
                mutable: true,
                shared: false,
            },
            &ConstExpr::i32_const(1024),
        );
        m.section(&globals);
        let mut exports = ExportSection::new();
        exports.export("cabi_realloc", ExportKind::Func, 0);
        exports.export("memory", ExportKind::Memory, 0);
        m.section(&exports);
        let mut code = CodeSection::new();
        code.function(&shim_cabi_realloc(0));
        m.section(&code);
        let engine = wasmtime::Engine::default();
        let module = wasmtime::Module::new(&engine, m.finish()).expect("module");
        let mut store = wasmtime::Store::new(&engine, ());
        let inst = wasmtime::Instance::new(&mut store, &module, &[]).expect("instance");
        let f = inst
            .get_typed_func(&mut store, "cabi_realloc")
            .expect("realloc");
        let mem = inst.get_memory(&mut store, "memory").expect("memory");
        (store, f, mem)
    }

    #[test]
    fn the_frontier_block_grows_in_place() {
        let (mut store, realloc, mem) = instance();
        let p = realloc.call(&mut store, (0, 0, 8, 64)).unwrap();
        mem.data_mut(&mut store)[p as usize..p as usize + 4].copy_from_slice(b"abcd");
        let q = realloc.call(&mut store, (p, 64, 8, 128 * 1024)).unwrap();
        assert_eq!(q, p, "the frontier block moved");
        assert_eq!(&mem.data(&store)[q as usize..q as usize + 4], b"abcd");
        let r = realloc.call(&mut store, (0, 0, 8, 16)).unwrap();
        assert!(r as usize >= q as usize + 128 * 1024);
    }

    #[test]
    fn a_block_below_the_frontier_moves_with_its_bytes() {
        let (mut store, realloc, mem) = instance();
        let p = realloc.call(&mut store, (0, 0, 8, 64)).unwrap();
        mem.data_mut(&mut store)[p as usize..p as usize + 4].copy_from_slice(b"wxyz");
        let _later = realloc.call(&mut store, (0, 0, 8, 16)).unwrap();
        let q = realloc.call(&mut store, (p, 64, 8, 256)).unwrap();
        assert_ne!(q, p);
        assert_eq!(&mem.data(&store)[q as usize..q as usize + 4], b"wxyz");
    }
}
