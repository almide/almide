use std::rc::Rc;

use almide_ir::VarId;

use crate::value::Value;

pub(crate) fn writes_back(module: &str, func: &str) -> bool {
    if module == "bytes" && bytes_write_op(func).is_some() {
        return true;
    }
    matches!(
        (module, func),
        ("list", "push")
            | ("list", "pop")
            | ("list", "clear")
            | ("map", "clear")
            | ("string", "push")
            | ("string", "clear")
            | ("bytes", "push")
            | ("bytes", "pop")
            | ("bytes", "clear")
    )
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Enc {
    width: usize,
    big_endian: bool,
    float: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum BytesWrite {
    Append(Enc),
    Set(Enc),
    Put(Enc),
    PutBool,
    AppendBytes,
    WriteBool,
    Fill,
    CopyFrom,
    CopyWithin,
    AppendZeros,
}

fn enc_of(suffix: &str) -> Option<Enc> {
    let (kind, big_endian) = split_order_suffix(suffix);
    let (float, width) = scalar_kind(kind)?;
    if float && width < 2 {
        return None;
    }
    match (width, big_endian) {
        (1, None) => Some(Enc { width: 1, big_endian: false, float }),
        (_, Some(big_endian)) => Some(Enc { width, big_endian, float }),
        _ => None,
    }
}

fn split_order_suffix(suffix: &str) -> (&str, Option<bool>) {
    match suffix.rsplit_once('_') {
        Some((k, "le")) => (k, Some(false)),
        Some((k, "be")) => (k, Some(true)),
        _ => (suffix, None),
    }
}

fn scalar_kind(kind: &str) -> Option<(bool, usize)> {
    let (tag, digits) = kind.split_at_checked(1)?;
    let float = match tag {
        "u" | "i" => false,
        "f" => true,
        _ => return None,
    };
    let width = match digits.parse::<usize>().ok()? {
        8 => 1,
        16 => 2,
        32 => 4,
        64 => 8,
        _ => return None,
    };
    Some((float, width))
}

pub(crate) fn bytes_write_op(func: &str) -> Option<BytesWrite> {
    let func = func.strip_prefix("__").unwrap_or(func);
    named_write_op(func).or_else(|| encoded_write_op(func))
}

fn named_write_op(func: &str) -> Option<BytesWrite> {
    let op = match func {
        "append_zeros" => BytesWrite::AppendZeros,
        "append_bool" => BytesWrite::WriteBool,
        "put_bool" => BytesWrite::PutBool,
        "append_bytes" => BytesWrite::AppendBytes,
        "fill" => BytesWrite::Fill,
        "copy_from" => BytesWrite::CopyFrom,
        "copy_within" => BytesWrite::CopyWithin,
        _ => return None,
    };
    Some(op)
}

fn encoded_write_op(func: &str) -> Option<BytesWrite> {
    if let Some(s) = func.strip_prefix("append_") {
        return enc_of(s).map(BytesWrite::Append);
    }
    if let Some(s) = func.strip_prefix("put_") {
        return enc_of(s).map(BytesWrite::Put);
    }
    let s = func.strip_prefix("set_")?;
    enc_of(s).map(BytesWrite::Set)
}

pub(crate) fn put_out_of_range(module: &str, func: &str, slot: &Value, rest: &[Value]) -> Option<String> {
    if module != "bytes" {
        return None;
    }
    let width = match bytes_write_op(func)? {
        BytesWrite::Put(enc) => enc.width as i64,
        BytesWrite::PutBool => 1,
        _ => return None,
    };
    let Value::List(xs) = slot else { return None };
    let Some(Value::Int(pos)) = rest.first() else { return None };
    let len = xs.len() as i64;
    (*pos < 0 || *pos > len - width)
        .then(|| format!("bytes.{}: {width}-byte write at {pos} is out of range for length {len}", written_name(func)))
}

fn written_name(func: &str) -> String {
    let Some(rest) = func.strip_prefix("put_") else { return func.to_string() };
    let (kind, form) = match rest {
        "u8" => ("int", "U8".to_string()),
        "i8" => ("int", "I8".to_string()),
        _ => {
            let Some((w, order)) = rest.split_once('_') else { return func.to_string() };
            let kind = if w.starts_with('f') { "float" } else { "int" };
            let order = match order { "le" => "Le", "be" => "Be", _ => return func.to_string() };
            (kind, format!("{}{order}", w.to_uppercase()))
        }
    };
    format!("put_{kind}(.., {form})")
}

fn f16_bits(x: f64) -> u16 {
    let bits = x.to_bits();
    let sign = ((bits >> 63) as u16) << 15;
    let exp = ((bits >> 52) & 0x7ff) as i64;
    let mant = bits & ((1u64 << 52) - 1);
    if exp == 0x7ff {
        return if mant != 0 { 0x7E00 } else { sign | 0x7C00 };
    }
    if exp == 0 {
        return sign;
    }
    let e = exp - 1023 + 15;
    let m = (1u64 << 52) | mant;
    let shift = if e >= 1 { 42 } else { 42 + (1 - e) };
    if shift > 53 {
        return sign;
    }
    let q = m >> shift;
    let r = m & ((1u64 << shift) - 1);
    let half = 1u64 << (shift - 1);
    let q = if r > half || (r == half && (q & 1) == 1) { q + 1 } else { q };
    let out = if e >= 1 { ((e as u64) << 10) + (q - (1 << 10)) } else { q };
    if out >= 0x7C00 { sign | 0x7C00 } else { sign | out as u16 }
}

fn encode(enc: Enc, v: &Value) -> Option<Vec<u8>> {
    let mut out = if enc.float {
        let Value::Float(f) = v else { return None };
        match enc.width {
            2 => f16_bits(*f).to_le_bytes().to_vec(),
            4 if f.is_nan() => 0x7FC0_0000u32.to_le_bytes().to_vec(),
            8 if f.is_nan() => 0x7FF8_0000_0000_0000u64.to_le_bytes().to_vec(),
            4 => (*f as f32).to_le_bytes().to_vec(),
            8 => f.to_le_bytes().to_vec(),
            _ => return None,
        }
    } else {
        let Value::Int(n) = v else { return None };
        n.to_le_bytes()[..enc.width].to_vec()
    };
    if enc.big_endian {
        out.reverse();
    }
    Some(out)
}

pub(crate) fn receiver_var(recv: &almide_ir::IrExpr) -> Option<VarId> {
    match &recv.kind {
        almide_ir::IrExprKind::Var { id } => Some(*id),
        _ => None,
    }
}

pub(crate) fn apply(module: &str, func: &str, slot: &mut Value, rest: Vec<Value>) -> Option<Value> {
    match module {
        "list" => apply_list(func, slot, rest),
        "map" => apply_map(func, slot),
        "string" => apply_string(func, slot, rest),
        "bytes" => apply_bytes(func, slot, rest),
        _ => None,
    }
}

fn apply_list(func: &str, slot: &mut Value, rest: Vec<Value>) -> Option<Value> {
    let Value::List(rc) = slot else { return None };
    let xs = Rc::make_mut(rc);
    match func {
        "push" => {
            xs.push(rest.into_iter().next()?);
            Some(Value::Unit)
        }
        "pop" => Some(Value::Option(xs.pop().map(Box::new))),
        "clear" => {
            xs.clear();
            Some(Value::Unit)
        }
        _ => None,
    }
}

fn apply_map(func: &str, slot: &mut Value) -> Option<Value> {
    let Value::Map(rc) = slot else { return None };
    let entries = Rc::make_mut(rc);
    match func {
        "clear" => {
            entries.clear();
            Some(Value::Unit)
        }
        _ => None,
    }
}

fn apply_string(func: &str, slot: &mut Value, rest: Vec<Value>) -> Option<Value> {
    let Value::Str(rc) = slot else { return None };
    let s = Rc::make_mut(rc);
    match func {
        "push" => {
            let Value::Str(suffix) = rest.into_iter().next()? else {
                return None;
            };
            s.push_str(&suffix);
            Some(Value::Unit)
        }
        "clear" => {
            s.clear();
            Some(Value::Unit)
        }
        _ => None,
    }
}

fn apply_bytes(func: &str, slot: &mut Value, rest: Vec<Value>) -> Option<Value> {
    let Value::List(rc) = slot else { return None };
    let xs = Rc::make_mut(rc);
    match func {
        "push" => {
            let Value::Int(v) = rest.into_iter().next()? else {
                return None;
            };
            xs.push(Value::Int((v as u8) as i64));
            Some(Value::Unit)
        }
        "clear" => {
            xs.clear();
            Some(Value::Unit)
        }
        "pop" => Some(Value::Option(xs.pop().map(Box::new))),
        _ => apply_bytes_write(bytes_write_op(func)?, xs, rest),
    }
}

fn raw(xs: &[Value]) -> Option<Vec<u8>> {
    xs.iter()
        .map(|e| match e {
            Value::Int(n) => Some(*n as u8),
            _ => None,
        })
        .collect()
}

fn splice(xs: &mut [Value], pos: i64, src: &[u8]) {
    let p = pos as usize;
    if p.checked_add(src.len()).is_none_or(|end| end > xs.len()) {
        return;
    }
    for (i, b) in src.iter().enumerate() {
        xs[p + i] = Value::Int(*b as i64);
    }
}

fn apply_bytes_write(op: BytesWrite, xs: &mut Vec<Value>, rest: Vec<Value>) -> Option<Value> {
    let mut it = rest.into_iter();
    match op {
        BytesWrite::Append(enc) => {
            let src = encode(enc, &it.next()?)?;
            append_bytes(xs, &src);
        }
        BytesWrite::Set(enc) | BytesWrite::Put(enc) => {
            let Value::Int(pos) = it.next()? else { return None };
            let src = encode(enc, &it.next()?)?;
            splice(xs, pos, &src);
        }
        BytesWrite::PutBool => {
            let Value::Int(pos) = it.next()? else { return None };
            let Value::Bool(v) = it.next()? else { return None };
            splice(xs, pos, &[u8::from(v)]);
        }
        BytesWrite::AppendBytes => {
            let Value::List(src) = it.next()? else { return None };
            xs.extend(src.iter().cloned());
        }
        BytesWrite::AppendZeros => {
            let Value::Int(n) = it.next()? else { return None };
            let Ok(n) = usize::try_from(n) else { return Some(Value::Unit) };
            if xs.try_reserve(n).is_ok() {
                xs.resize(xs.len() + n, Value::Int(0));
            }
        }
        named @ (BytesWrite::WriteBool
        | BytesWrite::Fill
        | BytesWrite::CopyFrom
        | BytesWrite::CopyWithin) => return apply_named_bytes_write(named, xs, &mut it),
    }
    Some(Value::Unit)
}

fn append_bytes(xs: &mut Vec<Value>, src: &[u8]) {
    xs.extend(src.iter().map(|b| Value::Int(*b as i64)));
}

fn apply_named_bytes_write(
    op: BytesWrite,
    xs: &mut Vec<Value>,
    it: &mut std::vec::IntoIter<Value>,
) -> Option<Value> {
    match op {
        BytesWrite::WriteBool => {
            let Value::Bool(v) = it.next()? else { return None };
            xs.push(Value::Int(i64::from(v)));
        }
        BytesWrite::Fill => {
            let Value::Int(v) = it.next()? else { return None };
            let v = Value::Int((v as u8) as i64);
            xs.fill(v);
        }
        BytesWrite::CopyFrom => return bytes_copy_from(xs, it),
        BytesWrite::CopyWithin => return bytes_copy_within(xs, it),
        _ => return None,
    }
    Some(Value::Unit)
}

fn bytes_copy_from(xs: &mut [Value], it: &mut std::vec::IntoIter<Value>) -> Option<Value> {
    let Value::List(src) = it.next()? else { return None };
    let Value::Int(dst_off) = it.next()? else { return None };
    let Value::Int(src_off) = it.next()? else { return None };
    let Value::Int(len) = it.next()? else { return None };
    let src = raw(&src)?;
    if len <= 0 || dst_off < 0 || src_off < 0 {
        return Some(Value::Unit);
    }
    let (d, s) = (dst_off as usize, src_off as usize);
    if d >= xs.len() || s >= src.len() {
        return Some(Value::Unit);
    }
    let n = (len as usize).min(xs.len() - d).min(src.len() - s);
    for i in 0..n {
        xs[d + i] = Value::Int(src[s + i] as i64);
    }
    Some(Value::Unit)
}

fn bytes_copy_within(xs: &mut [Value], it: &mut std::vec::IntoIter<Value>) -> Option<Value> {
    let Value::Int(src_start) = it.next()? else { return None };
    let Value::Int(src_end) = it.next()? else { return None };
    let Value::Int(dst) = it.next()? else { return None };
    let cur = raw(xs)?;
    let Ok(s) = usize::try_from(src_start) else { return Some(Value::Unit) };
    let Ok(d) = usize::try_from(dst) else { return Some(Value::Unit) };
    let e = usize::try_from(src_end).map_or(cur.len(), |e| e.min(cur.len()));
    if s >= e {
        return Some(Value::Unit);
    }
    if d.checked_add(e - s).is_none_or(|end| end > cur.len()) {
        return Some(Value::Unit);
    }
    for i in 0..(e - s) {
        xs[d + i] = Value::Int(cur[s + i] as i64);
    }
    Some(Value::Unit)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ints(xs: &[i64]) -> Value {
        Value::list(xs.iter().map(|n| Value::Int(*n)).collect())
    }

    fn as_ints(v: &Value) -> Vec<i64> {
        match v {
            Value::List(xs) => xs
                .iter()
                .map(|e| match e {
                    Value::Int(n) => *n,
                    _ => panic!("non-int element"),
                })
                .collect(),
            _ => panic!("not a list"),
        }
    }

    fn map_of(pairs: &[(i64, i64)]) -> Value {
        Value::Map(Rc::new(
            pairs.iter().map(|(k, v)| (Value::Int(*k), Value::Int(*v))).collect(),
        ))
    }

    fn pairs(v: &Value) -> Vec<(i64, i64)> {
        match v {
            Value::Map(e) => e
                .iter()
                .map(|(k, v)| match (k, v) {
                    (Value::Int(k), Value::Int(v)) => (*k, *v),
                    _ => panic!("non-int entry"),
                })
                .collect(),
            _ => panic!("not a map"),
        }
    }

    #[test]
    fn list_push_appends_and_returns_unit() {
        let mut slot = ints(&[1, 2]);
        let out = apply("list", "push", &mut slot, vec![Value::Int(3)]).unwrap();
        assert_eq!(as_ints(&slot), vec![1, 2, 3]);
        assert_eq!(out, Value::Unit);
    }

    #[test]
    fn list_pop_returns_the_removed_element() {
        let mut slot = ints(&[1, 2, 3]);
        let out = apply("list", "pop", &mut slot, vec![]).unwrap();
        assert_eq!(as_ints(&slot), vec![1, 2]);
        assert_eq!(out, Value::Option(Some(Box::new(Value::Int(3)))));
    }

    #[test]
    fn list_pop_on_empty_is_none_not_an_error() {
        let mut slot = ints(&[]);
        let out = apply("list", "pop", &mut slot, vec![]).unwrap();
        assert_eq!(as_ints(&slot), Vec::<i64>::new());
        assert_eq!(out, Value::Option(None));
    }

    #[test]
    fn a_clone_taken_before_the_push_keeps_its_own_elements() {
        let mut slot = ints(&[1, 2, 3]);
        let alias = slot.clone();
        apply("list", "push", &mut slot, vec![Value::Int(99)]).unwrap();
        assert_eq!(as_ints(&slot), vec![1, 2, 3, 99]);
        assert_eq!(as_ints(&alias), vec![1, 2, 3]);
    }

    #[test]
    fn a_clone_taken_before_the_clear_keeps_its_own_elements() {
        let mut slot = ints(&[1, 2, 3]);
        let alias = slot.clone();
        apply("list", "clear", &mut slot, vec![]).unwrap();
        assert_eq!(as_ints(&slot), Vec::<i64>::new());
        assert_eq!(as_ints(&alias), vec![1, 2, 3]);
    }

    #[test]
    fn a_sole_owner_push_does_not_reallocate_the_container() {
        let mut slot = Value::list(Vec::with_capacity(8));
        let Value::List(rc) = &slot else { panic!() };
        let before = Rc::as_ptr(rc);
        for i in 0..4 {
            apply("list", "push", &mut slot, vec![Value::Int(i)]).unwrap();
        }
        let Value::List(rc) = &slot else { panic!() };
        assert_eq!(before, Rc::as_ptr(rc), "push cloned a uniquely-owned list");
        assert_eq!(as_ints(&slot), vec![0, 1, 2, 3]);
    }

    #[test]
    fn string_push_appends_a_suffix_not_a_char() {
        let mut slot = Value::str("ab");
        apply("string", "push", &mut slot, vec![Value::str("cd")]).unwrap();
        assert_eq!(slot, Value::str("abcd"));
    }

    #[test]
    fn bytes_push_truncates_to_a_byte_like_the_native_cast() {
        let mut slot = ints(&[]);
        apply("bytes", "push", &mut slot, vec![Value::Int(256)]).unwrap();
        apply("bytes", "push", &mut slot, vec![Value::Int(-1)]).unwrap();
        assert_eq!(as_ints(&slot), vec![0, 255]);
    }

    #[test]
    fn clear_empties_every_container_kind() {
        let mut l = ints(&[1, 2]);
        apply("list", "clear", &mut l, vec![]).unwrap();
        assert_eq!(as_ints(&l), Vec::<i64>::new());
        let mut b = ints(&[1]);
        apply("bytes", "clear", &mut b, vec![]).unwrap();
        assert_eq!(as_ints(&b), Vec::<i64>::new());
        let mut s = Value::str("x");
        apply("string", "clear", &mut s, vec![]).unwrap();
        assert_eq!(s, Value::str(String::new()));
        let mut m = map_of(&[(1, 1)]);
        apply("map", "clear", &mut m, vec![]).unwrap();
        assert!(pairs(&m).is_empty());
    }

    #[test]
    fn a_receiver_of_the_wrong_shape_is_rejected() {
        let mut slot = Value::Int(1);
        assert!(apply("list", "push", &mut slot, vec![Value::Int(2)]).is_none());
        let mut slot = ints(&[1]);
        assert!(apply("list", "sort", &mut slot, vec![]).is_none());
    }

    #[test]
    fn every_written_back_op_is_an_intercepted_op() {
        for (m, f) in [
            ("list", "push"),
            ("list", "pop"),
            ("list", "clear"),
            ("map", "clear"),
            ("string", "push"),
            ("string", "clear"),
            ("bytes", "push"),
            ("bytes", "clear"),
        ] {
            assert!(writes_back(m, f), "{m}.{f} missing from the tier table");
            assert!(
                crate::hofs::is_inplace_mutating_op(m, f),
                "{m}.{f} writes back but is never intercepted — dead code"
            );
        }
    }

    fn write(func: &str, buf: &[i64], rest: Vec<Value>) -> Vec<i64> {
        let mut slot = ints(buf);
        assert_eq!(
            apply("bytes", func, &mut slot, rest),
            Some(Value::Unit),
            "bytes.{func} did not model"
        );
        as_ints(&slot)
    }

    #[test]
    fn every_stdlib_bytes_writer_is_modeled() {
        let mut seen = 0usize;
        let mut missing: Vec<String> = Vec::new();
        for line in almide_lang::embedded::SRC_BYTES.lines() {
            let t = line.trim_start();
            let Some(rest) = t.strip_prefix("fn ").or_else(|| t.strip_prefix("pub fn ")).or_else(|| t.strip_prefix("mod fn ")) else {
                continue;
            };
            let name = rest.split('(').next().unwrap_or("").trim();
            if !t.trim_end().ends_with("= _") {
                continue;
            }
            let name = name.strip_prefix("__").unwrap_or(name);
            if !(name.starts_with("set_") || name.starts_with("append_")) {
                continue;
            }
            seen += 1;
            if bytes_write_op(name).is_none() {
                missing.push(name.to_string());
            }
        }
        assert!(seen >= 30, "only {seen} prefix writers found — did the scrape break?");
        assert!(missing.is_empty(), "unmodeled bytes writers: {missing:?}");
        for f in ["fill", "copy_from", "copy_within"] {
            assert!(bytes_write_op(f).is_some(), "bytes.{f} unmodeled");
            assert!(writes_back("bytes", f), "bytes.{f} not in the tier table");
            assert!(crate::hofs::is_inplace_mutating_op("bytes", f), "bytes.{f} not intercepted");
        }
        for f in ["append_u32_le", "set_f64_be", "set_u8"] {
            assert!(writes_back("bytes", f), "bytes.{f} not in the tier table");
            assert!(crate::hofs::is_inplace_mutating_op("bytes", f), "bytes.{f} not intercepted");
        }
    }

    #[test]
    fn a_nan_append_is_canonical_on_every_host() {
        let sign_set_nan = f64::from_bits(0xFFF8_0000_0000_0001);
        assert!(sign_set_nan.is_nan());
        assert_eq!(
            write("append_f64_le", &[], vec![Value::Float(sign_set_nan)]),
            0x7FF8_0000_0000_0000u64.to_le_bytes().map(|b| b as i64),
            "f64 append must write the canonical NaN, never the raw payload"
        );
        assert_eq!(
            write("append_f32_le", &[], vec![Value::Float(sign_set_nan)]),
            0x7FC0_0000u32.to_le_bytes().map(|b| b as i64),
            "f32 append must write the canonical NaN, never the demoted raw payload"
        );
        assert_eq!(
            write("append_f64_be", &[], vec![Value::Float(sign_set_nan)]),
            0x7FF8_0000_0000_0000u64.to_be_bytes().map(|b| b as i64),
        );
        assert_eq!(
            write("append_f64_le", &[], vec![Value::Float(1.5)]),
            1.5f64.to_le_bytes().map(|b| b as i64)
        );
    }

    #[test]
    fn append_encodes_width_and_order() {
        assert_eq!(write("append_u32_le", &[], vec![Value::Int(258)]), [2, 1, 0, 0]);
        assert_eq!(write("append_u32_be", &[], vec![Value::Int(258)]), [0, 0, 1, 2]);
        assert_eq!(write("append_u8", &[9], vec![Value::Int(0x1FF)]), [9, 255]);
        assert_eq!(write("append_i16_le", &[], vec![Value::Int(-2)]), [254, 255]);
        assert_eq!(write("append_i16_be", &[], vec![Value::Int(-2)]), [255, 254]);
        assert_eq!(write("append_u16_le", &[], vec![Value::Int(-2)]), [254, 255]);
        assert_eq!(write("append_i64_be", &[], vec![Value::Int(1)]), [0, 0, 0, 0, 0, 0, 0, 1]);
        assert_eq!(write("append_f32_le", &[], vec![Value::Float(1.5)]), [0, 0, 0xC0, 0x3F]);
        assert_eq!(write("append_f64_be", &[], vec![Value::Float(1.5)]), [0x3F, 0xF8, 0, 0, 0, 0, 0, 0]);
    }

    #[test]
    fn set_splices_in_place_and_out_of_range_is_a_silent_no_op() {
        assert_eq!(write("set_u32_le", &[0, 0, 0, 0, 9], vec![Value::Int(0), Value::Int(258)]), [
            2, 1, 0, 0, 9
        ]);
        assert_eq!(write("set_u32_be", &[0, 0, 0, 0, 9], vec![Value::Int(1), Value::Int(258)]), [
            0, 0, 0, 1, 2
        ]);
        assert_eq!(write("set_u32_le", &[1, 2, 3], vec![Value::Int(0), Value::Int(258)]), [1, 2, 3]);
        assert_eq!(write("set_u32_le", &[1, 2, 3, 4], vec![Value::Int(1), Value::Int(258)]), [
            1, 2, 3, 4
        ]);
        assert_eq!(write("set_u32_le", &[1, 2, 3, 4], vec![Value::Int(-1), Value::Int(258)]), [
            1, 2, 3, 4
        ]);
        assert_eq!(write("set_u8", &[1, 2, 3], vec![Value::Int(1), Value::Int(0x1FF)]), [1, 255, 3]);
        assert_eq!(write("set_u8", &[1, 2, 3], vec![Value::Int(3), Value::Int(7)]), [1, 2, 3]);
        assert_eq!(write("set_u8", &[1, 2, 3], vec![Value::Int(2), Value::Int(7)]), [1, 2, 7]);
    }

    #[test]
    fn cursor_writers_match_their_native_shape() {
        assert_eq!(write("append_bool", &[], vec![Value::Bool(true)]), [1]);
        assert_eq!(write("append_zeros", &[9], vec![Value::Int(2)]), [9, 0, 0]);
        assert_eq!(write("append_zeros", &[9], vec![Value::Int(-1)]), [9]);
        assert_eq!(write("append_bool", &[9], vec![Value::Bool(false)]), [9, 0]);
    }

    #[test]
    fn the_matrix_writers_model_their_bodies() {
        assert_eq!(write("put_u16_be", &[0, 0, 0], vec![Value::Int(1), Value::Int(258)]), [0, 1, 2]);
        assert_eq!(write("put_i8", &[0], vec![Value::Int(0), Value::Int(-2)]), [254]);
        assert_eq!(write("put_bool", &[0, 0], vec![Value::Int(1), Value::Bool(true)]), [0, 1]);
        assert_eq!(write("put_f16_le", &[0, 0], vec![Value::Int(0), Value::Float(1.0)]), [0, 60]);
        assert_eq!(write("append_f16_be", &[], vec![Value::Float(65520.0)]), [124, 0]);
        assert_eq!(write("append_f16_le", &[], vec![Value::Float(f64::NAN)]), [0, 126]);
        assert_eq!(write("append_bytes", &[1], vec![ints(&[2, 3])]), [1, 2, 3]);
        let mut slot = ints(&[4, 5]);
        assert_eq!(apply("bytes", "pop", &mut slot, vec![]), Some(Value::Option(Some(Box::new(Value::Int(5))))));
        assert_eq!(as_ints(&slot), [4]);
        let at = |pos: i64, len: usize| put_out_of_range("bytes", "put_u32_le", &ints(&vec![0; len]), &[Value::Int(pos)]);
        assert!(at(0, 4).is_none());
        assert_eq!(at(1, 4).as_deref(), Some("bytes.put_int(.., U32Le): 4-byte write at 1 is out of range for length 4"));
        assert!(at(-1, 8).is_some());
        assert!(put_out_of_range("bytes", "set_u32_le", &ints(&[0]), &[Value::Int(5)]).is_none());
    }

    #[test]
    fn fill_overwrites_without_growing() {
        assert_eq!(write("fill", &[1, 2, 3], vec![Value::Int(0x1FF)]), [255, 255, 255]);
        assert!(write("fill", &[], vec![Value::Int(7)]).is_empty());
    }

    #[test]
    fn copy_from_clamps_to_the_shorter_tail() {
        let src = ints(&[7, 8, 9]);
        assert_eq!(
            write("copy_from", &[0, 0, 0, 0], vec![
                src.clone(),
                Value::Int(1),
                Value::Int(0),
                Value::Int(99)
            ]),
            [0, 7, 8, 9]
        );
        assert_eq!(
            write("copy_from", &[0, 0, 0], vec![
                src.clone(),
                Value::Int(1),
                Value::Int(0),
                Value::Int(3)
            ]),
            [0, 7, 8]
        );
        assert_eq!(
            write("copy_from", &[0, 0], vec![src, Value::Int(2), Value::Int(0), Value::Int(1)]),
            [0, 0]
        );
    }

    #[test]
    fn copy_within_moves_only_when_the_window_fits() {
        assert_eq!(
            write("copy_within", &[1, 2, 3, 0, 0], vec![
                Value::Int(0),
                Value::Int(3),
                Value::Int(2)
            ]),
            [1, 2, 1, 2, 3]
        );
        assert_eq!(
            write("copy_within", &[1, 2, 3], vec![Value::Int(0), Value::Int(99), Value::Int(0)]),
            [1, 2, 3]
        );
        assert_eq!(
            write("copy_within", &[1, 2, 3], vec![Value::Int(0), Value::Int(3), Value::Int(1)]),
            [1, 2, 3]
        );
        assert_eq!(
            write("copy_within", &[1, 2, 3], vec![Value::Int(2), Value::Int(2), Value::Int(0)]),
            [1, 2, 3]
        );
        for (s, e, d) in [(0, 2, -1), (0, 6, -6), (1, 4, -3), (-1, 2, 0), (0, 2, i64::MAX), (0, 2, i64::MAX - 1), (i64::MAX, 2, 0)] {
            assert_eq!(
                write("copy_within", &[1, 2, 3, 4, 5, 6], vec![Value::Int(s), Value::Int(e), Value::Int(d)]),
                [1, 2, 3, 4, 5, 6],
                "copy_within({s}, {e}, {d})"
            );
        }
    }

    #[test]
    fn an_unrecognized_writer_name_is_not_modeled() {
        for f in ["set_", "append_", "append_u7_le", "append_u32", "set_u16", "append_f8_le", "put_u16", "set_q32_le", "write_"] {
            assert!(bytes_write_op(f).is_none(), "bytes.{f} should not be modeled");
            assert!(!writes_back("bytes", f), "bytes.{f} should not claim a write-back");
        }
    }
}
