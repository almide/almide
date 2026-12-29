use crate::mem;
use wasm_encoder::{BlockType, CodeSection, ConstExpr, Function, FunctionSection, GlobalSection, GlobalType, InstructionSink, ValType};

/// What the arms of a `fan.min` over a duration print (`RACE`), kept in the
/// module until a winner is known. The log holds, for each arm entered, a head
/// `[outer head, turn]` and then records `[stream, turn, length, bytes]`.
#[derive(Clone, Copy)]
pub struct Race {
    pub globals: u32,
    pub functions: u32,
    pub f_alloc: u32,
    pub f_print: [u32; 2],
    pub f_call: u32,
}

/// How a record was printed: a line of stdout or stderr, or raw bytes of one.
#[derive(Clone, Copy)]
pub enum Printed {
    OutLine,
    ErrLine,
    Out,
    Err,
}

const RAW: [(Printed, i32); 2] = [(Printed::Out, 30), (Printed::Err, 73)];
const HEAD: i32 = 8;
const RECORD: i32 = 12;
const NOBODY: i32 = -1;

/// Does the module hold a `fan.min` over a duration?
pub fn races(host_ops: &[i32]) -> bool {
    host_ops.iter().any(|op| almide_wasm::host_ops::RACE.contains(op))
}

fn i32s(params: usize, results: usize) -> (Vec<ValType>, Vec<ValType>) {
    (vec![ValType::I32; params], vec![ValType::I32; results])
}

impl Race {
    pub const GLOBALS: u32 = 5;
    pub const FUNCTIONS: u32 = 5;

    fn buf(self) -> u32 {
        self.globals
    }
    fn cap(self) -> u32 {
        self.globals + 1
    }
    fn len(self) -> u32 {
        self.globals + 2
    }
    fn arm(self) -> u32 {
        self.globals + 3
    }
    fn winner(self) -> u32 {
        self.globals + 4
    }
    fn f_room(self) -> u32 {
        self.functions
    }
    fn f_keep(self) -> u32 {
        self.functions + 1
    }
    fn f_pop(self) -> u32 {
        self.functions + 2
    }
    pub fn f_end(self) -> u32 {
        self.functions + 3
    }
    pub(crate) fn f_step(self) -> u32 {
        self.functions + 4
    }

    /// The globals that point into the heap.
    pub fn log(self) -> [u32; 3] {
        [self.buf(), self.cap(), self.len()]
    }

    pub fn emit_globals(globals: &mut GlobalSection) {
        for init in [0, 0, 0, NOBODY, NOBODY] {
            globals.global(GlobalType { val_type: ValType::I32, mutable: true, shared: false }, &ConstExpr::i32_const(init));
        }
    }

    pub fn declare(types: &mut Vec<(Vec<ValType>, Vec<ValType>)>, t_call: u32) -> [u32; 5] {
        let mut of = |(p, r): (Vec<ValType>, Vec<ValType>)| crate::type_index(types, &p, &r);
        [of(i32s(1, 0)), of(i32s(3, 1)), of(i32s(1, 0)), of(i32s(0, 0)), t_call]
    }

    pub fn functions(section: &mut FunctionSection, types: [u32; 5]) {
        types.into_iter().for_each(|t| {
            section.function(t);
        });
    }

    pub fn push(self, code: &mut CodeSection) {
        for f in [self.fn_room(), self.fn_keep(), self.fn_pop(), self.fn_end(), self.fn_step()] {
            code.function(&f);
        }
    }

    /// Before a print: keeps it and returns when an arm is entered.
    pub fn before_print(self, i: &mut InstructionSink<'_>, stream: Printed, (ptr, len): (u32, u32)) {
        i.i32_const(stream as i32).local_get(ptr).local_get(len).call(self.f_keep()).if_(BlockType::Empty);
        i.return_();
        i.end();
    }

    /// The arms of the module's `fs_call`: the race's own op, and the raw
    /// writes it may keep.
    pub fn arms(self, i: &mut InstructionSink<'_>) {
        i.local_get(0).i32_const(*almide_wasm::host_ops::RACE.start()).i32_eq().if_(BlockType::Empty);
        for p in 0..5u32 {
            i.local_get(p);
        }
        i.call(self.f_step()).return_();
        i.end();
        for (stream, op) in RAW {
            i.local_get(0).i32_const(op).i32_eq().if_(BlockType::Empty);
            i.i32_const(stream as i32).local_get(3).local_get(4).call(self.f_keep()).if_(BlockType::Empty);
            i.i64_const(0).return_();
            i.end();
            i.end();
        }
    }

    fn at(self, i: &mut InstructionSink<'_>, offset: u32) {
        i.global_get(self.buf()).local_get(offset).i32_add();
    }

    fn head(self, i: &mut InstructionSink<'_>) {
        i.global_get(self.buf()).global_get(self.arm()).i32_add();
    }

    fn fn_room(self) -> Function {
        let (need, cap, to) = (0u32, 1u32, 2u32);
        let mut f = Function::new([(2, ValType::I32)]);
        let mut i = f.instructions();
        i.global_get(self.len()).local_get(need).i32_add().local_tee(need).global_get(self.cap()).i32_gt_u().if_(BlockType::Empty);
        i.local_get(need).i32_const(1).i32_shl().i32_const(1024).i32_or().local_set(cap);
        i.i32_const(0).i32_const(0).i32_const(8).local_get(cap).call(self.f_alloc).local_tee(to);
        i.global_get(self.buf()).global_get(self.len()).memory_copy(0, 0);
        i.local_get(to).global_set(self.buf());
        i.local_get(cap).global_set(self.cap());
        i.end();
        i.end();
        f
    }

    fn fn_keep(self) -> Function {
        let (stream, ptr, n, to) = (0u32, 1u32, 2u32, 3u32);
        let mut f = Function::new([(1, ValType::I32)]);
        let mut i = f.instructions();
        i.global_get(self.arm()).i32_const(0).i32_lt_s().if_(BlockType::Empty).i32_const(0).return_().end();
        size(&mut i, n);
        i.call(self.f_room());
        i.global_get(self.buf()).global_get(self.len()).i32_add().local_tee(to).local_get(stream).i32_store(mem(0));
        i.local_get(to);
        self.head(&mut i);
        i.i32_load(mem(4)).i32_store(mem(4));
        i.local_get(to).local_get(n).i32_store(mem(8));
        i.local_get(to).i32_const(RECORD).i32_add().local_get(ptr).local_get(n).memory_copy(0, 0);
        i.global_get(self.len());
        size(&mut i, n);
        i.i32_add().global_set(self.len());
        i.i32_const(1);
        i.end();
        f
    }

    fn fn_pop(self) -> Function {
        let (turn, first, end, pass, at, n) = (0u32, 1u32, 2u32, 3u32, 4u32, 5u32);
        let mut f = Function::new([(5, ValType::I32)]);
        let mut i = f.instructions();
        i.global_get(self.arm()).local_set(first);
        i.global_get(self.len()).local_tee(end).local_get(first).i32_sub().call(self.f_room());
        self.at(&mut i, first);
        i.i32_load(mem(0)).global_set(self.arm());
        i.i32_const(NOBODY).local_set(pass);
        i.loop_(BlockType::Empty);
        i.local_get(first).i32_const(HEAD).i32_add().local_set(at);
        i.block(BlockType::Empty).loop_(BlockType::Empty);
        i.local_get(at).local_get(end).i32_ge_u().br_if(1);
        self.at(&mut i, at);
        i.i32_load(mem(8)).local_set(n);
        self.at(&mut i, at);
        i.i32_load(mem(4)).local_get(pass).i32_eq().if_(BlockType::Empty);
        i.global_get(self.arm()).i32_const(0).i32_ge_s().if_(BlockType::Empty);
        i.global_get(self.buf()).global_get(self.len()).i32_add();
        self.at(&mut i, at);
        size(&mut i, n);
        i.memory_copy(0, 0);
        i.global_get(self.buf()).global_get(self.len()).i32_add();
        self.head(&mut i);
        i.i32_load(mem(4)).i32_store(mem(4));
        i.global_get(self.len());
        size(&mut i, n);
        i.i32_add().global_set(self.len());
        i.else_();
        self.show(&mut i, at, n);
        i.end();
        i.end();
        i.local_get(at);
        size(&mut i, n);
        i.i32_add().local_set(at);
        i.br(0).end().end();
        i.local_get(pass).local_get(turn).i32_ne().if_(BlockType::Empty);
        i.local_get(turn).local_set(pass);
        i.br(1);
        i.end();
        i.end();
        self.at(&mut i, first);
        self.at(&mut i, end);
        i.global_get(self.len()).local_get(end).i32_sub().memory_copy(0, 0);
        i.local_get(first).global_get(self.len()).i32_add().local_get(end).i32_sub().global_set(self.len());
        i.end();
        f
    }

    fn show(self, i: &mut InstructionSink<'_>, at: u32, n: u32) {
        let said = |i: &mut InstructionSink<'_>| {
            self.at(i, at);
            i.i32_const(RECORD).i32_add().local_get(n);
        };
        let is = |i: &mut InstructionSink<'_>, stream: Printed| {
            self.at(i, at);
            i.i32_load(mem(0)).i32_const(stream as i32).i32_eq().if_(BlockType::Empty);
        };
        for (stream, f) in [Printed::OutLine, Printed::ErrLine].into_iter().zip(self.f_print) {
            is(i, stream);
            said(i);
            i.call(f);
            i.end();
        }
        for (stream, op) in RAW {
            is(i, stream);
            i.i32_const(op).i32_const(0).i32_const(0);
            said(i);
            i.call(self.f_call).drop();
            i.end();
        }
    }

    fn fn_end(self) -> Function {
        let mut f = Function::new([]);
        let mut i = f.instructions();
        i.block(BlockType::Empty).loop_(BlockType::Empty);
        i.global_get(self.arm()).i32_const(0).i32_lt_s().br_if(1);
        self.head(&mut i);
        i.i32_load(mem(4)).call(self.f_pop());
        i.br(0).end().end();
        i.end();
        f
    }

    fn fn_step(self) -> Function {
        use almide_wasm::host_ops::RaceStep;
        let (step, arm, won, was) = (1u32, 2u32, 3u32, 5u32);
        let mut f = Function::new([(1, ValType::I32)]);
        let mut i = f.instructions();
        let on = |i: &mut InstructionSink<'_>, s: RaceStep| {
            i.local_get(step).i32_const(s as i32).i32_eq().if_(BlockType::Empty);
        };
        let nobody = |i: &mut InstructionSink<'_>| {
            i.i32_const(NOBODY).global_set(self.winner());
        };
        let leave = |i: &mut InstructionSink<'_>| {
            i.global_get(self.arm()).local_tee(was).global_set(self.len());
            self.at(i, was);
            i.i32_load(mem(0)).global_set(self.arm());
        };
        on(&mut i, RaceStep::Open);
        nobody(&mut i);
        i.end();
        on(&mut i, RaceStep::Undecided);
        i.global_get(self.winner()).i32_const(NOBODY).i32_eq().i64_extend_i32_u().return_();
        i.end();
        on(&mut i, RaceStep::Enter);
        i.i32_const(HEAD).call(self.f_room());
        i.global_get(self.buf()).global_get(self.len()).i32_add().local_tee(was).global_get(self.arm()).i32_store(mem(0));
        i.local_get(was).i32_const(NOBODY).i32_store(mem(4));
        i.global_get(self.len()).global_set(self.arm());
        i.global_get(self.len()).i32_const(HEAD).i32_add().global_set(self.len());
        i.end();
        on(&mut i, RaceStep::Cut);
        nobody(&mut i);
        leave(&mut i);
        i.end();
        on(&mut i, RaceStep::Claim);
        i.local_get(won).if_(BlockType::Empty);
        i.local_get(arm).global_set(self.winner());
        i.local_get(arm).call(self.f_pop());
        i.i64_const(1).return_();
        i.end();
        nobody(&mut i);
        leave(&mut i);
        i.end();
        on(&mut i, RaceStep::Turn);
        self.head(&mut i);
        i.local_get(arm).i32_const(NOBODY).local_get(arm).i32_const(0).i32_ge_s().select().i32_store(mem(4));
        i.end();
        on(&mut i, RaceStep::Close);
        i.global_get(self.winner()).local_set(was);
        nobody(&mut i);
        i.local_get(was).i64_extend_i32_s().return_();
        i.end();
        i.i64_const(0);
        i.end();
        f
    }
}

fn size(i: &mut InstructionSink<'_>, n: u32) {
    i.local_get(n).i32_const(RECORD + 3).i32_add().i32_const(-4).i32_and();
}
