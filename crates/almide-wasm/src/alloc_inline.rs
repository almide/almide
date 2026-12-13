use wasm_encoder::{BlockType, MemArg};

use crate::emitter::Emitter;
use crate::*;

fn word(offset: u32) -> MemArg {
    MemArg { offset: u64::from(offset), align: 2, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None }
}

pub(crate) fn fixed_class(len: u32) -> Option<(u32, u32)> {
    let want = ((almide_layout::PAYLOAD + len + 3) & !3).max(16);
    let class = 28 - (want - 1).leading_zeros();
    (class < FREELIST_CLASSES).then(|| (class, 16u32 << class))
}

impl Emitter<'_> {
    pub(crate) fn alloc_counter_base(&self) -> Option<u32> {
        crate::alloc_count::armed()
            .then(|| self.globals.values().map(|&(slot, _)| slot + 1).max().unwrap_or(G_FIXED_COUNT))
    }

    fn in_region_pure_fn(&self) -> bool {
        let Some(me) = self.self_index else { return false };
        self.work.region_pure.borrow().iter().any(|&g| self.table.infos[g].wasm_index == me)
    }

    pub(crate) fn emit_alloc_fixed(&mut self, len: u32, scratch: u32) {
        let inline = if self.in_region_pure_fn() && !crate::checked_alloc::armed() { fixed_class(len) } else { None };
        let Some((class, cap)) = inline else {
            self.f.instructions().i32_const(len as i32).call(F_ALLOC);
            return;
        };
        let counters = self.alloc_counter_base();
        let mut i = self.f.instructions();
        i.i32_const((FREELIST_BASE + 4 * class) as i32).i32_load(word(0)).i32_eqz();
        i.global_get(G_HEAP).i32_const((cap - 1) as i32).i32_add();
        i.memory_size(0).i32_const(16).i32_shl().i32_lt_u();
        i.i32_and().if_(BlockType::Result(wasm_encoder::ValType::I32));
        i.global_get(G_HEAP).local_set(scratch);
        i.local_get(scratch).i32_const(1).i32_store(word(almide_layout::RC.offset));
        i.local_get(scratch).i32_const(len as i32).i32_store(word(almide_layout::LEN.offset));
        i.local_get(scratch).i32_const((cap - almide_layout::PAYLOAD) as i32).i32_store(word(almide_layout::CAP.offset));
        i.local_get(scratch).i32_const(cap as i32).i32_add().global_set(G_HEAP);
        if let Some(c) = counters {
            let count = c + crate::alloc_count::COUNT;
            i.global_get(count).i64_const(1).i64_add().global_set(count);
            let bytes = c + crate::alloc_count::BYTES;
            i.global_get(bytes).i64_const(i64::from(len)).i64_add().global_set(bytes);
        }
        i.local_get(scratch);
        i.else_();
        i.i32_const(len as i32).call(F_ALLOC);
        i.end();
    }
}

#[cfg(test)]
mod tests {
    use super::fixed_class;

    #[test]
    fn folded_class_matches_the_runtime_arithmetic() {
        for len in 0..=4096u32 {
            let want = ((almide_layout::PAYLOAD + len + 3) & !3).max(16);
            let class = 28 - (want - 1).leading_zeros();
            assert_eq!(fixed_class(len), Some((class, 16 << class)), "len {len}");
            assert!(16 << class >= want, "class capacity covers the request at len {len}");
        }
        assert_eq!(fixed_class(16), Some((1, 32)));
        assert_eq!(fixed_class(1 << 20), None);
    }
}
