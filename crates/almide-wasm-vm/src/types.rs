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
