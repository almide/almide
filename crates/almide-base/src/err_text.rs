/// The characters C-418 escapes, as sorted, disjoint, inclusive ranges (see
/// the file header): C0, DEL and C1, then Cf + Zl + Zp of Unicode 16.0 (two
/// adjacent runs merged: U+2028..=U+2029 Zl/Zp with U+202A..=U+202E Cf), then
/// the Tags block whole.
pub const ALMIDE_RT_ERRTEXT_ESCAPED: &[(u32, u32)] = &[
    (0x0000, 0x001f),
    (0x007f, 0x009f),
    (0x00ad, 0x00ad),
    (0x0600, 0x0605),
    (0x061c, 0x061c),
    (0x06dd, 0x06dd),
    (0x070f, 0x070f),
    (0x0890, 0x0891),
    (0x08e2, 0x08e2),
    (0x180e, 0x180e),
    (0x200b, 0x200f),
    (0x2028, 0x202e),
    (0x2060, 0x2064),
    (0x2066, 0x206f),
    (0xfeff, 0xfeff),
    (0xfff9, 0xfffb),
    (0x110bd, 0x110bd),
    (0x110cd, 0x110cd),
    (0x13430, 0x1343f),
    (0x1bca0, 0x1bca3),
    (0x1d173, 0x1d17a),
    (0xe0000, 0xe007f),
];

/// True for a character C-418 escapes in an error text.
pub fn almide_rt_errtext_is_escaped(c: char) -> bool {
    let n = c as u32;
    ALMIDE_RT_ERRTEXT_ESCAPED.iter().any(|&(lo, hi)| lo <= n && n <= hi)
}

/// `s` with every C-418 character escaped (see the file header).
pub fn almide_rt_errtext_escape(s: &str) -> String {
    if !s.chars().any(almide_rt_errtext_is_escaped) {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        match c {
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\0' => out.push_str("\\0"),
            c if almide_rt_errtext_is_escaped(c) => out.push_str(&format!("\\u{{{:x}}}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

/// `"s"` with `s` escaped — the operand form of `call("operand"): reason`.
pub fn almide_rt_errtext_quote(s: &str) -> String {
    format!("\"{}\"", almide_rt_errtext_escape(s))
}

/// `s` with every C-418 character but a line break or tab written as its
/// escape `\u{202E}` (#4819): for compiler-side text that spans lines — a
/// diagnostic's message, hint and notes, a test name in a report — where a
/// raw hidden character would reorder or hide what the reader sees.
pub fn escape_hidden(s: &str) -> std::borrow::Cow<'_, str> {
    let hidden = |c: char| !matches!(c, '\t' | '\n' | '\r') && almide_rt_errtext_is_escaped(c);
    if !s.chars().any(hidden) {
        return std::borrow::Cow::Borrowed(s);
    }
    let mut out = String::with_capacity(s.len() + 16);
    for c in s.chars() {
        if hidden(c) {
            out.push_str(&format!("\\u{{{:04X}}}", c as u32));
        } else {
            out.push(c);
        }
    }
    std::borrow::Cow::Owned(out)
}
