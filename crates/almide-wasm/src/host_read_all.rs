use wasm_encoder::BlockType;

use crate::emitter::Emitter;
use crate::work::Helper;
use crate::*;

const CHUNK: i32 = 4096;

impl Emitter<'_> {
    pub(crate) fn io_read_all(&mut self) -> Result<(), EmitError> {
        let acc = self.hold_i32()?;
        let chunk = self.hold_i32()?;
        let got = self.hold_i32()?;
        {
            let mut i = self.f.instructions();
            i.i32_const(0).call(F_ALLOC).local_set(acc);
            i.i32_const(CHUNK).call(F_ALLOC).local_set(chunk);
            i.block(BlockType::Empty).loop_(BlockType::Empty);
        }
        self.fs_call_stdin_take(CHUNK)?;
        let lossy = self.work.helper(Helper::Utf8Lossy);
        {
            let mut i = self.f.instructions();
            i.i64_const(0xFFFF_FFFF).i64_and().i32_wrap_i64().local_set(got);
            i.local_get(got).i32_eqz().br_if(1);
            i.local_get(chunk).local_get(got).i32_store(len_memarg());
            i.local_get(chunk).i32_const(almide_layout::PAYLOAD as i32).i32_add().call(F_HOST_READ);
            i.local_get(acc).local_get(chunk).call(F_STR_APPEND).local_set(acc);
            i.br(0).end().end();
            i.local_get(chunk).call(F_DEC_FLAT);
            i.local_get(acc).call(lossy).local_get(acc).call(F_DEC_FLAT);
        }
        self.arm_temp_released();
        self.arm_temp_released();
        self.release_i32();
        self.release_i32();
        self.release_i32();
        Ok(())
    }
}
