use wasm_encoder::BlockType;

use crate::emitter::Emitter;
use crate::work::Helper;
use crate::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum HostText {
    Trusted,
    Lossy,
    Omitted,
}

impl Emitter<'_> {
    pub(crate) fn host_text_check(&mut self, raw: u32, dec: u32) {
        let lossy = self.work.helper(Helper::Utf8Lossy);
        let mut i = self.f.instructions();
        i.local_get(raw).call(lossy).local_tee(dec).local_get(raw).call(F_STR_EQ);
    }

    pub(crate) fn host_text_release(&mut self, l: u32) {
        self.f.instructions().local_get(l).call(F_DEC_FLAT);
        self.arm_temp_released();
    }

    pub(crate) fn host_text_frame(&mut self, mode: HostText, (line, list, dec): (u32, u32, u32)) {
        let push = |em: &mut Self| {
            em.f.instructions().local_get(list).local_get(line).call(F_LIST_PUSH_4).local_set(list);
        };
        match mode {
            HostText::Trusted => push(self),
            HostText::Lossy => {
                self.host_text_check(line, dec);
                self.f.instructions().if_(BlockType::Empty);
                self.host_text_release(dec);
                self.f.instructions().else_();
                self.host_text_release(line);
                self.f.instructions().local_get(dec).local_set(line);
                self.f.instructions().end();
                push(self);
            }
            HostText::Omitted => {
                self.host_text_check(line, dec);
                self.host_text_release(dec);
                self.f.instructions().if_(BlockType::Empty);
                push(self);
                self.f.instructions().else_();
                self.host_text_release(line);
                self.f.instructions().end();
            }
        }
    }
}
