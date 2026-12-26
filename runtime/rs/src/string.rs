pub fn almide_rt_string_len(s: &str) -> i64 { s.chars().count() as i64 }
fn almide_case_push(out: &mut String, c: char, mapped: impl Iterator<Item = char> + Clone) {
    if !c.is_ascii() && mapped.clone().any(|m| m.is_ascii()) { out.push(c) } else { out.extend(mapped) }
}
#[inline]
pub fn almide_rt_string_to_upper(s: &str) -> AlmideString {
    if s.is_ascii() {
        return AlmideString::from_ascii_uppercase(s);
    }
    let mut out = String::with_capacity(s.len());
    for c in s.chars() { almide_case_push(&mut out, c, c.to_uppercase()); }
    out.into()
}
#[inline]
pub fn almide_rt_string_to_lower(s: &str) -> AlmideString {
    if s.is_ascii() {
        return AlmideString::from_ascii_lowercase(s);
    }
    let full = s.to_lowercase();
    let mut lowered = full.chars();
    let mut out = String::with_capacity(full.len());
    for c in s.chars() {
        let span: AlmideList<char> = lowered.by_ref().take(c.to_lowercase().count()).collect();
        almide_case_push(&mut out, c, span.into_iter());
    }
    out.into()
}
fn almide_trim_ws(s: &str) -> &str {
    let b = s.as_bytes();
    let ws = |c: u8| matches!(c, b'\t' | b'\n' | 0x0B | 0x0C | b'\r' | b' ');
    let (mut i, mut j) = (0, b.len());
    while i < j && ws(b[i]) { i += 1; }
    while j > i && ws(b[j - 1]) { j -= 1; }
    let r = &s[i..j];
    if r.as_bytes().first().is_some_and(|c| *c >= 0x80) || r.as_bytes().last().is_some_and(|c| *c >= 0x80) { r.trim() } else { r }
}
#[inline]
pub fn almide_rt_string_trim(s: &str) -> AlmideString { almide_trim_ws(s).into() }
#[inline]
pub fn almide_rt_string_trim_start(s: &str) -> AlmideString { s.trim_start().into() }
#[inline]
pub fn almide_rt_string_trim_end(s: &str) -> AlmideString { s.trim_end().into() }
#[inline]
pub fn almide_rt_string_trim_ref<'a>(s: &'a str) -> &'a str { almide_trim_ws(s) }
#[inline]
pub fn almide_rt_string_trim_start_ref<'a>(s: &'a str) -> &'a str { s.trim_start() }
#[inline]
pub fn almide_rt_string_trim_end_ref<'a>(s: &'a str) -> &'a str { s.trim_end() }
#[inline]
pub fn almide_rt_string_to_upper_owned(mut s: AlmideString) -> AlmideString {
    if !s.is_ascii() { return almide_rt_string_to_upper(&s); }
    if !s.is_empty() { s.unique().make_ascii_uppercase(); }
    s
}
#[inline]
pub fn almide_rt_string_to_lower_owned(mut s: AlmideString) -> AlmideString {
    if !s.is_ascii() { return almide_rt_string_to_lower(&s); }
    if !s.is_empty() { s.unique().make_ascii_lowercase(); }
    s
}
#[inline]
pub fn almide_rt_string_trim_owned(mut s: AlmideString) -> AlmideString {
    let tail = s.trim_start();
    let start = s.len() - tail.len();
    let end = start + tail.trim_end().len();
    s.retain_range(start..end);
    s
}
#[inline]
pub fn almide_rt_string_trim_start_owned(mut s: AlmideString) -> AlmideString {
    let end = s.len();
    let start = end - s.trim_start().len();
    s.retain_range(start..end);
    s
}
#[inline]
pub fn almide_rt_string_trim_end_owned(mut s: AlmideString) -> AlmideString {
    let end = s.trim_end().len();
    s.retain_range(0..end);
    s
}
pub fn almide_rt_string_contains(s: &str, sub: &str) -> bool { s.contains(sub) }
/// C-418's escaper (#4126), for `string.__err_text`: the self-hosted error
/// texts' twin of what the native runtime calls directly.
pub fn almide_rt_string___err_text(s: &str) -> AlmideString { almide_rt_errtext_escape(s).into() }
/// Constant-time equality over the UTF-8 bytes (#4106): same algorithm as
/// `almide_rt_bytes_is_equal_constant_time` (kept self-contained so this
/// module links without `bytes`). Length mismatch is false at once.
#[inline(never)]
pub fn almide_rt_string_is_equal_constant_time(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() { return false; }
    let mut acc: u8 = 0;
    for i in 0..a.len() {
        acc |= core::hint::black_box(a[i] ^ b[i]);
    }
    core::hint::black_box(acc) == 0
}
pub fn almide_rt_string_starts_with(s: &str, prefix: &str) -> bool { s.starts_with(prefix) }
pub fn almide_rt_string_ends_with(s: &str, suffix: &str) -> bool { s.ends_with(suffix) }
fn almide_string_ascii_sep(sep: &str) -> Option<char> {
    match sep.as_bytes() {
        [c] if c.is_ascii() => Some(*c as char),
        _ => None,
    }
}
pub fn almide_rt_string_split(s: &str, sep: &str) -> AlmideList<AlmideString> {
    almide_rt_string_split_iter(s, sep).map(AlmideString::from).collect()
}
pub fn almide_rt_string_split_iter<'a>(s: &'a str, sep: &'a str) -> impl Iterator<Item = &'a str> + 'a {
    let byte = almide_string_ascii_sep(sep);
    let mut rest = Some(s);
    let mut general: Option<std::str::Split<'a, &'a str>> = None;
    std::iter::from_fn(move || match byte {
        Some(c) => {
            let r = rest?;
            let at = if r.len() <= 64 { r.as_bytes().iter().position(|&x| x == c as u8) } else { r.find(c) };
            match at {
                Some(i) => {
                    rest = Some(&r[i + 1..]);
                    Some(&r[..i])
                }
                None => {
                    rest = None;
                    Some(r)
                }
            }
        }
        None => general.get_or_insert_with(|| s.split(sep)).next(),
    })
}
pub fn almide_rt_string_split_once(s: &str, sep: &str) -> Option<(AlmideString, AlmideString)> { let __almide_v: Option<(String, String)> = { almide_rt_string_split_once_ref(s, sep).map(|(a, b)| (a.to_string(), b.to_string())) }; __almide_v.into_almide() }
pub fn almide_rt_string_split_once_ref<'a>(s: &'a str, sep: &str) -> Option<(&'a str, &'a str)> {
    match almide_string_ascii_sep(sep) {
        Some(c) => s.split_once(c),
        None => s.split_once(sep),
    }
}
pub fn almide_rt_string_replace(s: &str, from: &str, to: &str) -> AlmideString { let __almide_out: String = s.replace(from, to); __almide_out.into() }
/// Largest byte length a `repeat` may produce: 2^31, comfortably inside wasm32's
/// address space so BOTH targets accept exactly the same counts. Above it, both
/// abort in the T6 form instead of diverging into a native allocation failure
/// (exit 1) vs a wasm out-of-bounds trap (exit 134) — the C-161 rule, applied to
/// the repeat family.
pub const ALMIDE_REPEAT_MAX_BYTES: i64 = 1 << 31;

pub fn almide_rt_string_repeat(s: &str, n: i64) -> AlmideString {
    let __almide_out: String = {
        let n = n.max(0);
        if (s.len() as i64).saturating_mul(n) > ALMIDE_REPEAT_MAX_BYTES {
            almide_abort("repeat result too large");
        }
        s.repeat(n as usize)
    };
    __almide_out.into()
}
pub fn almide_rt_string_reverse(s: &str) -> AlmideString { let __almide_out: String = s.chars().rev().collect(); __almide_out.into() }
pub fn almide_rt_string_chars(s: &str) -> AlmideList<AlmideString> { let __almide_v: AlmideList<String> = { s.chars().map(|c| c.to_string()).collect() }; __almide_v.into_almide() }
pub fn almide_rt_string_char_at(s: &str, i: i64) -> Option<AlmideString> {
    let __almide_v: Option<String> = {
        if i < 0 { return None; }
        s.chars().nth(i as usize).map(|c| c.to_string())
    };
    __almide_v.into_almide()
}
pub fn almide_rt_string_char_count(s: &str) -> i64 { s.chars().count() as i64 }
pub fn almide_rt_string_index_of(s: &str, sub: &str) -> Option<i64> { s.find(sub).map(|b| s[..b].chars().count() as i64) }
pub fn almide_rt_string_last_index_of(s: &str, sub: &str) -> Option<i64> { s.rfind(sub).map(|b| s[..b].chars().count() as i64) }
pub fn almide_rt_string_count_matches(s: &str, sub: &str) -> i64 { s.matches(sub).count() as i64 }
pub fn almide_rt_string_lines(s: &str) -> AlmideList<AlmideString> { let __almide_v: AlmideList<String> = { s.lines().map(|l| l.to_string()).collect() }; __almide_v.into_almide() }
pub fn almide_rt_string_is_empty(s: &str) -> bool { s.is_empty() }
pub fn almide_rt_string_byte_len(s: &str) -> i64 { s.len() as i64 }
pub fn almide_rt_string_is_whitespace(s: &str) -> bool { s.chars().all(|c| c.is_whitespace()) }
pub fn almide_rt_string_is_alpha(s: &str) -> bool { !s.is_empty() && s.chars().all(|c| c.is_alphabetic()) }
pub fn almide_rt_string_is_digit(s: &str) -> bool { !s.is_empty() && s.chars().all(|c| c.is_ascii_digit()) }
pub fn almide_rt_string_is_alphanumeric(s: &str) -> bool { !s.is_empty() && s.chars().all(|c| c.is_alphanumeric()) }
pub fn almide_rt_string_is_upper(s: &str) -> bool { !s.is_empty() && s.chars().any(|c| c.is_alphabetic()) && s.chars().all(|c| !c.is_alphabetic() || c.is_uppercase()) }
pub fn almide_rt_string_is_lower(s: &str) -> bool { !s.is_empty() && s.chars().any(|c| c.is_alphabetic()) && s.chars().all(|c| !c.is_alphabetic() || c.is_lowercase()) }
pub fn almide_rt_string_capitalize(s: &str) -> AlmideString {
    let mut c = s.chars();
    let mut out = String::with_capacity(s.len());
    if let Some(f) = c.next() { almide_case_push(&mut out, f, f.to_uppercase()); out.push_str(c.as_str()); }
    out.into()
}
pub fn almide_rt_string_to_int(s: &str) -> Result<i64, AlmideString> { let __almide_r: Result<i64, String> = (|| { s.trim_ascii().parse::<i64>().map_err(|e| e.to_string()) })(); __almide_r.map_err(Into::into) }
pub fn almide_rt_string_to_float(s: &str) -> Result<f64, AlmideString> { almide_rt_float_parse(s) }
/// `string.to_codepoint` (R-string-14): the scalar value of a string that is
/// EXACTLY one codepoint; none for "" and for two or more.
pub fn almide_rt_string_codepoint(s: &str) -> Option<i64> { let mut it = s.chars(); match (it.next(), it.next()) { (Some(c), None) => Some(c as i64), _ => None } }
pub fn almide_rt_string___from_codepoint(cp: i64) -> AlmideString { let __almide_out: String = u32::try_from(cp).ok().and_then(char::from_u32).map(|c| c.to_string()).unwrap_or_default(); __almide_out.into() }

pub fn almide_rt_string_slice(s: &str, start: i64, end: i64) -> AlmideString {
    let s_idx = start.max(0) as usize;
    let e_idx = end.max(0) as usize;
    if s_idx >= e_idx { return AlmideString::from(""); }
    let byte_at = |t: &str, n: usize| {
        let p = n.min(t.len());
        if t.as_bytes()[..p].is_ascii() { p } else { t.char_indices().nth(n).map_or(t.len(), |(i, _)| i) }
    };
    let a = byte_at(s, s_idx);
    let b = a + byte_at(&s[a..], e_idx - s_idx);
    AlmideString::from(&s[a..b])
}

pub fn almide_rt_string_byte_slice(s: &str, start: i64, end: i64) -> Option<AlmideString> {
    let __almide_v: Option<String> = {
        let start = usize::try_from(start).ok()?;
        let end = usize::try_from(end).ok()?;
        s.get(start..end).map(str::to_owned)
    };
    __almide_v.into_almide()
}

pub fn almide_rt_string_pad_left(s: &str, width: i64, pad: &str) -> AlmideString {
    let __almide_out: String = {
        let w = width.max(0) as usize; let len = s.chars().count();
        if len >= w { return (s.to_string()).into(); }
        let p = pad.chars().next().unwrap_or(' ');
        let need = (w - len)
            .checked_mul(p.len_utf8())
            .and_then(|x| x.checked_add(s.len()));
        let mut out = String::new();
        if !need.is_some_and(|n| out.try_reserve_exact(n).is_ok()) {
            almide_abort_oom();
        }
        for _ in 0..(w - len) { out.push(p); }
        out.push_str(s);
        out
    };
    __almide_out.into()
}

pub fn almide_rt_string_pad_right(s: &str, width: i64, pad: &str) -> AlmideString {
    let __almide_out: String = {
        let w = width.max(0) as usize; let len = s.chars().count();
        if len >= w { return (s.to_string()).into(); }
        let p = pad.chars().next().unwrap_or(' ');
        let need = (w - len)
            .checked_mul(p.len_utf8())
            .and_then(|x| x.checked_add(s.len()));
        let mut out = String::new();
        if !need.is_some_and(|n| out.try_reserve_exact(n).is_ok()) {
            almide_abort_oom();
        }
        out.push_str(s);
        for _ in 0..(w - len) { out.push(p); }
        out
    };
    __almide_out.into()
}

pub fn almide_rt_string_replace_first(s: &str, from: &str, to: &str) -> AlmideString { let __almide_out: String = if let Some(pos) = s.find(from) { format!("{}{}{}", &s[..pos], to, &s[pos + from.len()..]) } else { s.to_string() }; __almide_out.into() }

pub fn almide_rt_string_strip_prefix(s: &str, prefix: &str) -> Option<AlmideString> { let __almide_v: Option<String> = { s.strip_prefix(prefix).map(|r| r.to_string()) }; __almide_v.into_almide() }
pub fn almide_rt_string_strip_suffix(s: &str, suffix: &str) -> Option<AlmideString> { let __almide_v: Option<String> = { s.strip_suffix(suffix).map(|r| r.to_string()) }; __almide_v.into_almide() }
pub fn almide_rt_string_strip_prefix_ref<'a>(s: &'a str, prefix: &str) -> Option<&'a str> { s.strip_prefix(prefix) }
pub fn almide_rt_string_strip_suffix_ref<'a>(s: &'a str, suffix: &str) -> Option<&'a str> { s.strip_suffix(suffix) }


pub fn almide_rt_string_first(s: &str) -> Option<AlmideString> { let __almide_v: Option<String> = { s.chars().next().map(|c| c.to_string()) }; __almide_v.into_almide() }
pub fn almide_rt_string_last(s: &str) -> Option<AlmideString> { let __almide_v: Option<String> = { s.chars().last().map(|c| c.to_string()) }; __almide_v.into_almide() }
pub fn almide_rt_string_take(s: &str, n: i64) -> AlmideString { let __almide_out: String = s.chars().take(n.max(0) as usize).collect(); __almide_out.into() }
fn almide_string_tail_start(s: &str, n: i64) -> usize {
    let k = n.max(0) as usize;
    if k == 0 {
        return s.len();
    }
    s.char_indices().rev().nth(k - 1).map_or(0, |(i, _)| i)
}
pub fn almide_rt_string_take_end(s: &str, n: i64) -> AlmideString { let __almide_out: String = s[almide_string_tail_start(s, n)..].to_string(); __almide_out.into() }
pub fn almide_rt_string_drop(s: &str, n: i64) -> AlmideString { let __almide_out: String = s.chars().skip(n.max(0) as usize).collect(); __almide_out.into() }
pub fn almide_rt_string_drop_end(s: &str, n: i64) -> AlmideString { let __almide_out: String = s[..almide_string_tail_start(s, n)].to_string(); __almide_out.into() }
/// The owned twin (`@reuse(s)`, #4761): a sole owner keeps its buffer and
/// loses its last n codepoints in place, so `string.pop` is O(1) per call.
pub fn almide_rt_string_drop_end_owned(mut s: AlmideString, n: i64) -> AlmideString {
    let end = almide_string_tail_start(&s, n);
    s.retain_range(0..end);
    s
}

pub fn almide_rt_string_push(s: &mut AlmideString, suffix: &str) { s.push_str(suffix); }
pub fn almide_rt_string_push_char(s: &mut AlmideString, ch: &str) { s.push_str(ch); }
pub fn almide_rt_string_clear(s: &mut AlmideString) { s.clear(); }

pub fn almide_rt_string_quote(s: &str) -> AlmideString {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"), '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"), '\r' => out.push_str("\\r"), '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out.into()
}
