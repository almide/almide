fn header_items() -> &'static BTreeSet<&'static str> {
    static H: OnceLock<BTreeSet<&'static str>> = OnceLock::new();
    H.get_or_init(|| {
        let alias: &'static str = Box::leak(crate::render_native_str::almide_string_alias().into_boxed_str());
        let mut out = defined_names(floor_header());
        out.extend(thread_local_names(floor_header()));
        out.extend(lex(alias).windows(2).filter(|w| w[0].text == "type" || w[0].text == "mod").map(|w| w[1].text));
        out.extend(lex(alias).windows(3).filter(|w| w[0].depth == 0 && w[0].text == "macro_rules" && w[1].text == "!").map(|w| w[2].text));
        let toks = lex(alias);
        let mut in_use = false;
        for (i, t) in toks.iter().enumerate() {
            match t.text {
                "use" if t.depth == 0 => in_use = true,
                ";" => in_use = false,
                _ if in_use && toks.get(i + 1).is_some_and(|n| matches!(n.text, "," | "}" | ";")) => { out.insert(t.text); }
                _ => {}
            }
        }
        out
    })
}

fn defined_names(src: &str) -> BTreeSet<&str> {
    let mut out = BTreeSet::new();
    for (kind, name, text, _) in top_level_items(src) {
        if kind == ItemKind::Impl {
            continue;
        }
        out.insert(name);
        let toks = lex(text);
        let is_mod = kind == ItemKind::Other && toks.iter().take_while(|t| t.text != name).any(|t| t.text == "mod");
        if let (true, Some(open), Some(close)) = (is_mod, text.find('{'), text.rfind('}')) {
            out.extend(defined_names(&text[open + 1..close]));
        }
    }
    out
}

fn thread_local_names(src: &str) -> BTreeSet<&str> {
    let toks = lex(src);
    let mut out = BTreeSet::new();
    for (i, t) in toks.iter().enumerate() {
        if t.text == "thread_local" && toks.get(i + 1).is_some_and(|n| n.text == "!") {
            let base = t.depth;
            let mut j = i + 3;
            while j < toks.len() && toks[j].depth > base {
                if toks[j].text == "static" {
                    if let Some(n) = toks.get(j + 1) {
                        out.insert(n.text);
                    }
                }
                j += 1;
            }
        }
    }
    out
}

fn is_ident(s: &str) -> bool {
    let mut c = s.chars();
    c.next().is_some_and(|f| f.is_alphabetic() || f == '_') && s != "_" && c.all(|x| x.is_alphanumeric() || x == '_')
}

struct Tok<'a> {
    text: &'a str,
    off: usize,
    depth: u32,
}

fn lex(src: &str) -> Vec<Tok<'_>> {
    use std::hash::{Hash, Hasher};
    type Packed = Vec<(u32, u32, u32)>;
    type Memo = HashMap<(u64, usize), Vec<(Box<str>, Packed)>>;
    static MEMO: OnceLock<Mutex<Memo>> = OnceLock::new();
    if src.len() < 512 {
        return lex_uncached(src);
    }
    let mut h = std::collections::hash_map::DefaultHasher::new();
    src.hash(&mut h);
    let key = (h.finish(), src.len());
    let memo = MEMO.get_or_init(Default::default);
    let rebuild = |packed: &Packed| -> Vec<Tok<'_>> {
        packed
            .iter()
            .map(|&(off, len, depth)| {
                let off = off as usize;
                Tok { text: &src[off..off + len as usize], off, depth }
            })
            .collect()
    };
    if let Some(hit) = memo
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&key)
        .and_then(|texts| texts.iter().find(|(text, _)| &**text == src))
        .map(|(_, packed)| rebuild(packed))
    {
        return hit;
    }
    let toks = lex_uncached(src);
    let packed: Packed = toks.iter().map(|t| (t.off as u32, t.text.len() as u32, t.depth)).collect();
    memo.lock().unwrap_or_else(|e| e.into_inner()).entry(key).or_default().push((src.into(), packed));
    toks
}

fn lex_uncached(src: &str) -> Vec<Tok<'_>> {
    let b = src.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    let mut depth: u32 = 0;
    while i < b.len() {
        if let Some(next) = trivia_end(b, i) {
            i = next;
            continue;
        }
        if let Some((text, next)) = token_at(src, i) {
            out.push(Tok { text, off: i, depth });
            i = next;
            continue;
        }
        let c = b[i];
        if c == b'}' {
            depth = depth.saturating_sub(1);
        }
        out.push(Tok { text: &src[i..i + 1], off: i, depth });
        if c == b'{' {
            depth += 1;
        }
        i += 1;
    }
    out
}

fn trivia_end(b: &[u8], i: usize) -> Option<usize> {
    if b[i].is_ascii_whitespace() {
        return Some(i + 1);
    }
    if b[i..].starts_with(b"//") {
        let mut i = i;
        while i < b.len() && b[i] != b'\n' {
            i += 1;
        }
        return Some(i);
    }
    if b[i..].starts_with(b"/*") {
        return Some(block_comment_end(b, i));
    }
    None
}

fn block_comment_end(b: &[u8], i: usize) -> usize {
    let mut i = i;
    let mut d = 0;
    while i < b.len() {
        if b[i..].starts_with(b"/*") {
            d += 1;
            i += 2;
        } else if b[i..].starts_with(b"*/") {
            d -= 1;
            i += 2;
            if d == 0 {
                break;
            }
        } else {
            i += 1;
        }
    }
    i
}

fn token_at(src: &str, i: usize) -> Option<(&str, usize)> {
    let b = src.as_bytes();
    let c = b[i];
    if c == b'r' && matches!(b.get(i + 1), Some(b'"' | b'#')) && raw_string_end(b, i + 1).is_some() {
        let end = raw_string_end(b, i + 1).unwrap_or(b.len());
        return Some((&src[i..end], end));
    }
    if c == b'b' && b.get(i + 1) == Some(&b'"') {
        let end = string_end(b, i + 1);
        return Some((&src[i..end], end));
    }
    if c == b'"' {
        let end = string_end(b, i);
        return Some((&src[i..end], end));
    }
    if c == b'\'' || (c == b'b' && b.get(i + 1) == Some(&b'\'')) {
        return Some(quote_token(src, i));
    }
    if c.is_ascii_alphabetic() || c == b'_' || c >= 0x80 {
        let end = ident_end(b, i);
        return Some((&src[i..end], end));
    }
    if c.is_ascii_digit() {
        let end = number_end(b, i);
        return Some((&src[i..end], end));
    }
    if b[i..].starts_with(b"::") {
        return Some(("::", i + 2));
    }
    None
}

fn quote_token(src: &str, i: usize) -> (&str, usize) {
    let b = src.as_bytes();
    let q = if b[i] == b'b' { i + 1 } else { i };
    match char_end(b, q) {
        Some(end) => (&src[i..end], end),
        None => ("'", q + 1),
    }
}

fn ident_end(b: &[u8], i: usize) -> usize {
    let mut i = i;
    while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_' || b[i] >= 0x80) {
        i += 1;
    }
    i
}

fn number_end(b: &[u8], i: usize) -> usize {
    let mut i = i;
    while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_' || (b[i] == b'.' && b.get(i + 1).is_some_and(u8::is_ascii_digit))) {
        i += 1;
    }
    i
}

fn string_end(b: &[u8], open: usize) -> usize {
    let mut i = open + 1;
    while i < b.len() {
        match b[i] {
            b'\\' => i += 2,
            b'"' => return i + 1,
            _ => i += 1,
        }
    }
    b.len()
}

fn raw_string_end(b: &[u8], at: usize) -> Option<usize> {
    let mut i = at;
    let mut hashes = 0;
    while b.get(i) == Some(&b'#') {
        hashes += 1;
        i += 1;
    }
    if b.get(i) != Some(&b'"') {
        return None;
    }
    i += 1;
    while i < b.len() {
        if b[i] == b'"' && b[i + 1..].iter().take(hashes).filter(|&&x| x == b'#').count() == hashes {
            return Some(i + 1 + hashes);
        }
        i += 1;
    }
    Some(b.len())
}

fn char_end(b: &[u8], q: usize) -> Option<usize> {
    let mut i = q + 1;
    if b.get(i) == Some(&b'\\') {
        i += 2;
        while i < b.len() && b[i] != b'\'' && i - q < 12 {
            i += 1;
        }
        return (b.get(i) == Some(&b'\'')).then_some(i + 1);
    }
    let s = std::str::from_utf8(&b[i..(i + 4).min(b.len())]).ok().or_else(|| {
        (1..4).rev().find_map(|n| std::str::from_utf8(&b[i..(i + n).min(b.len())]).ok())
    })?;
    let ch = s.chars().next()?;
    let after = i + ch.len_utf8();
    (b.get(after) == Some(&b'\'')).then_some(after + 1)
}

pub(crate) fn runtime_fn_name(text: &str) -> Option<String> {
    lex(text).windows(2).find(|w| w[0].text == "fn" && w[0].depth == 0)
        .map(|w| w[1].text.to_string())
}
pub(crate) fn runtime_identifiers(text: &str) -> BTreeSet<String> {
    lex(text).into_iter().filter(|t| is_ident(t.text)).map(|t| t.text.to_string()).collect()
}
pub(crate) fn rewrite_runtime_identifiers(text: &str, rename: &std::collections::BTreeMap<String, String>) -> String {
    let mut out = text.to_string();
    for token in lex(text).into_iter().rev() {
        if let Some(name) = rename.get(token.text) {
            out.replace_range(token.off..token.off + token.text.len(), name);
        }
    }
    out
}
