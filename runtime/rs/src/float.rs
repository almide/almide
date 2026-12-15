pub fn almide_rt_float_to_string_compound(n: f64) -> AlmideString { format!("{}", n).into() }
pub fn almide_rt_float32_to_string_compound(n: f32) -> AlmideString { format!("{}", n).into() }

pub fn almide_rt_float_to_string(n: f64) -> AlmideString {
    let __almide_out: String = {
        let s = format!("{}", n);
        if n.fract() == 0.0 && !s.contains('.') && !s.contains("inf") && !s.contains("NaN") {
            format!("{}.0", s)
        } else {
            s
        }
    };
    __almide_out.into()
}
/// `float32.to_string` (#3079): f32 Display — the shortest decimal that
/// round-trips to the same f32 — with the same `.0` integer suffix.
pub fn almide_rt_float32_to_string(n: f32) -> AlmideString {
    let __almide_out: String = {
        let s = format!("{}", n);
        if n.fract() == 0.0 && !s.contains('.') && !s.contains("inf") && !s.contains("NaN") {
            format!("{}.0", s)
        } else {
            s
        }
    };
    __almide_out.into()
}
pub fn almide_rt_float_parse(s: &str) -> Result<f64, AlmideString> {
    let t = s.trim_ascii();
    let r: Result<f64, String> = match t.parse::<f64>() {
        Ok(v) if v.is_finite() => Ok(v),
        Ok(_) if t.bytes().any(|b| b.is_ascii_digit()) => Err("float literal out of range".to_string()),
        Ok(_) => Err("invalid float literal".to_string()),
        Err(e) => Err(e.to_string()),
    };
    r.map_err(Into::into)
}
pub fn almide_rt_float_abs(n: f64) -> f64 { n.abs() }
pub fn almide_rt_float_ceil(n: f64) -> f64 { n.ceil() }
pub fn almide_rt_float_floor(n: f64) -> f64 { n.floor() }
pub fn almide_rt_float_round(n: f64) -> f64 { n.round() }
pub fn almide_rt_float_min(a: f64, b: f64) -> f64 {
    if a.is_nan() { b }
    else if b.is_nan() { a }
    else if a < b { a }
    else if b < a { b }
    else if a.is_sign_negative() { a } else { b }
}
pub fn almide_rt_float_max(a: f64, b: f64) -> f64 {
    if a.is_nan() { b }
    else if b.is_nan() { a }
    else if a > b { a }
    else if b > a { b }
    else if a.is_sign_positive() { a } else { b }
}
pub fn almide_rt_float_clamp(n: f64, lo: f64, hi: f64) -> f64 {
    if !(lo <= hi) { almide_abort("clamp requires min <= max"); }
    n.clamp(lo, hi)
}
pub fn almide_rt_float_sign(n: f64) -> f64 { n.signum() }
pub fn almide_rt_float_to_int(n: f64) -> i64 { n as i64 }
pub fn almide_rt_float_from_int(n: i64) -> f64 { n as f64 }
pub fn almide_rt_float_to_fixed(n: f64, decimals: i64) -> AlmideString {
    let __almide_out: String = {
        if !(0..=4096).contains(&decimals) {
            almide_abort("to_fixed requires decimals in 0..=4096");
        }
        format!("{:.1$}", n, decimals as usize)
    };
    __almide_out.into()
}
pub fn almide_rt_float_is_nan(n: f64) -> bool { n.is_nan() }
pub fn almide_rt_float_is_infinite(n: f64) -> bool { n.is_infinite() }
pub fn almide_rt_float_to_bits(f: f64) -> i64 {
    if f.is_nan() { 0x7FF8_0000_0000_0000_u64 as i64 } else { f.to_bits() as i64 }
}

pub fn almide_rt_float_to_uint64(n: f64) -> u64 { n as u64 }
pub fn almide_rt_float_to_float32(n: f64) -> f32 { n as f32 }
pub fn almide_rt_float_to_float64(n: f64) -> f64 { n }

pub fn almide_rt_float_from_float32(n: f32) -> f64 { n as f64 }
pub fn almide_rt_float_from_float64(n: f64) -> f64 { n }
