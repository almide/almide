use std::collections::HashMap;

use almide_layout::{LEN, PAYLOAD, RC};
use almide_wasm::fan_shape::{ENTRIES, LIST, RAW, RECORD, TAGGED};

const PINNED_RC: u32 = 1 << 30;

/// The allocator's own granularity, so a placed block sits as it would there.
const ALIGN: usize = 16;

pub(super) fn word(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(data.get(at..at.checked_add(4)?)?.try_into().ok()?))
}

fn put(data: &mut [u8], at: usize, v: u32) -> Option<()> {
    data.get_mut(at..at + 4)?.copy_from_slice(&v.to_le_bytes());
    Some(())
}

pub(super) fn payload(data: &[u8], block: usize) -> Option<&[u8]> {
    let len = word(data, block.checked_add(LEN.offset as usize)?)? as usize;
    let at = block + PAYLOAD as usize;
    data.get(at..at.checked_add(len)?)
}

/// A slot's word is 0 for the null address, else a block's index plus 1.
pub(super) fn handle(handles: &[u32], word: u32) -> Option<u32> {
    match word.checked_sub(1) {
        Some(b) => handles.get(b as usize).copied(),
        None => Some(0),
    }
}

pub(super) fn link(slots: &mut [u8], handles: &[u32]) {
    for s in slots.chunks_exact_mut(4) {
        let w = u32::from_le_bytes([s[0], s[1], s[2], s[3]]);
        s.copy_from_slice(&handle(handles, w).unwrap_or(0).to_le_bytes());
    }
}

/// The decoded table of `almide_wasm::fan_shape`.
pub(super) struct Shape {
    roots: Vec<u32>,
    starts: Vec<u32>,
    words: Vec<u32>,
}

impl Shape {
    pub(super) fn parse(bytes: &[u8]) -> Option<Shape> {
        let all: Vec<u32> = bytes.chunks_exact(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
        let (&r, rest) = all.split_first()?;
        let (roots, rest) = rest.split_at_checked(r as usize)?;
        let (&n, rest) = rest.split_first()?;
        let (starts, words) = rest.split_at_checked(n as usize)?;
        Some(Shape { roots: roots.to_vec(), starts: starts.to_vec(), words: words.to_vec() })
    }

    pub(super) fn roots(&self) -> usize {
        self.roots.len()
    }

    pub(super) fn root(&self, i: usize) -> Option<u32> {
        self.roots.get(i).copied().filter(|&n| n != RAW)
    }

    fn at(&self, node: u32) -> Option<&[u32]> {
        self.words.get(*self.starts.get(node as usize)? as usize..)
    }

    /// The node of a root list's elements, when they are handles.
    pub(super) fn elem_node(&self, i: usize) -> Option<u32> {
        match self.at(self.carried(i)?.1)? {
            [LIST, e, ..] => Some(*e),
            _ => None,
        }
    }

    /// Whether a root is a Result, and the node of its ok (else its own) block.
    pub(super) fn carried(&self, i: usize) -> Option<(bool, u32)> {
        let root = self.root(i)?;
        match self.at(root)? {
            [TAGGED, 2, 0, 1, _, ok, ..] => Some((true, *ok)),
            _ => Some((false, root)),
        }
    }

    /// The handle slots of a block: payload offset and node.
    fn slots(&self, node: u32, bytes: &[u8]) -> Option<Vec<(usize, u32)>> {
        let pairs = |w: &[u32]| -> Option<Vec<(usize, u32)>> {
            let n = *w.first()? as usize;
            Some(w.get(1..1 + 2 * n)?.chunks_exact(2).map(|p| (p[0] as usize, p[1])).collect())
        };
        match self.at(node)? {
            [LIST, e, ..] => Some((0..bytes.len() / 4).map(|j| (4 * j, *e)).collect()),
            [RECORD, rest @ ..] => pairs(rest),
            [ENTRIES, stride, rest @ ..] if *stride > 0 => {
                let slots = pairs(rest)?;
                let entries = (0..bytes.len()).step_by(*stride as usize);
                Some(entries.flat_map(|e| slots.iter().map(move |&(off, n)| (e + off, n))).collect())
            }
            [TAGGED, cases, rest @ ..] => {
                let tag = word(bytes, almide_layout::SUM_TAG as usize)?;
                let mut rest = rest;
                for _ in 0..*cases {
                    let (&t, fields) = rest.split_first()?;
                    if t == tag {
                        return pairs(fields);
                    }
                    rest = fields.get(1 + 2 * *fields.first()? as usize..)?;
                }
                None
            }
            _ => Some(Vec::new()),
        }
    }
}

struct Block {
    at: usize,
    len: usize,
    refs: u32,
    node: Option<u32>,
    from: u32,
    rc: u32,
}

/// Blocks copied out of one memory, their handles rewritten as block numbers,
/// ready to be written into another.
#[derive(Default)]
pub(super) struct Image {
    bytes: Vec<u8>,
    blocks: Vec<Block>,
    /// Handle slots: the block holding one and its payload offset.
    relocs: Vec<(usize, usize)>,
    seen: HashMap<u32, u32>,
    scanned: usize,
}

impl Image {
    pub(super) fn is_empty(&self) -> bool {
        self.blocks.is_empty()
    }

    fn push(&mut self, bytes: &[u8], node: Option<u32>, (from, rc): (u32, u32)) -> Option<u32> {
        let at = self.bytes.len();
        self.bytes.extend_from_slice(bytes);
        self.bytes.resize(self.bytes.len().next_multiple_of(4), 0);
        self.blocks.push(Block { at, len: bytes.len(), refs: 1, node, from, rc });
        u32::try_from(self.blocks.len()).ok()
    }

    /// Copy the block at `ptr` once; a block several handles share stays shared.
    pub(super) fn block(&mut self, data: &[u8], ptr: u32, node: u32) -> Option<u32> {
        if ptr == almide_layout::NULL_ADDR {
            return Some(0);
        }
        if let Some(&w) = self.seen.get(&ptr) {
            self.blocks[w as usize - 1].refs += 1;
            return Some(w);
        }
        let rc = word(data, ptr as usize + RC.offset as usize)?;
        let w = self.push(payload(data, ptr as usize)?, Some(node), (ptr, rc))?;
        if rc > 1 {
            self.seen.insert(ptr, w);
        }
        Some(w)
    }

    /// Make a list of `slots` the first block.
    pub(super) fn list(&mut self, data: &[u8], slots: &[u8], elem: Option<u32>) -> Option<()> {
        self.push(slots, None, (almide_layout::NULL_ADDR, 0))?;
        if let Some(elem) = elem {
            let mut linked = slots.to_vec();
            self.intern_slots(data, &mut linked, elem)?;
            self.bytes[..linked.len()].copy_from_slice(&linked);
            self.relocs.extend((0..linked.len()).step_by(4).map(|off| (0, off)));
        }
        Some(())
    }

    pub(super) fn list_len(&self, stride: usize) -> usize {
        self.blocks.first().map_or(0, |b| b.len / stride)
    }

    pub(super) fn intern_slots(&mut self, data: &[u8], slots: &mut [u8], node: u32) -> Option<()> {
        for s in slots.chunks_exact_mut(4) {
            let w = self.block(data, u32::from_le_bytes([s[0], s[1], s[2], s[3]]), node)?;
            s.copy_from_slice(&w.to_le_bytes());
        }
        Some(())
    }

    /// Copy everything the blocks taken so far reach.
    pub(super) fn finish(&mut self, data: &[u8], shape: &Shape) -> Option<()> {
        while let Some(b) = self.blocks.get(self.scanned) {
            let here = self.scanned;
            self.scanned += 1;
            let (at, len) = (b.at, b.len);
            let Some(node) = b.node else { continue };
            for (off, child) in shape.slots(node, self.bytes.get(at..at + len)?)? {
                let w = self.block(data, word(&self.bytes[at..at + len], off)?, child)?;
                put(&mut self.bytes, at + off, w)?;
                self.relocs.push((here, off));
            }
        }
        self.seen.clear();
        Some(())
    }

    /// Every handle slot with what it holds once the blocks sit at `handles`.
    fn links<'a>(&'a self, handles: &'a [u32]) -> impl Iterator<Item = Option<(u32, u32)>> + 'a {
        self.relocs.iter().map(|&(b, off)| {
            let w = word(&self.bytes, self.blocks.get(b)?.at + off)?;
            Some((handles.get(b)? + PAYLOAD + off as u32, handle(handles, w)?))
        })
    }

    /// Where the blocks nothing but this image's own slots held came from.
    pub(super) fn spent(&self, floor: u32) -> impl Iterator<Item = (u32, u32)> + '_ {
        self.blocks.iter().filter(move |b| b.from >= floor && b.rc == b.refs).map(|b| (b.from, b.refs))
    }

    fn span(b: &Block) -> usize {
        (PAYLOAD as usize + b.len).next_multiple_of(ALIGN)
    }

    /// Payload bytes one guest block needs to hold every block of the image.
    pub(super) fn room(&self) -> usize {
        ALIGN + self.blocks.iter().map(Self::span).sum::<usize>()
    }

    /// Lay the blocks out inside the payload of the block at `room`, pinned.
    pub(super) fn place(&self, data: &mut [u8], room: u32) -> Option<Vec<u32>> {
        let mut at = (room as usize + PAYLOAD as usize).next_multiple_of(ALIGN);
        let mut handles = Vec::with_capacity(self.blocks.len());
        for b in &self.blocks {
            handles.push(u32::try_from(at).ok()?);
            at += Self::span(b);
        }
        for (b, &h) in self.blocks.iter().zip(&handles) {
            let h = h as usize;
            put(data, h + RC.offset as usize, PINNED_RC)?;
            put(data, h + LEN.offset as usize, u32::try_from(b.len).ok()?)?;
            put(data, h + almide_layout::CAP.offset as usize, u32::try_from(b.len).ok()?)?;
            data.get_mut(h + PAYLOAD as usize..h + PAYLOAD as usize + b.len)?.copy_from_slice(&self.bytes[b.at..b.at + b.len]);
        }
        for link in self.links(&handles) {
            let (at, h) = link?;
            put(data, at as usize, h)?;
        }
        Some(handles)
    }

    /// Give every block its own allocation in the caller, owned by its slots.
    pub(super) fn land(
        &self,
        caller: &mut wasmtime::Caller<'_, super::Host>,
        mem: wasmtime::Memory,
        alloc: &wasmtime::TypedFunc<i32, i32>,
    ) -> wasmtime::Result<Vec<u32>> {
        let mut handles = Vec::with_capacity(self.blocks.len());
        for b in &self.blocks {
            handles.push(alloc.call(&mut *caller, i32::try_from(b.len)?)? as u32);
        }
        for (b, &h) in self.blocks.iter().zip(&handles) {
            if b.refs > 1 {
                mem.write(&mut *caller, h as usize + RC.offset as usize, &b.refs.to_le_bytes())?;
            }
            mem.write(&mut *caller, h as usize + PAYLOAD as usize, &self.bytes[b.at..b.at + b.len])?;
        }
        for link in self.links(&handles) {
            let (at, h) = link.ok_or_else(|| wasmtime::Error::msg("fan: a result names no block"))?;
            mem.write(&mut *caller, at as usize, &h.to_le_bytes())?;
        }
        Ok(handles)
    }
}
