use std::collections::HashMap;
use std::rc::Rc;

pub(crate) const PAYLOAD: u32 = almide_layout::PAYLOAD;
pub(crate) const LEN_OFF: u32 = almide_layout::LEN.offset;
const CAP_OFF: u32 = almide_layout::CAP.offset;

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum BlockKind {
    Str,
    Bytes,
    Slots,
}

#[derive(Default)]
pub(crate) struct Heap {
    mem: Vec<u8>,
    bound: HashMap<usize, u32>,
    keepalive: Vec<Rc<dyn std::any::Any>>,
    kinds: HashMap<u32, BlockKind>,
}

impl Heap {
    pub(crate) fn new() -> Self {
        Heap {
            mem: vec![0; PAYLOAD as usize],
            bound: HashMap::new(),
            keepalive: Vec::new(),
            kinds: HashMap::new(),
        }
    }

    pub(crate) fn alloc(&mut self, cap: u32, kind: BlockKind) -> u32 {
        let base = self.mem.len() as u32;
        self.mem.resize(self.mem.len() + PAYLOAD as usize + cap as usize, 0);
        self.put_u32(base, 1);
        self.put_u32(base + LEN_OFF, cap);
        self.put_u32(base + CAP_OFF, cap);
        self.kinds.insert(base, kind);
        base
    }

    pub(crate) fn bind(&mut self, key: usize, bytes: &[u8], kind: BlockKind) -> u32 {
        if let Some(&a) = self.bound.get(&key) {
            return a;
        }
        let base = self.alloc(bytes.len() as u32, kind);
        let start = (base + PAYLOAD) as usize;
        self.mem[start..start + bytes.len()].copy_from_slice(bytes);
        self.bound.insert(key, base);
        base
    }

    pub(crate) fn keep<T: std::any::Any>(&mut self, rc: Rc<T>) {
        self.keepalive.push(rc);
    }

    pub(crate) fn alloc_slots(&mut self, n: u32) -> u32 {
        let base = self.mem.len() as u32;
        self.mem.resize(self.mem.len() + PAYLOAD as usize + 8 * n as usize, 0);
        self.put_u32(base, 1);
        self.put_u32(base + LEN_OFF, n);
        self.put_u32(base + CAP_OFF, n);
        self.kinds.insert(base, BlockKind::Slots);
        base
    }

    pub(crate) fn bind_slots(&mut self, key: usize, slots: &[i64], len_field: u32) -> u32 {
        if let Some(&a) = self.bound.get(&key) {
            return a;
        }
        let base = self.alloc_slots(slots.len() as u32);
        self.put_u32(base + LEN_OFF, len_field);
        for (i, s) in slots.iter().enumerate() {
            let a = (base + PAYLOAD) as usize + 8 * i;
            self.mem[a..a + 8].copy_from_slice(&s.to_le_bytes());
        }
        self.bound.insert(key, base);
        base
    }

    pub(crate) fn put_len(&mut self, base: u32, len: u32) {
        self.put_u32(base + LEN_OFF, len);
    }

    pub(crate) fn kind(&self, addr: u32) -> Option<BlockKind> {
        self.kinds.get(&addr).copied()
    }

    pub(crate) fn adopt(&mut self, key: usize, addr: u32) {
        self.bound.entry(key).or_insert(addr);
    }

    pub(crate) fn cap_field(&self, addr: u32) -> Option<u32> {
        self.kinds.contains_key(&addr).then(|| self.get_u32(addr + CAP_OFF)).flatten()
    }

    pub(crate) fn block_len(&self, addr: u32) -> Option<u32> {
        self.kinds.contains_key(&addr).then(|| self.get_u32(addr + LEN_OFF)).flatten()
    }

    pub(crate) fn slot(&self, addr: u32, i: u32) -> Option<i64> {
        if self.kind(addr)? != BlockKind::Slots {
            return None;
        }
        let cap = self.get_u32(addr + CAP_OFF)?;
        if i >= cap {
            return None;
        }
        self.load(addr + PAYLOAD + 8 * i, 8)
    }

    pub(crate) fn block_bytes(&self, addr: u32) -> Option<(Vec<u8>, BlockKind)> {
        let kind = *self.kinds.get(&addr)?;
        let len = self.get_u32(addr + LEN_OFF)? as usize;
        let start = (addr + PAYLOAD) as usize;
        let end = start.checked_add(len)?;
        if end > self.mem.len() {
            return None;
        }
        Some((self.mem[start..end].to_vec(), kind))
    }

    pub(crate) fn load(&self, addr: u32, width: u32) -> Option<i64> {
        let a = addr as usize;
        let w = width as usize;
        if a.checked_add(w)? > self.mem.len() {
            return None;
        }
        let mut v: u64 = 0;
        for i in 0..w {
            v |= (self.mem[a + i] as u64) << (8 * i);
        }
        Some(match width {
            1 => v as u8 as i64,
            4 => v as u32 as i64,
            _ => v as i64,
        })
    }

    pub(crate) fn store(&mut self, addr: u32, width: u32, value: i64) -> Option<()> {
        let a = addr as usize;
        let w = width as usize;
        if a.checked_add(w)? > self.mem.len() {
            return None;
        }
        let v = value as u64;
        for i in 0..w {
            self.mem[a + i] = (v >> (8 * i)) as u8;
        }
        Some(())
    }

    fn put_u32(&mut self, addr: u32, v: u32) {
        let a = addr as usize;
        self.mem[a..a + 4].copy_from_slice(&v.to_le_bytes());
    }

    fn get_u32(&self, addr: u32) -> Option<u32> {
        let a = addr as usize;
        if a + 4 > self.mem.len() {
            return None;
        }
        Some(u32::from_le_bytes([self.mem[a], self.mem[a + 1], self.mem[a + 2], self.mem[a + 3]]))
    }

}

pub(crate) fn rc_key<T>(rc: &Rc<T>) -> usize {
    Rc::as_ptr(rc) as *const u8 as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_block_round_trips_through_stores() {
        let mut h = Heap::new();
        let base = h.alloc(3, BlockKind::Str);
        assert_ne!(base, 0, "no live block may sit at the null address");
        assert_eq!(h.load(base + LEN_OFF, 4), Some(3));
        for (i, b) in [b'a', b'b', b'c'].iter().enumerate() {
            h.store(base + PAYLOAD + i as u32, 1, *b as i64).expect("in range");
        }
        let (bytes, kind) = h.block_bytes(base).expect("a base this heap handed out");
        assert_eq!(bytes, b"abc");
        assert_eq!(kind, BlockKind::Str);
    }

    #[test]
    fn the_same_value_answers_the_same_handle() {
        let mut h = Heap::new();
        let a1 = h.bind(0xbeef, b"hello", BlockKind::Bytes);
        let a2 = h.bind(0xbeef, b"hello", BlockKind::Bytes);
        assert_eq!(a1, a2);
        assert_eq!(h.load(a1 + LEN_OFF, 4), Some(5));
    }

    #[test]
    fn an_out_of_range_access_abstains_instead_of_guessing() {
        let mut h = Heap::new();
        let base = h.alloc(2, BlockKind::Bytes);
        assert_eq!(h.load(base + PAYLOAD + 8, 1), None);
        assert_eq!(h.store(base + PAYLOAD + 8, 1, 1), None);
        assert_eq!(h.block_bytes(base + 4), None, "only a real base resolves");
    }

    #[test]
    fn load_widths_are_unsigned_little_endian() {
        let mut h = Heap::new();
        let base = h.alloc(8, BlockKind::Bytes);
        h.store(base + PAYLOAD, 4, 0xDEAD_BEEFu32 as i64).expect("in range");
        assert_eq!(h.load(base + PAYLOAD, 4), Some(0xDEAD_BEEF));
        assert_eq!(h.load(base + PAYLOAD, 1), Some(0xEF));
    }

    #[test]
    fn a_slot_block_reads_by_slot_and_patches_len() {
        let mut h = Heap::new();
        let base = h.alloc_slots(4);
        assert_eq!(h.block_len(base), Some(4));
        h.store(base + PAYLOAD, 8, -7).expect("slot 0");
        h.store(base + PAYLOAD + 8, 8, i64::MAX).expect("slot 1");
        h.store(base + LEN_OFF, 4, 2).expect("len patch");
        assert_eq!(h.block_len(base), Some(2));
        assert_eq!(h.slot(base, 0), Some(-7));
        assert_eq!(h.slot(base, 1), Some(i64::MAX));
        assert_eq!(h.slot(base, 3), Some(0));
        assert_eq!(h.slot(base, 4), None);
        assert_eq!(h.kind(base), Some(BlockKind::Slots));
    }

    #[test]
    fn bind_slots_dedups_and_keeps_its_len_field() {
        let mut h = Heap::new();
        let a1 = h.bind_slots(0xfeed, &[1, 10, 2, 20], 2);
        let a2 = h.bind_slots(0xfeed, &[9, 9], 9);
        assert_eq!(a1, a2, "same key answers the same block");
        assert_eq!(h.block_len(a1), Some(2));
        assert_eq!(h.slot(a1, 3), Some(20));
    }

    #[test]
    fn adopt_aliases_without_copying() {
        let mut h = Heap::new();
        let child = h.alloc(2, BlockKind::Str);
        h.adopt(0xabc, child);
        assert_eq!(h.bind(0xabc, b"ignored", BlockKind::Str), child);
    }

    #[test]
    fn a_fresh_heap_shares_nothing_with_an_earlier_one() {
        let mut h1 = Heap::new();
        let a = h1.bind(1, b"x", BlockKind::Str);
        let mut h2 = Heap::new();
        let b = h2.bind(1, b"yy", BlockKind::Str);
        assert_eq!(a, b, "each arena numbers its blocks from the same origin");
        assert_eq!(h1.block_bytes(a).map(|(v, _)| v), Some(b"x".to_vec()));
        assert_eq!(h2.block_bytes(b).map(|(v, _)| v), Some(b"yy".to_vec()));
    }
}
