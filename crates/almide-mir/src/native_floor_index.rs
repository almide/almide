type TopItem<'a> = (ItemKind, &'a str, &'a str, bool);

struct RtItem {
    text: &'static str,
}

struct RuntimeIndex {
    host_built: std::collections::BTreeMap<usize, &'static str>,
    items: HashMap<&'static str, RtItem>,
    defined: BTreeSet<&'static str>,
    trait_methods: BTreeSet<&'static str>,
    fns: BTreeSet<&'static str>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ItemKind {
    Fn,
    Const,
    Type,
    Impl,
    Other,
}

fn top_level_items(src: &str) -> Vec<TopItem<'_>> {
    scan_items(src, false)
}

fn scan_items(src: &str, with_attrs: bool) -> Vec<TopItem<'_>> {
    let mut scan = ItemScan { src, toks: lex(src), out: Vec::new(), i: 0, cfg_attr: false, attr_start: None, with_attrs };
    while scan.i < scan.toks.len() {
        if !scan.step() {
            break;
        }
    }
    scan.out
}

struct ItemScan<'a> {
    src: &'a str,
    toks: Vec<Tok<'a>>,
    out: Vec<TopItem<'a>>,
    i: usize,
    cfg_attr: bool,
    attr_start: Option<usize>,
    with_attrs: bool,
}

impl<'a> ItemScan<'a> {
    fn step(&mut self) -> bool {
        let (depth, text, start_off) = {
            let t = &self.toks[self.i];
            (t.depth, t.text, t.off)
        };
        if depth != 0 {
            self.i += 1;
            return true;
        }
        if text == "#" {
            self.attribute();
            return true;
        }
        let j = self.skip_qualifiers(self.i);
        let Some(kw) = self.toks.get(j).map(|t| t.text) else { return false };
        let (kind, name_at) = match kw {
            "fn" => (ItemKind::Fn, j + 1),
            "const" | "static" => (ItemKind::Const, j + 1),
            "struct" | "enum" | "type" | "union" => (ItemKind::Type, j + 1),
            "trait" | "mod" | "macro_rules" => (ItemKind::Other, j + 1),
            "thread_local" if self.toks.get(j + 1).is_some_and(|t| t.text == "!")
                && self.toks.get(j + 2).is_some_and(|t| t.text == "{") => {
                self.thread_local_item(j, start_off);
                return true;
            }
            "impl" => {
                self.impl_item(j, start_off);
                return true;
            }
            "use" => {
                let end = item_end(&self.toks, j);
                self.finish(end);
                return true;
            }
            _ => {
                self.i += 1;
                return true;
            }
        };
        let name_at = if kw == "macro_rules" { name_at + 1 } else { name_at };
        self.named_item(kind, name_at, start_off)
    }

    fn attribute(&mut self) {
        let toks = &self.toks;
        let start = self.i;
        let mut j = start + 1;
        while j < toks.len() && !(toks[j].text == "]" && toks[j].depth == 0) {
            j += 1;
        }
        self.cfg_attr |= toks[start..j].iter().any(|t| t.text == "cfg" || t.text == "cfg_attr");
        self.attr_start.get_or_insert(toks[start].off);
        self.i = j + 1;
    }

    fn skip_qualifiers(&self, i: usize) -> usize {
        let toks = &self.toks;
        let mut j = i;
        if toks[j].text == "pub" {
            j += 1;
            if toks.get(j).is_some_and(|t| t.text == "(") {
                while j < toks.len() && toks[j].text != ")" {
                    j += 1;
                }
                j += 1;
            }
        }
        while toks.get(j).is_some_and(|t| matches!(t.text, "const" | "unsafe" | "extern" | "async") && toks.get(j + 1).is_some_and(|n| matches!(n.text, "fn" | "impl" | "unsafe" | "extern" | "\"C\""))) {
            j += 1;
        }
        j
    }

    fn end_off(&self, end: usize) -> usize {
        self.toks.get(end).map(|t| t.off + t.text.len()).unwrap_or(self.src.len())
    }

    fn finish(&mut self, end: usize) {
        self.i = end + 1;
        self.cfg_attr = false;
        self.attr_start = None;
    }

    fn thread_local_item(&mut self, j: usize, start_off: usize) {
        let end = item_end(&self.toks, j);
        let end_off = self.end_off(end);
        let inner = &self.src[self.toks[j + 2].off + 1..self.toks[end].off];
        let items = top_level_items(inner);
        let conditional = self.cfg_attr || items.iter().any(|(_, _, _, cfg)| *cfg);
        let valid = !items.is_empty() && items.iter().all(|(kind, _, text, _)|
            *kind == ItemKind::Const && lex(text).iter().take(3).any(|t| t.text == "static"));
        let from = self.attr_start.unwrap_or(start_off);
        let whole = &self.src[from..end_off];
        for (_, name, _, _) in items {
            self.out.push((ItemKind::Const, name, whole, conditional || !valid));
        }
        self.finish(end);
    }

    fn impl_item(&mut self, j: usize, start_off: usize) {
        let end = item_end(&self.toks, j);
        let end_off = self.end_off(end);
        if let Some(name) = impl_self_type(&self.toks[j..=end.min(self.toks.len() - 1)]) {
            let src: &'a str = self.src;
            let from = if self.with_attrs { self.attr_start.unwrap_or(start_off) } else { start_off };
            self.out.push((ItemKind::Impl, name, &src[from..end_off], self.cfg_attr));
        }
        self.finish(end);
    }

    fn named_item(&mut self, kind: ItemKind, name_at: usize, start_off: usize) -> bool {
        let Some(name) = self.toks.get(name_at).map(|t| t.text) else { return false };
        let end = if kind == ItemKind::Const { const_end(&self.toks, name_at) } else { item_end(&self.toks, name_at) };
        let end_off = self.end_off(end);
        let from = if self.with_attrs || matches!(kind, ItemKind::Type | ItemKind::Fn) { self.attr_start.unwrap_or(start_off) } else { start_off };
        let src: &'a str = self.src;
        self.out.push((kind, name, &src[from..end_off], self.cfg_attr));
        self.finish(end);
        true
    }
}

fn impl_self_type<'a>(toks: &[Tok<'a>]) -> Option<&'a str> {
    impl_parts(toks).map(|(_, ty)| ty)
}

fn impl_parts<'a>(toks: &[Tok<'a>]) -> Option<(Option<&'a str>, &'a str)> {
    let start = toks.iter().position(|t| t.text == "impl" && t.depth == 0)?;
    let toks = &toks[start..];
    let base = toks.first()?.depth;
    let mut k = 1;
    if toks.get(k).is_some_and(|t| t.text == "<") {
        let mut n = 0i32;
        while let Some(t) = toks.get(k) {
            match t.text {
                "<" => n += 1,
                ">" => n -= 1,
                _ => {}
            }
            k += 1;
            if n == 0 {
                break;
            }
        }
    }
    let head = &toks[k..];
    let open = head_stop(head, 0).filter(|&o| head[o].text == "{" && head[o].depth == base)?;
    let first_ident = |ts: &[Tok<'a>]| ts.iter().map(|t| t.text).find(|s| is_ident(s) && !matches!(*s, "dyn" | "mut"));
    match head[..open].iter().position(|t| t.text == "for") {
        Some(f) => Some((first_ident(&head[..f]), first_ident(&head[f + 1..open])?)),
        None => Some((None, first_ident(&head[..open])?)),
    }
}

fn const_end(toks: &[Tok], from: usize) -> usize {
    let base = toks[from].depth;
    let mut nest = 0i32;
    for (j, t) in toks.iter().enumerate().skip(from) {
        match t.text {
            "(" | "[" => nest += 1,
            ")" | "]" => nest -= 1,
            ";" if t.depth == base && nest == 0 => return j,
            _ => {}
        }
    }
    toks.len().saturating_sub(1)
}

fn item_end(toks: &[Tok], from: usize) -> usize {
    let base = toks[from].depth;
    match head_stop(toks, from) {
        Some(j) if toks[j].text == "{" => {
            let mut k = j + 1;
            while k < toks.len() && !(toks[k].text == "}" && toks[k].depth == base) {
                k += 1;
            }
            k
        }
        Some(j) => j,
        None => toks.len().saturating_sub(1),
    }
}

fn head_stop(toks: &[Tok], from: usize) -> Option<usize> {
    let base = toks[from].depth;
    let mut nest = 0i32;
    let mut angle = 0i32;
    let mut j = from;
    while j < toks.len() {
        let t = &toks[j];
        if t.depth == base {
            match t.text {
                "(" | "[" => nest += 1,
                ")" | "]" => nest -= 1,
                "<" => angle += 1,
                ">" if j > 0 && matches!(toks[j - 1].text, "-" | "=") && toks[j - 1].off + 1 == t.off => {}
                ">" => angle = (angle - 1).max(0),
                ";" if nest == 0 && angle == 0 => return Some(j),
                "{" if nest == 0 && angle == 0 => return Some(j),
                "{" => {
                    j += 1;
                    while j < toks.len() && !(toks[j].text == "}" && toks[j].depth == base) {
                        j += 1;
                    }
                }
                _ => {}
            }
        }
        j += 1;
    }
    None
}

fn rust_signature(text: &str) -> Option<(Vec<String>, String)> {
    let toks = lex(text);
    let fn_at = toks.iter().position(|t| t.text == "fn")?;
    let mut generic_depth = 0i32;
    let open = (fn_at + 2..toks.len()).find(|&i| {
        match toks[i].text {
            "<" => generic_depth += 1,
            ">" if toks.get(i.wrapping_sub(1)).is_none_or(|t| t.text != "-") => generic_depth -= 1,
            "(" if generic_depth == 0 => return true,
            _ => {}
        }
        false
    })?;
    let close = {
        let mut n = 0i32;
        (open..toks.len()).find(|&k| {
            match toks[k].text {
                "(" => n += 1,
                ")" => n -= 1,
                _ => {}
            }
            n == 0
        })?
    };
    let inner = &text[toks[open].off + 1..toks[close].off];
    let mut params = Vec::new();
    let mut depth = 0i32;
    let mut cur = String::new();
    for (i, c) in inner.char_indices() {
        match c {
            '<' | '(' | '[' => depth += 1,
            '>' if i > 0 && inner.as_bytes()[i - 1] == b'-' => {}
            '>' | ')' | ']' => depth -= 1,
            _ => {}
        }
        if c == ',' && depth == 0 {
            params.push(std::mem::take(&mut cur));
        } else {
            cur.push(c);
        }
    }
    if !cur.trim().is_empty() {
        params.push(cur);
    }
    let params = params
        .into_iter()
        .map(|p| p.split_once(':').map(|(_, t)| t.trim().to_string()))
        .collect::<Option<Vec<_>>>()?;
    let body_open = (close + 1..toks.len()).find(|&k| toks[k].text == "{" || toks[k].text == "where")?;
    let after = &text[toks[close].off + 1..toks[body_open].off];
    let ret = after.trim().strip_prefix("->").map(|r| r.trim().to_string()).unwrap_or_default();
    Some((params, ret))
}

fn references_in(rt: &RuntimeIndex, text: &str) -> Result<Vec<String>, String> {
    references_with_supplied(rt, text, &BTreeSet::new())
}

fn references_with_supplied(rt: &RuntimeIndex, text: &str, supplied: &BTreeSet<&str>) -> Result<Vec<String>, String> {
    let mut own = supplied.clone();
    for (kind, name, item, _) in top_level_items(text) {
        if kind == ItemKind::Other && lex(item).iter().take_while(|t| t.text != name).any(|t| t.text == "mod") {
            own.extend(defined_names(item));
            own.extend(thread_local_names(item));
            own.extend(std_imports(item));
        }
    }
    references_seeded(rt, text, &own).map(|mut refs| {
        refs.retain(|name| !supplied.contains(name.as_str()));
        refs
    })
}

fn std_imports(text: &str) -> BTreeSet<&str> {
    let toks = lex(text);
    let mut out = BTreeSet::new();
    for (at, t) in toks.iter().enumerate() {
        let opens = at == 0 || matches!(toks[at - 1].text, "{" | "}" | ";" | "]" | ")" | "pub");
        if t.text != "use" || !opens || !toks.get(at + 1).is_some_and(|r| matches!(r.text, "std" | "core" | "alloc")) {
            continue;
        }
        let mut from = Vec::new();
        for (i, t) in toks.iter().enumerate().skip(at + 1) {
            match t.text {
                ";" => break,
                "{" => from.push(toks[i - 2].text),
                "}" => drop(from.pop()),
                name if is_ident(name) && matches!(toks.get(i + 1).map(|n| n.text), Some("," | "}" | ";")) => {
                    out.extend(if name == "self" { from.last().copied() } else { Some(name) });
                }
                _ => {}
            }
        }
    }
    out
}

fn references_seeded<'t>(rt: &RuntimeIndex, text: &'t str, own: &BTreeSet<&'t str>) -> Result<Vec<String>, String> {
    let toks = lex(text);
    let header = header_items();
    let mut out = Vec::new();
    let mut locals: BTreeSet<&str> = own.clone();
    for (i, t) in toks.iter().enumerate() {
        let s = t.text;
        if !is_ident(s) {
            continue;
        }
        let at = IdentAt {
            s,
            prev: i.checked_sub(1).map(|k| toks[k].text),
            range: i.checked_sub(2).is_some_and(|k| toks[k].text == "." && toks[k + 1].text == "." && toks[k + 1].off == toks[k].off + 1),
            next: toks.get(i + 1).map(|t| t.text),
            after_next: toks.get(i + 2).map(|t| t.text),
        };
        let prev2 = i.checked_sub(2).map(|k| toks[k].text);
        let fs_item_ref = !own.is_empty() && matches!((at.prev, prev2), (Some("::"), Some("super")) | (Some("mut"), Some("&")));
        let step = match by_position(rt, &at) {
            Some(_) if fs_item_ref => by_name(rt, header, &locals, &at),
            Some(step) => step,
            None => by_name(rt, header, &locals, &at),
        };
        match step {
            RefStep::Fail => return Err(s.to_string()),
            RefStep::Take => out.push(s.to_string()),
            RefStep::Local => {
                locals.insert(s);
            }
            RefStep::Skip => {}
        }
    }
    Ok(out)
}

struct IdentAt<'t> {
    s: &'t str,
    prev: Option<&'t str>,
    range: bool,
    next: Option<&'t str>,
    after_next: Option<&'t str>,
}

enum RefStep {
    Fail,
    Take,
    Local,
    Skip,
}

fn by_position(rt: &RuntimeIndex, at: &IdentAt) -> Option<RefStep> {
    let (s, next) = (at.s, at.next);
    let prev = if at.range { None } else { at.prev };
    if prev == Some(".") && rt.trait_methods.contains(s) {
        return Some(RefStep::Fail);
    }
    if prev == Some(".") && rt.items.contains_key(s) && !rt.defined.contains(s) {
        return Some(RefStep::Take);
    }
    if matches!(prev, Some("." | "::" | "'")) {
        return Some(RefStep::Skip);
    }
    if prev == Some("fn") {
        return Some(RefStep::Skip);
    }
    let closure_param = prev == Some("|") && matches!(next, Some("|" | "," | ":"));
    if matches!(prev, Some("let" | "mut" | "ref")) || closure_param || (next == Some(":") && prev != Some("::")) {
        return Some(RefStep::Local);
    }
    None
}

fn by_name(rt: &RuntimeIndex, header: &BTreeSet<&'static str>, locals: &BTreeSet<&str>, at: &IdentAt) -> RefStep {
    let (s, next) = (at.s, at.next);
    if header.contains(s) {
        return RefStep::Skip;
    }
    if rt.items.contains_key(s) {
        return RefStep::Take;
    }
    if locals.contains(s) {
        return RefStep::Skip;
    }
    let macro_call = next == Some("!") && at.after_next.is_some_and(|t| matches!(t, "(" | "[" | "{"));
    let used_as_item = matches!(next, Some("(" | "::")) || macro_call || s.chars().next().is_some_and(|c| c.is_uppercase());
    if rt.defined.contains(s) && used_as_item {
        return RefStep::Fail;
    }
    if rt.defined.contains(s) && !rt.items.contains_key(s) && !locals.contains(s) && rt.fns.contains(s) {
        return RefStep::Fail;
    }
    RefStep::Skip
}

pub(crate) fn pub_items(text: &str) -> String {
    let toks = lex(text);
    let mut edits: Vec<(usize, usize, &str)> = Vec::new();
    let mut i = 0;
    let mut expect_item = true;
    let mut nested = false;
    while i < toks.len() {
        let t = &toks[i];
        if t.depth != 0 {
            nested = true;
            i += 1;
            continue;
        }
        if t.text == "}" {
            nested = false;
            expect_item = true;
            i += 1;
            continue;
        }
        if nested {
            nested = false;
            expect_item = true;
        }
        if t.text == "#" {
            i = attr_close(&toks, i) + 1;
            continue;
        }
        if expect_item {
            expect_item = false;
            if let Some(edit) = pub_edit(&toks, i) {
                edits.push(edit);
            }
        }
        if t.text == ";" {
            expect_item = true;
        }
        i += 1;
    }
    let mut out = text.to_string();
    for (off, len, rep) in edits.into_iter().rev() {
        out.replace_range(off..off + len, rep);
    }
    out
}

fn attr_close(toks: &[Tok], i: usize) -> usize {
    let mut j = i + 1;
    let mut brackets = 0i32;
    while j < toks.len() {
        match toks[j].text {
            "[" => brackets += 1,
            "]" => {
                brackets -= 1;
                if brackets == 0 {
                    break;
                }
            }
            _ => {}
        }
        j += 1;
    }
    j
}

fn pub_edit(toks: &[Tok], i: usize) -> Option<(usize, usize, &'static str)> {
    let t = &toks[i];
    if t.text == "pub" && toks.get(i + 1).is_some_and(|n| n.text == "(") {
        return toks[i + 1..].iter().find(|n| n.text == ")").map(|close| (t.off, close.off + 1 - t.off, "pub"));
    }
    let opens = matches!(t.text, "fn" | "const" | "static" | "struct" | "enum" | "type" | "trait" | "mod" | "union" | "unsafe" | "use")
        && !(t.text == "unsafe" && toks.get(i + 1).is_some_and(|n| n.text == "impl"));
    opens.then_some((t.off, 0, "pub "))
}

#[cfg(test)]
mod thread_local_item_tests {
    use super::*;
    #[test]
    fn macro_statics_share_one_complete_declaration_and_keep_conditional_gates() {
        let src = "thread_local! { static A: Cell<i64> = Cell::new(0); static B: RefCell<AlmideList<i64>> = RefCell::new(AlmideList::new()); } fn after() {}";
        let items = top_level_items(src);
        assert_eq!(items.iter().map(|(_, n, _, c)| (*n, *c)).collect::<Vec<_>>(), [("A", false), ("B", false), ("after", false)]);
        assert_eq!(items[0].2, items[1].2);
        assert!(items[0].2.starts_with("thread_local!"));
        for gated in [
            "#[cfg(unix)] thread_local! { static A: Cell<i64> = Cell::new(0); }",
            "thread_local! { #[cfg(unix)] static A: Cell<i64> = Cell::new(0); static B: i64 = 0; }",
        ] { assert!(top_level_items(gated).iter().all(|(_, _, _, cfg)| *cfg)); }
        assert_eq!(top_level_items("other_macro! { static A: i64 = 0; }").len(), 0);
    }
}

pub(crate) fn route_process_exits(text: &str, target: &str) -> String {
    let toks = lex(text);
    let mut out = text.to_string();
    for w in toks.windows(6).rev() {
        if w.iter().map(|t| t.text).eq(["std", "::", "process", "::", "exit", "("]) {
            out.replace_range(w[0].off..w[4].off + w[4].text.len(), target);
        }
    }
    out
}

#[cfg(test)]
mod exit_routing_tests {
    use super::*;
    #[test]
    fn exit_calls_route_without_rewriting_user_bytes_or_comments() {
        let src = r##"fn f() { println!("std::process::exit(1)"); let raw = r#"std::process::exit(2)"#; /* std::process::exit(3) */ std :: process :: exit (4); }"##;
        assert_eq!(route_process_exits(src, "routed"), src.replace("std :: process :: exit (4)", "routed (4)"));
    }
}

#[cfg(test)]
mod runtime_visibility_tests {
    use super::*;
    #[test]
    fn consecutive_items_after_empty_or_nested_bodies_are_exported() {
        let input = "fn a() {} fn b() { if true { let _ = 1; } } pub(crate) struct C; impl Drop for C { fn drop(&mut self) {} } fn d() {}";
        let output = pub_items(input);
        for name in ["a", "b", "d"] { assert!(output.contains(&format!("pub fn {name}")), "{output}"); }
        assert!(output.contains("pub struct C"));
        assert!(!output.contains("pub impl"));
        assert!(!output.contains("pub fn drop"));
    }
}

#[cfg(test)]
mod const_generic_head_tests {
    use super::*;
    #[test]
    fn a_const_generic_argument_block_stays_in_the_impl_head() {
        let src = "impl<const D: i64> R<{ D }> { pub const M: i64 = D; } pub struct S; impl Tr<{ 1 }> for T<{ 2 }> where T<{ 2 }>: Copy, { fn f() -> Vec<u8> { vec![] } } fn g() -> Box<dyn Fn(i64) -> i64> { todo!() }";
        let items = top_level_items(src);
        let names: Vec<_> = items.iter().map(|(_, n, _, _)| *n).collect();
        assert_eq!(names, ["R", "S", "T", "g"], "{:?}", items.iter().map(|i| i.2).collect::<Vec<_>>());
        assert_eq!(items[0].2, "impl<const D: i64> R<{ D }> { pub const M: i64 = D; }");
        assert!(items[2].2.ends_with("{ vec![] } }"));
        assert!(items[3].2.ends_with("{ todo!() }"));
    }
}

#[cfg(test)]
mod std_import_tests {
    use super::*;

    #[test]
    fn a_use_of_rusts_own_crates_brings_its_names_in_and_no_other_use_does() {
        let src = "mod m { use std::fs::{self, File, Metadata as Meta}; pub use std::{io::{self as sio, Read}, path::Path}; use core::mem; use super::{Code, Keep}; use wasmtime::Engine; fn f() { g(x.use_it, std::env::args) } }";
        assert_eq!(std_imports(src), BTreeSet::from(["fs", "File", "Meta", "sio", "Read", "Path", "mem"]));
    }

    #[test]
    fn a_module_that_imports_stds_file_does_not_reach_the_runtimes() {
        let rt = runtime_index();
        assert!(rt.defined.contains("File") && !rt.items.contains_key("File"));
        let body = "fn f(p: &str) { let _ = File::open(p); }";
        assert_eq!(references_in(rt, &format!("mod m {{ {body} }}")), Err("File".to_string()));
        assert_eq!(references_in(rt, &format!("mod m {{ use std::fs::File; {body} }}")), Ok(vec![]));
    }
}
