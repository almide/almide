use crate::rust_idents;

/// The private module the spliced runtime modules' bodies live in.
pub const RUNTIME_MODULE: &str = "almide_runtime";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Vis {
    Private,
    Crate,
    Pub,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TopItem {
    pub name: String,
    pub vis: Vis,
    /// The item's `#[cfg(…)]` attributes, verbatim: its re-export must exist
    /// exactly when it does.
    pub cfgs: Vec<String>,
}

type Tok<'a> = (usize, &'a str);

pub(crate) fn top_level_items(src: &str) -> Vec<TopItem> {
    let mut lexer = rust_idents::tokens(src);
    let toks: Vec<Tok> = std::iter::from_fn(|| lexer.next_token()).collect();
    Scan { src, toks: &toks }.items(0, toks.len())
}

pub(crate) fn runtime_reexports(bodies: &str) -> String {
    let mut seen = std::collections::HashSet::new();
    let mut out = String::new();
    for it in top_level_items(bodies) {
        let vis = match it.vis {
            Vis::Pub => "pub use",
            Vis::Crate => "pub(crate) use",
            Vis::Private => continue,
        };
        if !almide_ir::is_runtime_item_name(&it.name) || !seen.insert((it.name.clone(), it.cfgs.clone())) {
            continue;
        }
        for cfg in &it.cfgs {
            out.push_str(cfg);
            out.push('\n');
        }
        out.push_str(&format!("{vis} {RUNTIME_MODULE}::{};\n", it.name));
    }
    out
}

#[derive(Default)]
struct Acc {
    out: Vec<TopItem>,
    mods: Vec<(String, Vec<TopItem>)>,
    globs: Vec<(String, Vis, Vec<String>)>,
    macros: Vec<(String, Vec<(usize, Vis)>)>,
    unresolved: Vec<String>,
}

#[cfg(test)]
pub(crate) fn unresolved_top_level_macros(src: &str) -> Vec<String> {
    let mut lexer = rust_idents::tokens(src);
    let toks: Vec<Tok> = std::iter::from_fn(|| lexer.next_token()).collect();
    Scan { src, toks: &toks }.scan(0, toks.len()).unresolved
}

#[cfg(test)]
pub(crate) fn top_level_macros(src: &str) -> Vec<(String, usize)> {
    let mut lexer = rust_idents::tokens(src);
    let toks: Vec<Tok> = std::iter::from_fn(|| lexer.next_token()).collect();
    Scan { src, toks: &toks }.scan(0, toks.len()).macros.into_iter().map(|(m, d)| (m, d.len())).collect()
}

struct Scan<'s, 't> {
    src: &'s str,
    toks: &'t [Tok<'s>],
}

impl<'s> Scan<'s, '_> {
    fn tok(&self, i: usize) -> &'s str {
        self.toks.get(i).map_or("", |t| t.1)
    }

    fn is_ident(&self, i: usize) -> bool {
        self.tok(i).starts_with(|c: char| c == '_' || c.is_alphabetic())
    }

    fn group_end(&self, open: usize, end: usize) -> usize {
        let mut depth = 0usize;
        for i in open..end {
            match self.tok(i) {
                "(" | "[" | "{" => depth += 1,
                ")" | "]" | "}" => {
                    if depth <= 1 {
                        return i + 1;
                    }
                    depth -= 1;
                }
                _ => {}
            }
        }
        end
    }

    fn item_end(&self, from: usize, end: usize) -> usize {
        let mut i = from;
        while i < end {
            match self.tok(i) {
                ";" => return i + 1,
                "{" => return self.group_end(i, end),
                "(" | "[" => i = self.group_end(i, end),
                _ => i += 1,
            }
        }
        end
    }

    fn body_open(&self, from: usize, end: usize) -> Option<usize> {
        let mut i = from;
        while i < end {
            match self.tok(i) {
                "{" => return Some(i),
                ";" => return None,
                "(" | "[" => i = self.group_end(i, end),
                _ => i += 1,
            }
        }
        None
    }

    fn visibility(&self, i: usize, end: usize) -> (Vis, usize) {
        if self.tok(i) != "pub" {
            return (Vis::Private, i);
        }
        if self.tok(i + 1) == "(" {
            return (Vis::Crate, self.group_end(i + 1, end));
        }
        (Vis::Pub, i + 1)
    }

    fn qualifiers(&self, mut j: usize) -> usize {
        loop {
            match (self.tok(j), self.tok(j + 1)) {
                ("unsafe" | "async" | "default" | "safe", _) => j += 1,
                ("const", "fn" | "unsafe" | "async" | "extern") => j += 1,
                ("extern", next) if next != "{" && next != "crate" => j += 1,
                _ => return j,
            }
        }
    }

    fn items(&self, start: usize, end: usize) -> Vec<TopItem> {
        self.scan(start, end).out
    }

    fn scan(&self, start: usize, end: usize) -> Acc {
        let mut acc = Acc::default();
        let mut cfgs: Vec<String> = Vec::new();
        let mut i = start;
        while i < end {
            if self.tok(i) == "#" {
                let open = if self.tok(i + 1) == "!" { i + 2 } else { i + 1 };
                let close = self.group_end(open, end);
                if self.tok(open + 1) == "cfg" {
                    let (a, b) = (self.toks[i].0, self.toks[close - 1].0 + 1);
                    cfgs.push(self.src[a..b].to_string());
                }
                i = close;
                continue;
            }
            let (vis, j) = self.visibility(i, end);
            let j = self.qualifiers(j);
            let next = self.item(j, end, vis, &cfgs, &mut acc);
            cfgs.clear();
            i = next.max(i + 1);
        }
        for (path, vis, cfgs) in std::mem::take(&mut acc.globs) {
            let Some((_, inner)) = acc.mods.iter().find(|(m, _)| *m == path) else { continue };
            let found: Vec<TopItem> = inner
                .iter()
                .filter(|it| it.vis != Vis::Private)
                .map(|it| {
                    let vis = if vis == Vis::Pub && it.vis == Vis::Pub { Vis::Pub } else { vis.min_crate() };
                    TopItem { name: it.name.clone(), vis, cfgs: [cfgs.clone(), it.cfgs.clone()].concat() }
                })
                .collect();
            acc.out.extend(found);
        }
        acc
    }

    fn item(&self, j: usize, end: usize, vis: Vis, cfgs: &[String], acc: &mut Acc) -> usize {
        let item_end = self.item_end(j, end);
        match (self.tok(j), self.tok(j + 1)) {
            ("fn" | "struct" | "enum" | "union" | "trait" | "type" | "const" | "static" | "mod", _) => {
                let k = if self.tok(j + 1) == "mut" { j + 2 } else { j + 1 };
                let name = self.tok(k);
                if self.tok(j) == "mod"
                    && let Some(open) = self.body_open(k, end)
                {
                    let close = self.group_end(open, end);
                    acc.mods.push((name.to_string(), self.items(open + 1, close - 1)));
                }
                if self.is_ident(k) && name != "_" {
                    acc.out.push(TopItem { name: name.to_string(), vis, cfgs: cfgs.to_vec() });
                }
                item_end
            }
            ("use", _) => {
                self.use_names(j + 1, item_end, vis, cfgs, acc);
                item_end
            }
            ("extern", "{") => {
                let close = self.group_end(j + 1, end);
                for mut it in self.items(j + 2, close - 1) {
                    it.cfgs = [cfgs.to_vec(), it.cfgs].concat();
                    acc.out.push(it);
                }
                close
            }
            ("thread_local", "!") => self.thread_local(j, end, cfgs, acc),
            ("macro_rules", "!") => {
                let def = self.macro_items(j + 3, item_end);
                acc.macros.push((self.tok(j + 2).to_string(), def));
                item_end
            }
            (name, "!") if self.is_ident(j) => {
                self.macro_call(name, j + 2, item_end, cfgs, acc);
                item_end
            }
            _ => item_end,
        }
    }

    fn thread_local(&self, j: usize, end: usize, cfgs: &[String], acc: &mut Acc) -> usize {
        let close = self.group_end(j + 2, end);
        let mut k = j + 3;
        while k < close {
            let (svis, s) = self.visibility(k, close);
            if self.tok(s) == "static" && self.is_ident(s + 1) {
                acc.out.push(TopItem { name: self.tok(s + 1).to_string(), vis: svis, cfgs: cfgs.to_vec() });
            }
            k = self.item_end(s, close).max(k + 1);
        }
        close
    }

    fn macro_items(&self, from: usize, end: usize) -> Vec<(usize, Vis)> {
        let mut params: Vec<&str> = Vec::new();
        let mut out = Vec::new();
        for i in from..end {
            if self.tok(i) == "$" && self.tok(i + 2) == ":" && self.is_ident(i + 1) {
                params.push(self.tok(i + 1));
            }
            let declares = matches!(self.tok(i), "fn" | "struct" | "enum" | "const" | "static" | "type");
            if declares
                && self.tok(i + 1) == "$"
                && let Some(pos) = params.iter().position(|p| *p == self.tok(i + 2))
            {
                let vis = if i > 0 && self.tok(i - 1) == "pub" { Vis::Pub } else { Vis::Private };
                out.push((pos, vis));
            }
        }
        out
    }

    fn macro_call(&self, name: &str, from: usize, end: usize, cfgs: &[String], acc: &mut Acc) {
        let Some((_, def)) = acc.macros.iter().find(|(m, _)| m == name) else {
            acc.unresolved.push(name.to_string());
            return;
        };
        let close = self.group_end(from, end);
        let mut args: Vec<Vec<&str>> = vec![Vec::new()];
        let mut i = from + 1;
        while i + 1 < close {
            match self.tok(i) {
                "," => args.push(Vec::new()),
                "(" | "[" | "{" => {
                    let e = self.group_end(i, close);
                    if let Some(a) = args.last_mut() {
                        a.extend(self.toks[i..e].iter().map(|t| t.1));
                    }
                    i = e;
                    continue;
                }
                t => {
                    if let Some(a) = args.last_mut() {
                        a.push(t);
                    }
                }
            }
            i += 1;
        }
        let found: Vec<TopItem> = def
            .iter()
            .filter_map(|(pos, vis)| match args.get(*pos).map(Vec::as_slice) {
                Some([one]) => Some(TopItem { name: (*one).to_string(), vis: *vis, cfgs: cfgs.to_vec() }),
                _ => None,
            })
            .collect();
        acc.out.extend(found);
    }

    fn use_names(
        &self,
        from: usize,
        end: usize,
        vis: Vis,
        cfgs: &[String],
        acc: &mut Acc,
    ) {
        let leaf_end = |i: usize| matches!(self.tok(i), "," | "{" | "}" | ";" | "");
        let mut i = from;
        let mut leaf: Vec<&str> = Vec::new();
        while i < end {
            if !leaf_end(i) {
                leaf.push(self.tok(i));
                i += 1;
                continue;
            }
            let opens_group = self.tok(i) == "{";
            if let Some(name) = Self::leaf_name(&leaf, opens_group) {
                if name == "*" {
                    let path: Vec<&str> = leaf.iter().copied().filter(|t| *t != ":" && *t != "*").collect();
                    if let [single] = path.as_slice() {
                        acc.globs.push(((*single).to_string(), vis, cfgs.to_vec()));
                    }
                } else if name != "_" && name != "self" {
                    acc.out.push(TopItem { name, vis, cfgs: cfgs.to_vec() });
                }
            }
            leaf.clear();
            i += 1;
        }
    }

    fn leaf_name(leaf: &[&str], opens_group: bool) -> Option<String> {
        if opens_group || leaf.is_empty() {
            return None;
        }
        if let Some(p) = leaf.iter().position(|t| *t == "as") {
            return leaf.get(p + 1).map(|s| (*s).to_string());
        }
        leaf.last().filter(|t| **t != ":").map(|s| (*s).to_string())
    }
}

impl Vis {
    fn min_crate(self) -> Vis {
        match self {
            Vis::Pub | Vis::Crate => Vis::Crate,
            Vis::Private => Vis::Private,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(src: &str) -> Vec<(String, Vis)> {
        top_level_items(src).into_iter().map(|it| (it.name, it.vis)).collect()
    }

    #[test]
    fn the_scanner_sees_top_level_items_only() {
        let src = r#"
            use std::io::Read as _;
            pub use a::{b, c as d};
            pub fn mk(x: i64) -> i64 { let s = "fn hidden() {}"; let c = '{'; x }
            /* fn commented() {} */
            pub(crate) const fn almide_x<const N: usize>() -> usize { N }
            struct S { f: i64 }
            impl S { pub fn method(&self) {} }
            static mut RT_Y: i64 = 0;
            const Z: S = S { f: 1 };
            extern "C" { fn signal(s: i32) -> i32; }
            thread_local! { pub static RT_T: i64 = 0; static U: i64 = 1; }
            macro_rules! m { () => { fn in_macro() {} } }
            mod inner { pub fn almide_rt_in() {} fn private_in() {} }
            pub use inner::*;
            #[cfg(unix)]
            pub fn almide_unix_only() {}
            pub extern "C" fn almide_c() {}
        "#;
        let got = names(src);
        let want: Vec<(&str, Vis)> = vec![
            ("b", Vis::Pub), ("d", Vis::Pub), ("mk", Vis::Pub), ("almide_x", Vis::Crate), ("S", Vis::Private),
            ("RT_Y", Vis::Private), ("Z", Vis::Private), ("signal", Vis::Private), ("RT_T", Vis::Pub),
            ("U", Vis::Private), ("inner", Vis::Private), ("almide_unix_only", Vis::Pub), ("almide_c", Vis::Pub),
            ("almide_rt_in", Vis::Pub),
        ];
        assert_eq!(got, want.into_iter().map(|(n, v)| (n.to_string(), v)).collect::<Vec<_>>());
        let unix = top_level_items(src).into_iter().find(|it| it.name == "almide_unix_only").unwrap();
        assert_eq!(unix.cfgs, vec!["#[cfg(unix)]".to_string()]);
    }

    #[test]
    fn only_runtime_namespace_items_are_reexported() {
        let re = runtime_reexports(
            "pub fn mk() {}\npub fn almide_rt_matrix_mul() {}\nfn almide_private() {}\n#[cfg(windows)]\npub fn almide_win() {}\npub struct AlmideMatrix;\npub fn request() {}\n",
        );
        assert_eq!(
            re,
            "pub use almide_runtime::almide_rt_matrix_mul;\n#[cfg(windows)]\npub use almide_runtime::almide_win;\npub use almide_runtime::AlmideMatrix;\n"
        );
    }

    #[test]
    fn no_crate_root_runtime_name_is_a_user_spelling() {
        let all: std::collections::HashSet<&str> =
            crate::generated::rust_runtime::RUST_RUNTIME_MODULES.iter().map(|(m, _)| *m).collect();
        let inline = format!(
            "{}{}\n{}",
            crate::rust_runtime_prelude(false),
            crate::rust_runtime_modules(&all),
            crate::generated::rust_runtime::ALMIDE_KERNEL_INLINE
        );
        for (render, root) in [("inline", inline), ("rlib", crate::emit_runtime_crate())] {
            let bad: Vec<String> = top_level_items(&root)
                .into_iter()
                .filter(|it| !almide_ir::is_runtime_item_name(&it.name))
                .map(|it| it.name)
                .collect();
            assert!(bad.is_empty(), "{render} runtime puts names a user item can spell at the crate root: {bad:?}");
        }
    }

    #[test]
    fn every_top_level_macro_is_one_the_scanner_reads() {
        let all: std::collections::HashSet<&str> =
            crate::generated::rust_runtime::RUST_RUNTIME_MODULES.iter().map(|(m, _)| *m).collect();
        let mut bodies = crate::rust_runtime_modules(&all);
        let open = bodies.find("use super::*;").expect("runtime module");
        bodies = bodies[open..].to_string();
        let prelude = crate::rust_runtime_prelude(false);
        let itemless: Vec<String> =
            top_level_macros(&prelude).into_iter().filter(|(_, n)| *n == 0).map(|(m, _)| m).collect();
        for (what, src) in [("runtime modules", bodies), ("prelude", prelude)] {
            let mut unresolved = unresolved_top_level_macros(&src);
            unresolved.retain(|m| !itemless.contains(m));
            assert!(unresolved.is_empty(), "{what}: top-level macro invocations the item scanner cannot read: {unresolved:?}");
        }
    }

    #[test]
    fn local_macro_items_are_seen() {
        let src = "macro_rules! gen { ($name:ident, $ty:ty) => { pub fn $name(x: $ty) -> $ty { x } }; }\ngen!(almide_rt_a, i64);\ngen!(almide_rt_b, u8);\n";
        assert_eq!(names(src), vec![("almide_rt_a".to_string(), Vis::Pub), ("almide_rt_b".to_string(), Vis::Pub)]);
        assert!(unresolved_top_level_macros(src).is_empty());
        assert_eq!(unresolved_top_level_macros("other!(x);\n"), vec!["other".to_string()]);
    }

    #[test]
    fn helpers_stay_private_and_the_api_is_reexported() {
        let all: std::collections::HashSet<&str> =
            crate::generated::rust_runtime::RUST_RUNTIME_MODULES.iter().map(|(m, _)| *m).collect();
        let root: Vec<String> = top_level_items(&crate::rust_runtime_modules(&all)).into_iter().map(|it| it.name).collect();
        for helper in ["mk", "sha256", "request", "json_quote", "decode_str", "FsBeneathError"] {
            assert!(!root.iter().any(|n| n == helper), "`{helper}` reached the crate root");
        }
        for api in ["almide_rt_matrix_mul", "AlmideMatrix", RUNTIME_MODULE] {
            assert!(root.iter().any(|n| n == api), "`{api}` is missing from the crate root");
        }
    }
}
