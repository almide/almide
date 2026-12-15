use wasmparser::{FuncToValidate, FunctionBody, Operator as Op, Parser, ValidPayload, Validator, ValidatorResources, WasmFeatures};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Control {
    Plain,
    Modeled,
    Refused,
}

include!("control_table.rs");

macro_rules! define_control {
    ($( @$proposal:ident $op:ident $({ $($arg:ident: $argty:ty),* })? => $visit:ident ($($ann:tt)*))*) => {
        fn control(op: &Op<'_>) -> Control {
            #[allow(unreachable_patterns)]
            match op {
                $( Op::$op { .. } => control_class!($op), )*
                _ => Control::Refused,
            }
        }
    };
}
wasmparser::for_each_operator!(define_control);

/// One defined function's instructions, as the checker needs them.
pub struct Body<'a> {
    pub ops: Vec<Op<'a>>,
    /// Control depth before each instruction (0 = the function's own frame).
    pub depth: Vec<u32>,
    /// For a store: the instruction that pushed its address operand, when
    /// the provenance walk knows it.
    pub addr: Vec<Option<usize>>,
    /// For every instruction, the instruction that pushed each operand it
    /// pops, bottom first, when the provenance walk knows it (operands.rs
    /// rebuilds a value's expression from these).
    pub args: Vec<Vec<Option<usize>>>,
    /// The module offset each instruction starts at, and the offset one past
    /// the body's last instruction (window.rs cuts instruction runs by these).
    pub at: Vec<usize>,
    pub end: usize,
}

pub(crate) const UNCLASSIFIED_PROPOSALS: WasmFeatures =
    WasmFeatures::GC.union(WasmFeatures::LEGACY_EXCEPTIONS).union(WasmFeatures::STACK_SWITCHING);

/// Every defined function of `bytes`, validated, in position order.
pub fn decode(bytes: &[u8]) -> Result<Vec<Body<'_>>, String> {
    let followed = WasmFeatures::all()
        - UNCLASSIFIED_PROPOSALS
        - WasmFeatures::THREADS
        - WasmFeatures::SHARED_EVERYTHING_THREADS;
    let mut v = Validator::new_with_features(followed);
    let mut out = Vec::new();
    let mut memories = 0u32;
    for payload in Parser::new(0).parse_all(bytes) {
        let payload = payload.map_err(|e| e.to_string())?;
        one_plain_memory(&payload, &mut memories)?;
        if let ValidPayload::Func(func, body) = v.payload(&payload).map_err(|e| e.to_string())? {
            out.push(decode_body(func, body)?);
        }
    }
    Ok(out)
}

fn one_plain_memory(payload: &wasmparser::Payload<'_>, seen: &mut u32) -> Result<(), String> {
    let mut found = Vec::new();
    match payload {
        wasmparser::Payload::MemorySection(r) => {
            for m in r.clone() {
                found.push(m.map_err(|e| e.to_string())?);
            }
        }
        wasmparser::Payload::ImportSection(r) => {
            for i in r.clone().into_imports() {
                if let wasmparser::TypeRef::Memory(m) = i.map_err(|e| e.to_string())?.ty {
                    found.push(m);
                }
            }
        }
        _ => {}
    }
    for m in found {
        *seen += 1;
        if *seen > 1 {
            return Err("the module has more than one memory: the checks do not follow which memory an instruction names".into());
        }
        if m.shared {
            return Err("the module's memory is shared: another thread may write it between a check and its access".into());
        }
        if m.memory64 {
            return Err("the module's memory is 64-bit: the checks read 32-bit addresses".into());
        }
    }
    Ok(())
}

fn decode_body<'a>(func: FuncToValidate<ValidatorResources>, body: FunctionBody<'a>) -> Result<Body<'a>, String> {
    let mut fv = func.into_validator(Default::default());
    let mut br = body.get_binary_reader();
    fv.read_locals(&mut br).map_err(|e| e.to_string())?;
    let mut r = wasmparser::OperatorsReader::new(br);
    let (mut ops, mut depth, mut addr, mut args) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let mut at = Vec::new();
    let mut shadow: Vec<Option<usize>> = Vec::new();
    while !r.eof() {
        let off = r.original_position();
        let op = r.read().map_err(|e| e.to_string())?;
        let i = ops.len();
        at.push(off as usize);
        if control(&op) == Control::Refused {
            return Err(format!("instruction {i} ({op:?}) is a control operator this checker does not follow"));
        }
        if matches!(op, Op::Loop { blockty: wasmparser::BlockType::FuncType(_) }) {
            return Err(format!("instruction {i} ({op:?}) is a loop typed by a function type: it may take parameters across its back edge"));
        }
        let pre = fv.operand_stack_height() as usize;
        let floor = fv.get_control_frame(0).map_or(0, |f| f.height);
        let arity = op.operator_arity(&fv);
        args.push(popped(&shadow, arity, pre, floor));
        addr.push(if store_width(&op).is_some() && pre >= 2 && pre - 2 >= floor {
            shadow.get(pre - 2).copied().flatten()
        } else {
            None
        });
        let d = fv.control_stack_height().saturating_sub(1);
        depth.push(d);
        fv.op(off, &op).map_err(|e| e.to_string())?;
        let post = fv.operand_stack_height() as usize;
        reshadow(&mut shadow, arity, (pre, post, floor), i);
        ops.push(op);
    }
    let end = r.original_position() as usize;
    Ok(Body { ops, depth, addr, args, at, end })
}

fn popped(shadow: &[Option<usize>], arity: Option<(u32, u32)>, pre: usize, floor: usize) -> Vec<Option<usize>> {
    match arity {
        Some((k, _)) if shadow.len() == pre => (0..k as usize)
            .map(|n| (pre + n).checked_sub(k as usize).filter(|j| *j >= floor).and_then(|j| shadow[j]))
            .collect(),
        Some((k, _)) => vec![None; k as usize],
        None => Vec::new(),
    }
}

fn reshadow(shadow: &mut Vec<Option<usize>>, arity: Option<(u32, u32)>, (pre, post, floor): (usize, usize, usize), i: usize) {
    let floor = floor.min(shadow.len()).min(post);
    match arity {
        Some((k, _)) => {
            let keep = pre.saturating_sub(k as usize).max(floor).min(post);
            shadow.truncate(keep);
            while shadow.len() < post {
                shadow.push(Some(i));
            }
        }
        None => {
            shadow[floor..].iter_mut().for_each(|s| *s = None);
            shadow.truncate(post);
            while shadow.len() < post {
                shadow.push(None);
            }
        }
    }
}

/// How many functions the module imports (they precede the defined ones in
/// the function index space).
pub fn function_imports(bytes: &[u8]) -> u32 {
    let mut n = 0;
    for payload in Parser::new(0).parse_all(bytes).flatten() {
        if let wasmparser::Payload::ImportSection(r) = payload {
            n += r
                .into_imports()
                .flatten()
                .filter(|i| matches!(i.ty, wasmparser::TypeRef::Func(_)))
                .count() as u32;
        }
    }
    n
}

/// A store's width in bytes and its static offset.
pub fn store_width(op: &Op<'_>) -> Option<(u32, u64)> {
    Some(match op {
        Op::I32Store { memarg } | Op::F32Store { memarg } | Op::I64Store32 { memarg } => {
            (4, memarg.offset)
        }
        Op::I64Store { memarg } | Op::F64Store { memarg } => (8, memarg.offset),
        Op::I32Store8 { memarg } | Op::I64Store8 { memarg } => (1, memarg.offset),
        Op::I32Store16 { memarg } | Op::I64Store16 { memarg } => (2, memarg.offset),
        Op::V128Store { memarg } => (16, memarg.offset),
        _ => return None,
    })
}

pub fn is_load(op: &Op<'_>) -> bool {
    matches!(
        op,
        Op::I32Load { .. }
            | Op::I64Load { .. }
            | Op::F32Load { .. }
            | Op::F64Load { .. }
            | Op::I32Load8S { .. }
            | Op::I32Load8U { .. }
            | Op::I32Load16S { .. }
            | Op::I32Load16U { .. }
            | Op::I64Load8S { .. }
            | Op::I64Load8U { .. }
            | Op::I64Load16S { .. }
            | Op::I64Load16U { .. }
            | Op::I64Load32S { .. }
            | Op::I64Load32U { .. }
            | Op::V128Load { .. }
    )
}

pub(crate) fn branch_targets(op: &Op<'_>, d: u32) -> Vec<u32> {
    match op {
        Op::BrTable { targets } => targets
            .targets()
            .filter_map(Result::ok)
            .chain(std::iter::once(targets.default()))
            .map(|r| d.saturating_sub(r))
            .collect(),
        o => branch_target(o, d).into_iter().collect(),
    }
}

pub(crate) fn arm_branches_out(ops: &[Op<'_>], depth: &[u32], s: usize, end: usize) -> Option<usize> {
    let inner = depth[s] + 1;
    (s + 1..end).find(|&j| branch_targets(&ops[j], depth[j]).iter().any(|&t| t != 0 && t <= inner))
}

/// A branch's target depth (the frame it leaves to), or `Some(0)` for an
/// exit of the whole function; `None` for an instruction that does not
/// branch.
pub fn branch_target(op: &Op<'_>, d: u32) -> Option<u32> {
    match op {
        Op::Br { relative_depth }
        | Op::BrIf { relative_depth }
        | Op::BrOnNull { relative_depth }
        | Op::BrOnNonNull { relative_depth } => Some(d.saturating_sub(*relative_depth)),
        Op::BrTable { targets } => {
            let max = targets
                .targets()
                .filter_map(Result::ok)
                .chain(std::iter::once(targets.default()))
                .max()
                .unwrap_or(0);
            Some(d.saturating_sub(max))
        }
        Op::Return
        | Op::ReturnCall { .. }
        | Op::ReturnCallIndirect { .. }
        | Op::ReturnCallRef { .. }
        | Op::Throw { .. }
        | Op::ThrowRef
        | Op::Rethrow { .. } => Some(0),
        _ => None,
    }
}
