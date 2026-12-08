//! Value and function types. An f32 exists only transiently on the operand
//! stack (a demote feeding a reinterpret, as the emitter's float printer
//! does); every DECLARED type — a param, a result, a local, a global — is
//! i32, i64 or f64, and a function returns at most one value (REQ-VM-2).
//!
//! A v128 is narrower still: it exists only between a `v128.load` and the
//! `v128.store` that consumes it (the emitter's window move loads every
//! vector of a copy before it stores the first). It is never declared, never
//! a block's or a branch's value, and no instruction but that store takes it.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ValType {
    I32,
    I64,
    F32,
    F64,
    /// One HALF of a vector: a v128 occupies two operand cells, and the
    /// validator's stack holds one entry per cell, so heights stay in cells.
    V128,
}

impl ValType {
    /// A declared type's encoding: f32 and v128 are not ones the emitter declares.
    pub fn declared(byte: u8) -> Option<ValType> {
        match byte {
            0x7F => Some(ValType::I32),
            0x7E => Some(ValType::I64),
            0x7C => Some(ValType::F64),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FuncType {
    pub params: Vec<ValType>,
    /// Zero or one value.
    pub results: Vec<ValType>,
}
