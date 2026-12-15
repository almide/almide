use std::rc::Rc;

use almide_base::intern::{sym, Sym};
use almide_ir::{BinOp, IrExpr};
use almide_lang::types::Ty;

use crate::value::Value;
use crate::{Flow, Interpreter};

const TWO63: f64 = 9223372036854775808.0;
const TWO64: f64 = 18446744073709551616.0;

impl<'a> Interpreter<'a> {
    pub(crate) fn eval_numeric_carrier(
        &mut self,
        module: Sym,
        func: Sym,
        args: &[IrExpr],
        evaled: &[Value],
    ) -> Option<Flow> {
        if evaled.len() != 1 || self.module_fns.contains_key(&(module, func)) {
            return None;
        }
        let target = target_of(module.as_str())?;
        let op = carrier_op(func.as_str())?;
        let src = Num::read(&args.first()?.ty, evaled.first()?)?;
        let flow = carrier(module.as_str(), target, op, src)?;
        if matches!(flow, Flow::Abort(_)) {
            self.panicked.set(true);
        }
        Some(flow)
    }

    pub(crate) fn eval_bundled_surface(&mut self, module: Sym, func: Sym, args: &[Value]) -> Option<Flow> {
        let f = func.as_str();
        match module.as_str() {
            "int" => self.surface_int(f, args),
            "float" => self.surface_float(f, args),
            "float64" => self.surface_float(f, args),
            "float32" => self.surface_float32(f, args),
            "string" => surface_string(f, args),
            "datetime" => surface_datetime(f, args),
            "list" => self.surface_list(f, args),
            "deque" => surface_deque(f, args),
            "io" => self.surface_io(f, args),
            "bytes" => surface_bytes(f, args),
            "regex" => self.surface_regex(f, args),
            _ => None,
        }
    }

    pub(crate) fn forward(&mut self, module: &str, func: &str, args: &[Value]) -> Flow {
        self.dispatch_module_resolved(sym(module), sym(func), args.to_vec())
    }

    fn surface_int(&mut self, f: &str, args: &[Value]) -> Option<Flow> {
        match f {
            "pow" if args.len() == 2 => Some(self.forward("math", "__pow", args)),
            "wrap" => {
                let (Some(Value::Int(x)), Some(Value::Int(bits))) = (args.first(), args.get(1)) else {
                    return None;
                };
                Some(self.int_wrap(*x, *bits))
            }
            "parse_radix" => {
                let (Some(Value::Str(s)), Some(Value::Int(radix))) = (args.first(), args.get(1)) else {
                    return None;
                };
                Some(self.int_parse_radix(s, *radix))
            }
            _ => None,
        }
    }

    fn int_wrap(&mut self, x: i64, bits: i64) -> Flow {
        if bits <= 0 {
            return self.panic_flow("wrap width must be positive".to_string());
        }
        if bits >= 64 {
            return Flow::val(Value::Int(x));
        }
        Flow::val(Value::Int(x & !((-1i64) << bits)))
    }

    fn int_parse_radix(&mut self, s: &str, radix: i64) -> Flow {
        if !(2..=36).contains(&radix) {
            return self.panic_flow(format!("radix must be in 2..36, got {radix}"));
        }
        let bytes = s.trim().as_bytes();
        let err = |m: &str| Flow::val(Value::Result(Err(Box::new(Value::str(m)))));
        let (digits, negative) = match bytes.first() {
            None => return err("cannot parse integer from empty string"),
            Some(&b'-') => (&bytes[1..], true),
            Some(&b'+') => (&bytes[1..], false),
            Some(_) => (bytes, false),
        };
        let digits = match digits {
            [b'0', p, _, ..] if prefix_radix(*p) == radix => &digits[2..],
            _ => digits,
        };
        if digits.is_empty() {
            return err("invalid digit found in string");
        }
        let mut acc: i64 = 0;
        for b in digits {
            let d = digit_value(*b);
            if d >= radix {
                return err("invalid digit found in string");
            }
            if acc < (i64::MIN + d) / radix {
                return err(if negative {
                    "number too small to fit in target type"
                } else {
                    "number too large to fit in target type"
                });
            }
            acc = acc.wrapping_mul(radix).wrapping_sub(d);
        }
        if negative {
            Flow::val(Value::Result(Ok(Box::new(Value::Int(acc)))))
        } else if acc == i64::MIN {
            err("number too large to fit in target type")
        } else {
            Flow::val(Value::Result(Ok(Box::new(Value::Int(-acc)))))
        }
    }

    fn surface_float(&mut self, f: &str, args: &[Value]) -> Option<Flow> {
        match f {
            "pow" if args.len() == 2 => Some(self.forward("math", "__fpow", args)),
            "from_bits" if args.len() == 1 => Some(self.forward("int", "__bits_to_float", args)),
            _ => None,
        }
    }

    fn surface_float32(&mut self, f: &str, args: &[Value]) -> Option<Flow> {
        match f {
            "from_bits" if args.len() == 1 => Some(match self.forward("int", "__bits_to_f32", args) {
                Flow::Value(Value::Float(x)) => Flow::val(Value::Float((x as f32) as f64)),
                other => other,
            }),
            _ => None,
        }
    }

    fn surface_list(&mut self, f: &str, args: &[Value]) -> Option<Flow> {
        match f {
            "binary_search" if args.len() == 2 => {
                let items = args.first()?.as_iter_items()?;
                let target = args.get(1)?;
                let found = self.with_total_order(|order| {
                    let key_order = |e: &Value| -> i64 {
                        if e == target {
                            0
                        } else {
                            match order.cmp(e, target) {
                                Some(std::cmp::Ordering::Less) => -1,
                                _ => 1,
                            }
                        }
                    };
                    let (mut base, mut size) = (0usize, items.len());
                    while size > 1 {
                        let half = size / 2;
                        let mid = base + half;
                        if key_order(&items[mid]) <= 0 {
                            base = mid;
                        }
                        size -= half;
                    }
                    (!items.is_empty() && key_order(&items[base]) == 0).then(|| Box::new(Value::Int(base as i64)))
                });
                Some(found.map_or_else(|flow| flow, |r| Flow::val(Value::Option(r))))
            }
            _ => None,
        }
    }

    fn panic_flow(&mut self, msg: String) -> Flow {
        self.panicked.set(true);
        Flow::Abort(msg)
    }

    pub(crate) fn eval_matrix_binop(
        &mut self,
        op: BinOp,
        left_ty: &Ty,
        right_ty: &Ty,
        l: &Value,
        r: &Value,
    ) -> Option<Flow> {
        let (lm, rm) = (is_matrix_ty(left_ty), is_matrix_ty(right_ty));
        if !lm && !rm {
            return None;
        }
        if matches!(op, BinOp::ScaleMatrix) {
            let (m, k) = if lm { (l, r) } else { (r, l) };
            let k = match k {
                Value::Int(n) => Value::Float(*n as f64),
                other => other.clone(),
            };
            return Some(self.forward("matrix", "scale", &[m.clone(), k]));
        }
        if !(lm && rm) {
            return None;
        }
        let func = match op {
            BinOp::AddMatrix | BinOp::AddInt | BinOp::AddFloat => "__add",
            BinOp::SubMatrix | BinOp::SubInt | BinOp::SubFloat => "__sub",
            BinOp::MulMatrix | BinOp::MulInt | BinOp::MulFloat => "__mul",
            BinOp::DivInt | BinOp::DivFloat => "__div",
            _ => return None,
        };
        Some(self.forward("matrix", func, &[l.clone(), r.clone()]))
    }
}

pub(crate) fn is_matrix_ty(t: &Ty) -> bool {
    matches!(t, Ty::Matrix)
        || matches!(t, Ty::Applied(almide_lang::types::constructor::TypeConstructorId::Matrix, _))
}

#[derive(Clone, Copy)]
enum Num {
    Signed(i64),
    U64(u64),
    Float(f64),
    F32(f64),
}

impl Num {
    fn read(ty: &Ty, v: &Value) -> Option<Num> {
        match (ty, v) {
            (Ty::UInt64, Value::Int(n)) => Some(Num::U64(*n as u64)),
            (
                Ty::Int | Ty::Int8 | Ty::Int16 | Ty::Int32 | Ty::Int64 | Ty::UInt8 | Ty::UInt16 | Ty::UInt32,
                Value::Int(n),
            ) => Some(Num::Signed(*n)),
            (Ty::Float32, Value::Float(f)) => Some(Num::F32(*f)),
            (Ty::Float | Ty::Float64, Value::Float(f)) => Some(Num::Float(*f)),
            _ => None,
        }
    }
}

#[derive(Clone, Copy)]
enum Target {
    Int { ty: &'static str, lo: i64, hi: i64, bits: u32, signed: bool },
    UInt64,
    Float,
    Float32,
}

fn target_of(module: &str) -> Option<Target> {
    let int = |ty: &'static str, lo: i64, hi: i64, bits: u32, signed: bool| Target::Int { ty, lo, hi, bits, signed };
    Some(match module {
        "int" => int("Int", i64::MIN, i64::MAX, 64, true),
        "int64" => int("Int64", i64::MIN, i64::MAX, 64, true),
        "int8" => int("Int8", i8::MIN as i64, i8::MAX as i64, 8, true),
        "int16" => int("Int16", i16::MIN as i64, i16::MAX as i64, 16, true),
        "int32" => int("Int32", i32::MIN as i64, i32::MAX as i64, 32, true),
        "uint8" => int("UInt8", 0, u8::MAX as i64, 8, false),
        "uint16" => int("UInt16", 0, u16::MAX as i64, 16, false),
        "uint32" => int("UInt32", 0, u32::MAX as i64, 32, false),
        "uint64" => Target::UInt64,
        "float" => Target::Float,
        "float64" => Target::Float,
        "float32" => Target::Float32,
        _ => return None,
    })
}

#[derive(Clone, Copy)]
enum CarrierOp {
    Plain,
    Checked,
    Saturating,
    Wrapping,
}

fn carrier_op(func: &str) -> Option<CarrierOp> {
    Some(match func {
        "from" => CarrierOp::Plain,
        "from_checked" => CarrierOp::Checked,
        "from_saturating" => CarrierOp::Saturating,
        "from_wrapping" => CarrierOp::Wrapping,
        _ => return None,
    })
}

fn some_or_none(v: Option<Value>) -> Flow {
    Flow::val(Value::Option(v.map(Box::new)))
}

fn out_of_range(module: &str, ty: &str) -> Flow {
    Flow::Abort(format!("{module}.from: the value is not a number in the range of {ty}"))
}

fn carrier(module: &str, target: Target, op: CarrierOp, x: Num) -> Option<Flow> {
    Some(match (target, op) {
        (Target::Int { ty, lo, hi, .. }, CarrierOp::Plain) => {
            match int_exact(trunc(x)).filter(|n| (lo..=hi).contains(n)) {
                Some(n) => Flow::val(Value::Int(n)),
                None => out_of_range(module, ty),
            }
        }
        (Target::Int { lo, hi, .. }, CarrierOp::Checked) => {
            some_or_none(int_exact(x).filter(|n| (lo..=hi).contains(n)).map(Value::Int))
        }
        (Target::Int { lo, hi, .. }, CarrierOp::Saturating) => Flow::val(Value::Int(int_sat(x).clamp(lo, hi))),
        (Target::Int { bits, signed, .. }, CarrierOp::Wrapping) => {
            Flow::val(Value::Int(wrap_to(bits64(x)?, bits, signed)))
        }
        (Target::UInt64, CarrierOp::Plain) => match u64_exact(trunc(x)) {
            Some(u) => Flow::val(Value::Int(u as i64)),
            None => out_of_range(module, "UInt64"),
        },
        (Target::UInt64, CarrierOp::Checked) => some_or_none(u64_exact(x).map(|u| Value::Int(u as i64))),
        (Target::UInt64, CarrierOp::Saturating) => Flow::val(Value::Int(u64_sat(x) as i64)),
        (Target::UInt64, CarrierOp::Wrapping) => Flow::val(Value::Int(bits64(x)?)),
        (Target::Float, CarrierOp::Plain) => Flow::val(Value::Float(to_f64(x))),
        (Target::Float, CarrierOp::Checked) => some_or_none(f64_exact(x).map(Value::Float)),
        (Target::Float32, CarrierOp::Plain) => Flow::val(Value::Float(to_f32(x))),
        (Target::Float32, CarrierOp::Checked) => some_or_none(f32_exact(x).map(Value::Float)),
        (Target::Float | Target::Float32, CarrierOp::Saturating | CarrierOp::Wrapping) => return None,
    })
}

fn trunc(x: Num) -> Num {
    match x {
        Num::Float(f) => Num::Float(f.trunc()),
        Num::F32(f) => Num::F32(f.trunc()),
        other => other,
    }
}

fn int_exact(x: Num) -> Option<i64> {
    match x {
        Num::Signed(n) => Some(n),
        Num::U64(u) => i64::try_from(u).ok(),
        Num::Float(f) | Num::F32(f) => (f == f.trunc() && f >= -TWO63 && f < TWO63).then_some(f as i64),
    }
}

fn u64_exact(x: Num) -> Option<u64> {
    match x {
        Num::Signed(n) => u64::try_from(n).ok(),
        Num::U64(u) => Some(u),
        Num::Float(f) | Num::F32(f) => (f == f.trunc() && f >= 0.0 && f < TWO64).then_some(f as u64),
    }
}

fn int_sat(x: Num) -> i64 {
    match x {
        Num::Signed(n) => n,
        Num::U64(u) => i64::try_from(u).unwrap_or(i64::MAX),
        Num::Float(f) | Num::F32(f) => {
            if f.is_nan() {
                0
            } else if f >= TWO63 {
                i64::MAX
            } else if f <= -TWO63 {
                i64::MIN
            } else {
                f as i64
            }
        }
    }
}

fn u64_sat(x: Num) -> u64 {
    match x {
        Num::Signed(n) => u64::try_from(n).unwrap_or(0),
        Num::U64(u) => u,
        Num::Float(f) | Num::F32(f) => f as u64,
    }
}

fn bits64(x: Num) -> Option<i64> {
    match x {
        Num::Signed(n) => Some(n),
        Num::U64(u) => Some(u as i64),
        Num::Float(_) | Num::F32(_) => None,
    }
}

fn wrap_to(b: i64, bits: u32, signed: bool) -> i64 {
    if bits >= 64 {
        return b;
    }
    let u = b & ((1i64 << bits) - 1);
    if signed && u >= (1i64 << (bits - 1)) {
        u - (1i64 << bits)
    } else {
        u
    }
}

fn u64_to_f64(u: u64) -> f64 {
    if (u as i64) >= 0 {
        (u as i64) as f64
    } else {
        let hf = ((u / 2) as i64) as f64;
        hf + hf + ((u % 2) as i64) as f64
    }
}

fn u64_to_f32(u: u64) -> f64 {
    if (u as i64) >= 0 {
        ((u as i64) as f32) as f64
    } else {
        let hf = ((u / 2) as i64) as f64;
        ((hf + hf + ((u % 2) as i64) as f64) as f32) as f64
    }
}

fn to_f64(x: Num) -> f64 {
    match x {
        Num::Signed(n) => n as f64,
        Num::U64(u) => u64_to_f64(u),
        Num::Float(f) | Num::F32(f) => f,
    }
}

fn f64_exact(x: Num) -> Option<f64> {
    match x {
        Num::Signed(n) => {
            let f = n as f64;
            (f < TWO63 && f as i64 == n).then_some(f)
        }
        Num::U64(u) => {
            let f = u64_to_f64(u);
            (u64_exact(Num::Float(f)) == Some(u)).then_some(f)
        }
        Num::Float(f) | Num::F32(f) => (!f.is_nan()).then_some(f),
    }
}

fn to_f32(x: Num) -> f64 {
    match x {
        Num::Signed(n) => (n as f32) as f64,
        Num::U64(u) => u64_to_f32(u),
        Num::Float(f) => (f as f32) as f64,
        Num::F32(f) => f,
    }
}

fn f32_exact(x: Num) -> Option<f64> {
    match x {
        Num::Signed(n) => {
            let back = (n as f32) as f64;
            (back < TWO63 && back as i64 == n).then_some(back)
        }
        Num::U64(u) => {
            let f = u64_to_f32(u);
            (u64_exact(Num::Float(f)) == Some(u)).then_some(f)
        }
        Num::Float(f) => {
            let back = (f as f32) as f64;
            (!f.is_nan() && !f.is_infinite() && back == f).then_some(back)
        }
        Num::F32(f) => (!f.is_nan()).then_some(f),
    }
}

fn prefix_radix(b: u8) -> i64 {
    match b {
        b'x' | b'X' => 16,
        b'o' | b'O' => 8,
        b'b' | b'B' => 2,
        _ => 0,
    }
}

fn digit_value(b: u8) -> i64 {
    match b {
        b'0'..=b'9' => (b - b'0') as i64,
        b'a'..=b'z' => (b - b'a') as i64 + 10,
        b'A'..=b'Z' => (b - b'A') as i64 + 10,
        _ => 99,
    }
}

fn surface_string(f: &str, args: &[Value]) -> Option<Flow> {
    match (f, args) {
        ("from_codepoint", [Value::Int(n)]) => {
            let n = *n;
            let c = if !(0..=1114111).contains(&n) || (55296..=57343).contains(&n) {
                None
            } else {
                Some(Value::str(char::from_u32(n as u32)?.to_string()))
            };
            Some(some_or_none(c))
        }
        _ => None,
    }
}

fn surface_datetime(f: &str, args: &[Value]) -> Option<Flow> {
    match (f, args) {
        ("now_ms", []) => {
            let ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as i64;
            Some(Flow::val(Value::Int(ms)))
        }
        _ => None,
    }
}

impl<'a> Interpreter<'a> {
    fn surface_io(&mut self, f: &str, args: &[Value]) -> Option<Flow> {
        if let ("print" | "eprint", [Value::Str(s)]) = (f, args) {
            let stream = if f == "print" { &mut self.stdout } else { &mut self.stderr };
            stream.push_str(s);
            return Some(Flow::val(Value::Unit));
        }
        if !args.is_empty() {
            return None;
        }
        let fd = match f {
            "stdin" => 0,
            "stdout" => 1,
            "stderr" => 2,
            _ => return None,
        };
        Some(Flow::val(Value::Int(fd)))
    }

    pub(crate) fn eval_io_stream_write(&mut self, module: Sym, func: Sym, args: &[IrExpr], evaled: &[Value]) -> Option<Flow> {
        if module.as_str() != "io" || func.as_str() != "write" {
            return None;
        }
        let ([handle, _], [_, data]) = (args, evaled) else { return None };
        let Ty::Named(name, _) = &handle.ty else { return None };
        let to_stdout = match name.as_str() {
            "Stdout" | "io.Stdout" => true,
            "Stderr" | "io.Stderr" => false,
            _ => return None,
        };
        let Ok(text) = String::from_utf8(octets(data)?) else {
            return Some(Flow::Unsupported("io.write: bytes that are not UTF-8 on a captured text stream".to_string()));
        };
        let stream = if to_stdout { &mut self.stdout } else { &mut self.stderr };
        stream.push_str(&text);
        Some(Flow::val(Value::Result(Ok(Box::new(Value::Unit)))))
    }
}

fn surface_deque(f: &str, args: &[Value]) -> Option<Flow> {
    let deque = |front: Vec<Value>, back: Vec<Value>| Value::Record {
        name: Some(sym("Deque")),
        fields: Rc::new(vec![(sym("front"), Value::list(front)), (sym("back"), Value::list(back))]),
    };
    let halves = |d: &Value| -> Option<(Vec<Value>, Vec<Value>)> {
        let Value::Record { fields, .. } = d else { return None };
        let field = |name: &str| fields.iter().find(|(k, _)| k.as_str() == name).and_then(|(_, v)| v.as_iter_items());
        Some((field("front")?, field("back")?))
    };
    Some(Flow::val(match (f, args) {
        ("new", []) => deque(Vec::new(), Vec::new()),
        ("from_list", [xs]) => deque(Vec::new(), xs.as_iter_items()?),
        ("to_list", [d]) => {
            let (mut front, back) = halves(d)?;
            front.reverse();
            front.extend(back);
            Value::list(front)
        }
        ("len", [d]) => {
            let (front, back) = halves(d)?;
            Value::Int((front.len() + back.len()) as i64)
        }
        ("is_empty", [d]) => {
            let (front, back) = halves(d)?;
            Value::Bool(front.is_empty() && back.is_empty())
        }
        _ => return None,
    }))
}

#[derive(Clone, Copy)]
struct ReadEnc {
    width: usize,
    big_endian: bool,
    kind: u8,
}

fn read_enc(suffix: &str) -> Option<ReadEnc> {
    let (kind_bits, big_endian) = match suffix.rsplit_once('_') {
        Some((k, "le")) => (k, Some(false)),
        Some((k, "be")) => (k, Some(true)),
        _ => (suffix, None),
    };
    let (kind, digits) = kind_bits.split_at_checked(1)?;
    let kind = match kind {
        "u" => b'u',
        "i" => b'i',
        "f" => b'f',
        _ => return None,
    };
    let width = match digits.parse::<usize>().ok()? {
        8 => 1,
        16 => 2,
        32 => 4,
        64 => 8,
        _ => return None,
    };
    if kind == b'f' && width < 4 {
        return None;
    }
    match (width, big_endian) {
        (1, None) => Some(ReadEnc { width, big_endian: false, kind }),
        (1, Some(_)) | (_, None) => None,
        (_, Some(big_endian)) => Some(ReadEnc { width, big_endian, kind }),
    }
}

fn octets(v: &Value) -> Option<Vec<u8>> {
    let Value::List(xs) = v else { return None };
    xs.iter()
        .map(|x| match x {
            Value::Int(n) => Some(*n as u8),
            _ => None,
        })
        .collect()
}

fn read_at(b: &[u8], pos: i64, enc: ReadEnc) -> Option<Value> {
    let w = enc.width;
    if !(0..=b.len() as i64 - w as i64).contains(&pos) {
        return None;
    }
    let p = pos as usize;
    let mut raw: u64 = 0;
    for i in 0..w {
        let octet = if enc.big_endian { b[p + i] } else { b[p + w - 1 - i] };
        raw = (raw << 8) | octet as u64;
    }
    Some(match (enc.kind, w) {
        (b'f', 4) => Value::Float(f32::from_bits(raw as u32) as f64),
        (b'f', _) => Value::Float(f64::from_bits(raw)),
        (b'i', 8) | (b'u', 8) => Value::Int(raw as i64),
        (b'i', _) => {
            let shift = 64 - 8 * w as u32;
            Value::Int(((raw << shift) as i64) >> shift)
        }
        _ => Value::Int(raw as i64),
    })
}

fn surface_bytes(f: &str, args: &[Value]) -> Option<Flow> {
    if f == "next_bytes" {
        let [b, Value::Int(pos), Value::Int(n)] = args else { return None };
        let b = octets(b)?;
        let (pos, n) = (*pos, *n);
        let window = usize::try_from(pos)
            .ok()
            .zip(usize::try_from(n).ok())
            .filter(|(p, n)| p.checked_add(*n).is_some_and(|e| e <= b.len()));
        let (v, next) = match window {
            Some((p, k)) => {
                let slice = b[p..p + k].iter().map(|o| Value::Int(*o as i64)).collect();
                (Some(Value::list(slice)), pos + n)
            }
            None => (None, pos),
        };
        return Some(Flow::val(Value::tuple(vec![Value::Option(v.map(Box::new)), Value::Int(next)])));
    }
    let (is_next, suffix) = match f.strip_prefix("get_") {
        Some(s) => (false, s),
        None => (true, f.strip_prefix("next_")?),
    };
    let enc = read_enc(suffix)?;
    let [b, Value::Int(pos)] = args else { return None };
    let v = read_at(&octets(b)?, *pos, enc);
    if !is_next {
        return Some(some_or_none(v));
    }
    let next = if v.is_some() { *pos + enc.width as i64 } else { *pos };
    Some(Flow::val(Value::tuple(vec![Value::Option(v.map(Box::new)), Value::Int(next)])))
}
