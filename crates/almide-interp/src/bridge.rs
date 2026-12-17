use crate::value::{float_to_string, Value};
use crate::Flow;

pub(crate) fn dispatch(module: &str, func: &str, args: &[Value]) -> Option<Flow> {
    match module {
        "int" => int_fn(func, args),
        "float" => float_fn(func, args),
        "string" => string_fn(func, args),
        "math" => math_fn(func, args),
        "bytes" => bytes_fn(func, args),
        "int8" | "int16" | "int32" | "int64" | "uint8" | "uint16" | "uint32"
        | "float32" | "float64" => sized_numeric_fn(module, func, args),
        "prim" => prim_fn(func, args),
        "env" => env_fn(func, args),
        "kv" => kv_fn(func, args),
        _ => None,
    }
}

fn kv_fn(func: &str, args: &[Value]) -> Option<Flow> {
    let [Value::Str(a), Value::Str(b)] = args else { return None };
    let answer = crate::kv_bridge::call(func, a, b)?;
    Some(Flow::val(Value::Result(match answer {
        Ok(text) => Ok(Box::new(Value::str(text))),
        Err(why) => Err(Box::new(Value::str(why))),
    })))
}

thread_local! {
    static ENV_OVERLAY: std::cell::RefCell<std::collections::HashMap<String, Option<String>>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

pub(crate) fn reset_env_overlay() {
    ENV_OVERLAY.with(|o| o.borrow_mut().clear());
}

pub(crate) fn env_overlay_get(name: &str) -> Option<Option<String>> {
    ENV_OVERLAY.with(|o| o.borrow().get(name).cloned())
}

fn env_overlay_environ() -> Vec<String> {
    let mut all: std::collections::BTreeMap<String, String> = std::env::vars_os()
        .filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?)))
        .collect();
    ENV_OVERLAY.with(|o| {
        for (k, v) in o.borrow().iter() {
            match v {
                Some(v) => all.insert(k.clone(), v.clone()),
                None => all.remove(k),
            };
        }
    });
    all.into_iter().map(|(k, v)| format!("{k}={v}")).collect()
}

fn env_name_refusal(name: &str) -> Option<&'static str> {
    if name.is_empty() {
        Some("empty name")
    } else if name.contains('=') {
        Some("name contains '='")
    } else if name.contains('\0') {
        Some("name contains NUL")
    } else {
        None
    }
}

fn env_overlay_put(name: &str, value: &str) {
    let v = (value != "\0").then(|| value.to_string());
    ENV_OVERLAY.with(|o| o.borrow_mut().insert(name.to_string(), v));
}

fn env_fn(func: &str, args: &[Value]) -> Option<Flow> {
    match (func, args) {
        ("set", [Value::Str(name), Value::Str(value)]) => {
            let why = env_name_refusal(name).or_else(|| value.contains('\0').then_some("value contains NUL"));
            Some(Flow::val(match why {
                Some(why) => Value::Result(Err(Box::new(Value::str(format!("env.set: {why}"))))),
                None => {
                    env_overlay_put(name, value);
                    Value::Result(Ok(Box::new(Value::Unit)))
                }
            }))
        }
        ("remove", [Value::Str(name)]) => Some(Flow::val(match env_name_refusal(name) {
            Some(why) => Value::Result(Err(Box::new(Value::str(format!("env.remove: {why}"))))),
            None => {
                ENV_OVERLAY.with(|o| o.borrow_mut().insert(name.to_string(), None));
                Value::Result(Ok(Box::new(Value::Unit)))
            }
        })),
        ("__set", [Value::Str(name), Value::Str(value)]) => {
            env_overlay_put(name, value);
            Some(Flow::val(Value::Unit))
        }
        ("vars", []) => {
            let entries: Vec<(Value, Value)> = env_overlay_environ()
                .into_iter()
                .filter_map(|e| e.split_once('=').map(|(k, v)| (Value::str(k), Value::str(v))))
                .collect();
            Some(Flow::val(Value::Map(std::rc::Rc::new(entries))))
        }
        ("__environ", []) => {
            Some(Flow::val(Value::list(env_overlay_environ().into_iter().map(Value::str).collect())))
        }
        ("sleep_ms", [Value::Int(ms)]) => {
            std::thread::sleep(std::time::Duration::from_millis((*ms).max(0) as u64));
            Some(Flow::val(Value::Unit))
        }
        _ => None,
    }
}

fn sized_numeric_fn(module: &str, func: &str, args: &[Value]) -> Option<Flow> {
    match func {
        "to_string" => {
            if module == "float32" {
                None
            } else if module.starts_with("float") {
                let f = as_float(args.first())?;
                Some(Flow::val(Value::str(float_to_string(f))))
            } else {
                let n = as_int(args.first())?;
                Some(Flow::val(Value::str(n.to_string())))
            }
        }
        _ => None,
    }
}


fn bytes_fn(func: &str, args: &[Value]) -> Option<Flow> {
    let f = match func {
        "to_list" => Flow::val(args.first()?.clone()),
        "len" => Flow::val(Value::Int(args.first()?.as_iter_items()?.len() as i64)),
        "to_string_lossy" => {
            let octets: Option<Vec<u8>> = args
                .first()?
                .as_iter_items()?
                .iter()
                .map(|v| match v {
                    Value::Int(n) => Some(*n as u8),
                    _ => None,
                })
                .collect();
            Flow::val(Value::str(String::from_utf8_lossy(&octets?).into_owned()))
        }
        // The Buf conversions (#5509): a value here is shared and copied on
        // write (`Rc::make_mut`), so a copy is the value itself.
        "freeze" | "thaw" | "copy" | "to_bytes" => Flow::val(args.first()?.clone()),
        "new_buf" => Flow::val(Value::list(Vec::new())),
        "zeros" | "buf" => {
            let n = as_int(args.first())?.max(0) as usize;
            let mut v: Vec<Value> = Vec::new();
            if v.try_reserve_exact(n).is_err() {
                Flow::Abort("out of memory".to_string())
            } else {
                v.resize(n, Value::Int(0));
                Flow::val(Value::list(v))
            }
        }
        _ => return None,
    };
    Some(f)
}




fn as_int(v: Option<&Value>) -> Option<i64> {
    match v {
        Some(Value::Int(n)) => Some(*n),
        _ => None,
    }
}
fn as_float(v: Option<&Value>) -> Option<f64> {
    match v {
        Some(Value::Float(f)) => Some(*f),
        _ => None,
    }
}
fn as_str(v: Option<&Value>) -> Option<&str> {
    match v {
        Some(Value::Str(s)) => Some(s.as_str()),
        _ => None,
    }
}

fn int_fn(func: &str, args: &[Value]) -> Option<Flow> {
    if let Some(rest) = func.strip_prefix("__from_") {
        if matches!(
            rest,
            "uint8" | "uint16" | "uint32" | "uint64" | "int8" | "int16" | "int32" | "int64"
        ) {
            return Some(Flow::val(Value::Int(as_int(args.first())?)));
        }
    }
    int_fn_a(func, args)
        .or_else(|| int_fn_b(func, args))
}

fn prim_fn(func: &str, args: &[Value]) -> Option<Flow> {
    prim_bitwise_fn(func, args)
        .or_else(|| prim_repr_fn(func, args))
        .or_else(|| prim_float_arith_fn(func, args))
        .or_else(|| prim_float_cmp_fn(func, args))
}

fn prim_bitwise_fn(func: &str, args: &[Value]) -> Option<Flow> {
    let f: fn(i64, i64) -> i64 = match func {
        "band" => |a, b| a & b,
        "bor" => |a, b| a | b,
        "bxor" => |a, b| a ^ b,
        "bshl" => |a, b| a.wrapping_shl(b as u32 & 63),
        "bshr" => |a, b| a.wrapping_shr(b as u32 & 63),
        "bshr_u" => |a, b| ((a as u64).wrapping_shr(b as u32 & 63)) as i64,
        _ => return None,
    };
    Some(Flow::val(Value::Int(f(as_int(args.first())?, as_int(args.get(1))?))))
}

fn prim_repr_fn(func: &str, args: &[Value]) -> Option<Flow> {
    let f = match func {
        "i2f" => Value::Float(as_int(args.first())? as f64),
        "f2i" => Value::Int(as_float(args.first())? as i64),
        "fbits" => Value::Int(as_float(args.first())?.to_bits() as i64),
        "ffrombits" => Value::Float(f64::from_bits(as_int(args.first())? as u64)),
        "f2f32" => Value::Float((as_float(args.first())? as f32) as f64),
        "f32_2f" => Value::Float(as_float(args.first())?),
        "i2f32" => Value::Float((as_int(args.first())? as f32) as f64),
        "f32bits" => Value::Int(((as_float(args.first())? as f32).to_bits()) as i64),
        "bits_to_f32" => Value::Float(f32::from_bits(as_int(args.first())? as u32) as f64),
        _ => return None,
    };
    Some(Flow::val(f))
}

fn prim_float_arith_fn(func: &str, args: &[Value]) -> Option<Flow> {
    let binary: fn(f64, f64) -> f64 = match func {
        "fadd" => |a, b| a + b,
        "fsub" => |a, b| a - b,
        "fmul" => |a, b| a * b,
        "fdiv" => |a, b| a / b,
        "fcopysign" => f64::copysign,
        "fmin" => |a, b| {
            if a.is_nan() || b.is_nan() {
                f64::NAN
            } else if a < b {
                a
            } else if b < a {
                b
            } else if a.is_sign_negative() {
                a
            } else {
                b
            }
        },
        "fmax" => |a, b| {
            if a.is_nan() || b.is_nan() {
                f64::NAN
            } else if a > b {
                a
            } else if b > a {
                b
            } else if a.is_sign_negative() {
                b
            } else {
                a
            }
        },
        _ => return prim_float_unary_fn(func, args),
    };
    Some(Flow::val(Value::Float(binary(
        as_float(args.first())?,
        as_float(args.get(1))?,
    ))))
}

fn prim_float_unary_fn(func: &str, args: &[Value]) -> Option<Flow> {
    let unary: fn(f64) -> f64 = match func {
        "fneg" => |a| -a,
        "fabs" => f64::abs,
        "fsqrt" => f64::sqrt,
        "fceil" => f64::ceil,
        "ffloor" => f64::floor,
        "fnearest" => f64::round_ties_even,
        _ => return None,
    };
    Some(Flow::val(Value::Float(unary(as_float(args.first())?))))
}

fn prim_float_cmp_fn(func: &str, args: &[Value]) -> Option<Flow> {
    let cmp: fn(&f64, &f64) -> bool = match func {
        "feq" => |a, b| a == b,
        "fne" => |a, b| a != b,
        "flt" => |a, b| a < b,
        "fgt" => |a, b| a > b,
        "fge" => |a, b| a >= b,
        "fle" => |a, b| a <= b,
        _ => return None,
    };
    Some(Flow::val(Value::Bool(cmp(
        &as_float(args.first())?,
        &as_float(args.get(1))?,
    ))))
}

fn int_fn_a(func: &str, args: &[Value]) -> Option<Flow> {
    let f = match func {
        "to_string" => {
            let n = as_int(args.first())?;
            Flow::val(Value::str(n.to_string()))
        }
        "__raw_to_float" => {
            let n = as_int(args.first())?;
            Flow::val(Value::Float(n as f64))
        }
        _ => return None,
    };
    Some(f)
}

fn int_fn_b(func: &str, args: &[Value]) -> Option<Flow> {
    let f = match func {
        "parse" | "from_string" => {
            let s = as_str(args.first())?;
            match s.trim_ascii().parse::<i64>() {
                Ok(n) => Flow::val(Value::Result(Ok(Box::new(Value::Int(n))))),
                Err(e) => Flow::val(Value::Result(Err(Box::new(Value::str(e.to_string()))))),
            }
        }
        "band" => Flow::val(Value::Int(as_int(args.first())? & as_int(args.get(1))?)),
        "bor" => Flow::val(Value::Int(as_int(args.first())? | as_int(args.get(1))?)),
        "bxor" => Flow::val(Value::Int(as_int(args.first())? ^ as_int(args.get(1))?)),
        "bshl" => Flow::val(Value::Int(as_int(args.first())? << as_int(args.get(1))?)),
        "bshr" => Flow::val(Value::Int(as_int(args.first())? >> as_int(args.get(1))?)),
        _ => return None,
    };
    Some(f)
}

fn float_sized_conv(func: &str, args: &[Value]) -> Option<Flow> {
    let n = as_float(args.first())?;
    match func {
        "__to_float64" | "__from_float64" => Some(Flow::val(Value::Float(n))),
        "__raw_to_float32" | "__from_float32" => Some(Flow::val(Value::Float(n as f32 as f64))),
        _ => None,
    }
}

fn float_fn(func: &str, args: &[Value]) -> Option<Flow> {
    float_sized_conv(func, args)
        .or_else(|| float_unary_fn(func, args))
        .or_else(|| float_text_fn(func, args))
}

fn float_unary_fn(func: &str, args: &[Value]) -> Option<Flow> {
    let f = match func {
        "__from_int" => Value::Float(as_int(args.first())? as f64),
        "is_nan" => Value::Bool(as_float(args.first())?.is_nan()),
        "is_infinite" => Value::Bool(as_float(args.first())?.is_infinite()),
        _ => return None,
    };
    Some(Flow::val(f))
}



fn float_text_fn(func: &str, args: &[Value]) -> Option<Flow> {
    let f = match func {
        "to_string" => Flow::val(Value::str(float_to_string(as_float(args.first())?))),
        _ => return None,
    };
    Some(f)
}

fn math_vendored_libm(func: &str, args: &[Value]) -> Option<f64> {
    use crate::vendored_libm as vl;
    let x = as_float(args.first())?;
    Some(match func {
        "sin" => vl::almide_rt_libm_sin(x),
        "cos" => vl::almide_rt_libm_cos(x),
        "ln" | "log" => vl::almide_rt_libm_log(x),
        "log10" => vl::almide_rt_libm_log10(x),
        "__fpow" | "powf" | "__pow" => {
            let y = as_float(args.get(1))?;
            vl::almide_rt_libm_pow(x, y)
        }
        _ => return None,
    })
}

fn math_fn(func: &str, args: &[Value]) -> Option<Flow> {
    if let Some(v) = math_vendored_libm(func, args) {
        return Some(Flow::val(Value::Float(v)));
    }
    None
}

fn to_upper_no_ascii_fold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        let m = c.to_uppercase();
        if !c.is_ascii() && m.clone().any(|x| x.is_ascii()) {
            out.push(c)
        } else {
            out.extend(m)
        }
    }
    out
}

fn string_fn(func: &str, args: &[Value]) -> Option<Flow> {
    string_fn_whole(func, args)
        .or_else(|| string_fn_slice(func, args))
        .or_else(|| string_fn_structural(func, args))
}

fn string_fn_whole(func: &str, args: &[Value]) -> Option<Flow> {
    let f = match func {
        "len" | "length" => Flow::val(Value::Int(as_str(args.first())?.chars().count() as i64)),
        "to_upper" => Flow::val(Value::str(to_upper_no_ascii_fold(as_str(args.first())?))),
        "trim" => Flow::val(Value::str(as_str(args.first())?.trim().to_string())),
        "contains" => Flow::val(Value::Bool(
            as_str(args.first())?.contains(as_str(args.get(1))?),
        )),
        "starts_with" => Flow::val(Value::Bool(
            as_str(args.first())?.starts_with(as_str(args.get(1))?),
        )),
        "ends_with" => Flow::val(Value::Bool(
            as_str(args.first())?.ends_with(as_str(args.get(1))?),
        )),
        "replace" => Flow::val(Value::str(
            as_str(args.first())?
                .replace(as_str(args.get(1))?, as_str(args.get(2))?),
        )),
        "repeat" => {
            let s = as_str(args.first())?;
            let n = as_int(args.get(1))?.max(0);
            if (s.len() as i64).saturating_mul(n) > (1_i64 << 31) {
                Flow::Abort("repeat result too large".to_string())
            } else {
                Flow::val(Value::str(s.repeat(n as usize)))
            }
        }
        _ => return None,
    };
    Some(f)
}

fn string_fn_slice(func: &str, args: &[Value]) -> Option<Flow> {
    let f = match func {
        "take" => Flow::val(Value::str(
            as_str(args.first())?
                .chars()
                .take(as_int(args.get(1))?.max(0) as usize)
                .collect::<String>(),
        )),
        "drop" => Flow::val(Value::str(
            as_str(args.first())?
                .chars()
                .skip(as_int(args.get(1))?.max(0) as usize)
                .collect::<String>(),
        )),
        "take_end" | "drop_end" => {
            let cs: Vec<char> = as_str(args.first())?.chars().collect();
            let raw = as_int(args.get(1))?;
            let k = if raw < 0 { 0 } else { (raw as usize).min(cs.len()) };
            let kept: String = if func == "take_end" {
                cs[cs.len() - k..].iter().collect()
            } else {
                cs[..cs.len() - k].iter().collect()
            };
            Flow::val(Value::str(kept))
        }
        "slice" => {
            let cs: Vec<char> = as_str(args.first())?.chars().collect();
            let clamp = |i: i64| -> usize { (i.max(0) as usize).min(cs.len()) };
            let start = clamp(as_int(args.get(1))?);
            let end = match args.get(2) {
                Some(Value::Int(e)) => clamp(*e),
                _ => cs.len(),
            };
            let out: String = if end > start { cs[start..end].iter().collect() } else { String::new() };
            Flow::val(Value::str(out))
        }
        _ => return None,
    };
    Some(f)
}

fn string_fn_structural(func: &str, args: &[Value]) -> Option<Flow> {
    let f = match func {
        "index_of" => {
            let s = as_str(args.first())?;
            Flow::val(Value::Option(
                s.find(as_str(args.get(1))?)
                    .map(|b| Box::new(Value::Int(s[..b].chars().count() as i64))),
            ))
        }
        "split" => {
            let s = as_str(args.first())?;
            let sep = as_str(args.get(1))?;
            Flow::val(Value::list(
                s.split(sep).map(|p| Value::str(p.to_string())).collect(),
            ))
        }
        "lines" => Flow::val(Value::list(
            as_str(args.first())?
                .lines()
                .map(|l| Value::str(l.to_string()))
                .collect(),
        )),
        "to_list" => Flow::val(Value::list(
            as_str(args.first())?
                .chars()
                .map(|c| Value::str(c.to_string()))
                .collect(),
        )),
        _ => return None,
    };
    Some(f)
}

#[cfg(test)]
mod env_overlay_tests {
    use super::*;

    #[test]
    fn env_set_stays_inside_the_interpreter() {
        let key = "INTERP_ENV_OVERLAY_PROBE";
        reset_env_overlay();
        env_fn("__set", &[Value::str(key.to_string()), Value::str("written".to_string())]);
        assert_eq!(std::env::var(key).ok(), None, "env.set leaked into the host process");
        assert_eq!(env_overlay_get(key), Some(Some("written".to_string())));
        reset_env_overlay();
        assert_eq!(env_overlay_get(key), None);
    }

    #[test]
    fn env_remove_stays_inside_the_interpreter() {
        let key = "PATH";
        let before = std::env::var(key).ok();
        reset_env_overlay();
        env_fn("remove", &[Value::str(key.to_string())]);
        assert_eq!(env_overlay_get(key), Some(None));
        assert!(!env_overlay_environ().iter().any(|e| e.starts_with("PATH=")), "a removed name is still listed");
        assert_eq!(std::env::var(key).ok(), before, "env.remove leaked into the host process");
        env_fn("__set", &[Value::str(key.to_string()), Value::str("\0".to_string())]);
        assert_eq!(env_overlay_get(key), Some(None), "the NUL mark is a removal");
        reset_env_overlay();
    }
}
