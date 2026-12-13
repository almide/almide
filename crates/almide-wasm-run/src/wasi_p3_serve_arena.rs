struct ServeArena {
    globals: Vec<u32>,
    words: Vec<u32>,
}

impl ServeArena {
    const LOCALS: u32 = 26;

    fn new(heap_global: u32, g: P3Globals) -> Self {
        use almide_wasm::host_exports::arena;
        assert_eq!(heap_global, arena::GLOBALS[0], "the module's __heap is not the structural leg's bump pointer");
        let globals: Vec<u32> = arena::GLOBALS.into_iter().chain([g.g_slots, g.g_slotn, g.g_env, g.g_envn]).collect();
        let words: Vec<u32> = arena::head_words().collect();
        assert_eq!((globals.len() + words.len()) as u32, Self::LOCALS, "ServeArena::LOCALS drift");
        ServeArena { globals, words }
    }

    fn open(&self, i: &mut wasm_encoder::InstructionSink<'_>) {
        for (at, &gl) in (HandleLocals::ARENA..).zip(&self.globals) {
            i.global_get(gl).local_set(at);
        }
        for (at, &w) in (self.words_at()..).zip(&self.words) {
            i.i32_const(w as i32).i32_load(mem(0)).local_set(at);
            i.i32_const(w as i32).i32_const(0).i32_store(mem(0));
        }
    }

    fn close(&self, i: &mut wasm_encoder::InstructionSink<'_>) {
        for (at, &gl) in (HandleLocals::ARENA..).zip(&self.globals) {
            i.local_get(at).global_set(gl);
        }
        for (at, &w) in (self.words_at()..).zip(&self.words) {
            i.i32_const(w as i32).local_get(at).i32_store(mem(0));
        }
    }

    fn words_at(&self) -> u32 {
        HandleLocals::ARENA + self.globals.len() as u32
    }
}
