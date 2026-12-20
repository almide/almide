/// The kinds a site has, as the record writes them.
pub const KINDS: &[&str] = &["unsafe", "extern", "asm", "global_asm", "naked_asm", "no_mangle", "export_name", "link_section"];

const ATTRIBUTE_KINDS: &[&str] = &["no_mangle", "export_name", "link_section"];

const MACRO_KINDS: &[&str] = &["asm", "global_asm", "naked_asm"];

const INCLUDES: &[&str] = &["include", "include_str", "include_bytes"];

const EMBEDS: &[&str] = &["include_str", "include_bytes"];

/// One site: the file (relative to the package root, `/`-separated), its
/// 1-based line, and its kind (one of [`KINDS`]).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Site {
    pub file: String,
    pub line: usize,
    pub kind: &'static str,
}

/// The sites of one file, what in it is refused (`file:line: why`), the
/// files it embeds byte for byte (`include_str!`, `include_bytes!`), and the
/// files it includes as source (`include!`).
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Scan {
    pub sites: Vec<Site>,
    pub refused: Vec<String>,
    pub embedded: Vec<String>,
    pub included: Vec<String>,
}

#[derive(Debug, PartialEq)]
enum Tok {
    Ident(String),
    Punct(char),
    Str(String),
    Other,
}

#[derive(Debug)]
struct Token {
    tok: Tok,
    line: usize,
}

struct Lexer<'a> {
    chars: &'a [char],
    i: usize,
    line: usize,
}

impl Lexer<'_> {
    fn peek(&self, k: usize) -> Option<char> {
        self.chars.get(self.i + k).copied()
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.chars.get(self.i).copied()?;
        self.i += 1;
        if c == '\n' {
            self.line += 1;
        }
        Some(c)
    }

    fn line_comment(&mut self) {
        while let Some(c) = self.peek(0) {
            if c == '\n' {
                return;
            }
            self.i += 1;
        }
    }

    fn block_comment(&mut self) -> Result<(), String> {
        let start = self.line;
        self.i += 2;
        let mut depth = 1;
        while depth > 0 {
            match (self.peek(0), self.peek(1)) {
                (Some('/'), Some('*')) => {
                    self.i += 2;
                    depth += 1;
                }
                (Some('*'), Some('/')) => {
                    self.i += 2;
                    depth -= 1;
                }
                (Some(_), _) => {
                    self.bump();
                }
                (None, _) => return Err(format!("{start}: a block comment is not closed")),
            }
        }
        Ok(())
    }

    fn quoted(&mut self) -> Result<String, String> {
        let start = self.line;
        self.i += 1;
        let mut value = String::new();
        loop {
            match self.bump() {
                Some('"') => return Ok(value),
                Some('\\') => match self.bump() {
                    Some('n') => value.push('\n'),
                    Some('t') => value.push('\t'),
                    Some(c) => value.push(c),
                    None => return Err(format!("{start}: a string is not closed")),
                },
                Some(c) => value.push(c),
                None => return Err(format!("{start}: a string is not closed")),
            }
        }
    }

    fn raw(&mut self) -> Result<String, String> {
        let start = self.line;
        let mut hashes = 0;
        while self.peek(0) == Some('#') {
            hashes += 1;
            self.i += 1;
        }
        if self.peek(0) != Some('"') {
            return Err(format!("{start}: a raw string has no opening quote"));
        }
        self.i += 1;
        let mut value = String::new();
        loop {
            match self.bump() {
                Some('"') if (0..hashes).all(|k| self.peek(k) == Some('#')) => {
                    self.i += hashes;
                    return Ok(value);
                }
                Some(c) => value.push(c),
                None => return Err(format!("{start}: a raw string is not closed")),
            }
        }
    }

    fn quote(&mut self) -> Result<(), String> {
        let start = self.line;
        self.i += 1;
        if self.peek(0) == Some('\\') {
            self.i += 1;
            self.bump();
            while let Some(c) = self.bump() {
                if c == '\'' {
                    return Ok(());
                }
                if c == '\n' {
                    break;
                }
            }
            return Err(format!("{start}: a char literal is not closed"));
        }
        if self.peek(1) == Some('\'') {
            self.bump();
            self.i += 1;
            return Ok(());
        }
        while self.peek(0).is_some_and(is_ident_char) {
            self.i += 1;
        }
        Ok(())
    }

    fn word(&mut self) -> String {
        let mut w = String::new();
        while let Some(c) = self.peek(0).filter(|c| is_ident_char(*c)) {
            w.push(c);
            self.i += 1;
        }
        w
    }
}

fn is_ident_start(c: char) -> bool {
    c == '_' || c.is_alphabetic()
}

fn is_ident_char(c: char) -> bool {
    c == '_' || c.is_alphanumeric()
}

fn tokens(src: &str) -> Result<Vec<Token>, String> {
    let chars: Vec<char> = src.chars().collect();
    let mut lx = Lexer { chars: &chars, i: 0, line: 1 };
    let mut out = Vec::new();
    while let Some(c) = lx.peek(0) {
        let line = lx.line;
        let tok = match c {
            c if c.is_whitespace() => {
                lx.bump();
                continue;
            }
            '/' if lx.peek(1) == Some('/') => {
                lx.line_comment();
                continue;
            }
            '/' if lx.peek(1) == Some('*') => {
                lx.block_comment()?;
                continue;
            }
            '"' => Tok::Str(lx.quoted()?),
            '\'' => {
                lx.quote()?;
                Tok::Other
            }
            c if is_ident_start(c) => {
                let w = lx.word();
                let next = lx.peek(0);
                match (w.as_str(), next) {
                    ("r" | "br" | "cr", Some('"')) => Tok::Str(lx.raw()?),
                    ("r" | "br" | "cr", Some('#')) if matches!(lx.peek(1), Some('#' | '"')) => Tok::Str(lx.raw()?),
                    ("r", Some('#')) if lx.peek(1).is_some_and(is_ident_start) => {
                        lx.i += 1;
                        Tok::Ident(format!("r#{}", lx.word()))
                    }
                    ("b" | "c", Some('"')) => Tok::Str(lx.quoted()?),
                    ("b", Some('\'')) => {
                        lx.quote()?;
                        Tok::Other
                    }
                    _ => Tok::Ident(w),
                }
            }
            c if c.is_ascii_digit() => {
                lx.word();
                Tok::Other
            }
            c => {
                lx.bump();
                Tok::Punct(c)
            }
        };
        out.push(Token { tok, line });
    }
    Ok(out)
}

fn punct(tokens: &[Token], i: usize, c: char) -> bool {
    matches!(tokens.get(i).map(|t| &t.tok), Some(Tok::Punct(p)) if *p == c)
}

fn attribute_end(tokens: &[Token], open: usize) -> usize {
    let mut depth = 0;
    for (k, t) in tokens.iter().enumerate().skip(open) {
        match t.tok {
            Tok::Punct('[') => depth += 1,
            Tok::Punct(']') => {
                depth -= 1;
                if depth == 0 {
                    return k;
                }
            }
            _ => {}
        }
    }
    tokens.len()
}

fn unraw(w: &str) -> &str {
    w.strip_prefix("r#").unwrap_or(w)
}

fn is_macro(w: &str) -> bool {
    MACRO_KINDS.contains(&w) || INCLUDES.contains(&w)
}

fn is_named(w: &str) -> bool {
    is_macro(w) || ATTRIBUTE_KINDS.contains(&w)
}

fn joined(file: &str, path: &str) -> Option<String> {
    if path.starts_with('/') || path.contains('\\') || path.contains(':') {
        return None;
    }
    let mut parts: Vec<&str> = file.split('/').collect();
    parts.pop();
    for seg in path.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            s => parts.push(s),
        }
    }
    Some(parts.join("/"))
}

/// The sites and refusals of the Rust source `src`, read from `file` (a
/// package-root path under `native/`).
pub fn scan(file: &str, src: &str) -> Scan {
    scan_within(file, src, &|reached| reached.starts_with("native/"), "native/")
}

/// [`scan`] for a file whose includes may reach only the files `bound`
/// admits, which a refusal calls `named`.
pub fn scan_within(file: &str, src: &str, bound: &dyn Fn(&str) -> bool, named: &str) -> Scan {
    let mut out = Scan::default();
    let tokens = match tokens(src) {
        Ok(t) => t,
        Err(why) => {
            out.refused.push(format!("{file}:{why}, so its sites cannot be read"));
            return out;
        }
    };
    let site = |line: usize, kind: &'static str| Site { file: file.to_string(), line, kind };
    let (mut in_use, mut attribute_until) = (false, 0);
    for (i, t) in tokens.iter().enumerate() {
        match &t.tok {
            Tok::Ident(w) if w == "unsafe" => out.sites.push(site(t.line, "unsafe")),
            Tok::Ident(w) if w == "extern" => {
                let at = if matches!(tokens.get(i + 1).map(|t| &t.tok), Some(Tok::Str(_))) { i + 2 } else { i + 1 };
                if punct(&tokens, at, '{') {
                    out.sites.push(site(t.line, "extern"));
                }
            }
            Tok::Ident(w) if w == "use" => in_use = true,
            Tok::Punct(';') => in_use = false,
            Tok::Ident(w) if punct(&tokens, i + 1, '!') && !punct(&tokens, i + 2, '=') && is_macro(unraw(w)) => {
                let w = unraw(w);
                if let Some(kind) = MACRO_KINDS.iter().find(|k| **k == w) {
                    out.sites.push(site(t.line, kind));
                    continue;
                }
                let literal = match tokens.get(i + 3).map(|t| &t.tok) {
                    Some(Tok::Str(p)) if matches!(tokens.get(i + 2).map(|t| &t.tok), Some(Tok::Punct('(' | '[' | '{'))) => Some(p),
                    _ => None,
                };
                match literal.map(|p| (p, joined(file, p))) {
                    Some((_, Some(reached))) if bound(&reached) => {
                        if EMBEDS.contains(&w) {
                            out.embedded.push(reached);
                        } else {
                            out.included.push(reached);
                        }
                    }
                    Some((p, _)) => out.refused.push(format!(
                        "{file}:{}: `{w}!(\"{p}\")` names a file outside {named}, which the review does not cover",
                        t.line
                    )),
                    None => out.refused.push(format!(
                        "{file}:{}: `{w}!` names its file by something other than a string literal, so what it includes cannot be bound to the review",
                        t.line
                    )),
                }
            }
            Tok::Ident(w) if is_named(unraw(w)) => {
                let w = unraw(w);
                let direct = (i < attribute_until && ATTRIBUTE_KINDS.contains(&w))
                    || punct(&tokens, i.wrapping_sub(1), '.')
                    || (in_use && !matches!(tokens.get(i + 1).map(|t| &t.tok), Some(Tok::Ident(a)) if a == "as"));
                if !direct {
                    out.refused.push(format!(
                        "{file}:{}: `{w}` is named here other than {}, so what it does cannot be bound to the review; call it by its own name, and rename anything else so called",
                        t.line,
                        if ATTRIBUTE_KINDS.contains(&w) { format!("as the attribute `#[{w}]`") } else { format!("as a direct call `{w}!(..)`") }
                    ));
                }
            }
            Tok::Punct('#') => {
                let open = if punct(&tokens, i + 1, '!') { i + 2 } else { i + 1 };
                if !punct(&tokens, open, '[') {
                    continue;
                }
                let end = attribute_end(&tokens, open);
                attribute_until = attribute_until.max(end);
                for (k, tk) in tokens.iter().enumerate().take(end).skip(open) {
                    let Tok::Ident(name) = &tk.tok else { continue };
                    let name = unraw(name);
                    if let Some(kind) = ATTRIBUTE_KINDS.iter().find(|a| **a == name) {
                        out.sites.push(site(tk.line, kind));
                    } else if name == "path" && punct(&tokens, k + 1, '=') {
                        out.refused.push(format!(
                            "{file}:{}: `#[path]` takes a module's file from anywhere, which the review cannot follow; name the module's file after it under native/",
                            tk.line
                        ));
                    }
                }
            }
            _ => {}
        }
    }
    out.sites.sort();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(src: &str) -> Vec<(usize, &'static str)> {
        let s = scan("native/x.rs", src);
        assert!(s.refused.is_empty(), "{:?}", s.refused);
        s.sites.into_iter().map(|s| (s.line, s.kind)).collect()
    }

    #[test]
    fn every_kind_of_site_is_counted_on_its_line() {
        let src = "fn a() { unsafe { x() } }\n\
                   unsafe extern \"C\" {\n fn f();\n}\n\
                   extern {\n}\n\
                   #[unsafe(no_mangle)]\n\
                   pub extern \"C\" fn g() {}\n\
                   #[export_name = \"h\"]\n\
                   #[cfg_attr(unix, link_section = \".x\")]\n\
                   fn h() { core::arch::asm!(\"nop\"); }\n\
                   global_asm!(\"\");\n";
        assert_eq!(
            kinds(src),
            vec![
                (1, "unsafe"),
                (2, "extern"),
                (2, "unsafe"),
                (5, "extern"),
                (7, "no_mangle"),
                (7, "unsafe"),
                (9, "export_name"),
                (10, "link_section"),
                (11, "asm"),
                (12, "global_asm"),
            ]
        );
    }

    #[test]
    fn the_word_in_a_comment_or_a_literal_is_not_a_site() {
        let src = "// unsafe\n/* unsafe /* nested unsafe */ still unsafe */\n\
                   const A: &str = \"unsafe { }\";\nconst B: &str = r#\"unsafe \"quoted\" asm!()\"#;\n\
                   const C: &[u8] = b\"unsafe\";\nconst D: char = '\"';\nconst E: u8 = b'\"';\nconst G: [char; 2] = ['\\'', '\\\\'];\n\
                   fn r#unsafe<'a>(x: &'a str) -> &'a str { x }\nconst F: &str = \"\\\" unsafe\";\n\
                   /// unsafe in a doc comment\nfn g(x: S) { let _ = x.asm != x.no_mangle(); }\n\
                   use core::arch::{asm, global_asm};\nuse std::include;\n\
                   extern crate core;\nfn f(g: extern \"C\" fn()) {}\n";
        assert_eq!(kinds(src), vec![]);
    }

    #[test]
    fn a_site_after_a_multi_line_literal_keeps_its_line() {
        let src = "const A: &str = \"one\ntwo\";\nconst B: &str = r\"x\ny\";\n/* a\nb */ unsafe fn f() {}\n";
        assert_eq!(kinds(src), vec![(6, "unsafe")]);
    }

    #[test]
    fn a_path_attribute_and_an_include_from_outside_native_are_refused() {
        let s = scan("native/sub/x.rs", "#[path = \"../../src/y.rs\"]\nmod y;\n");
        assert_eq!(s.refused.len(), 1, "{:?}", s.refused);
        assert!(s.refused[0].starts_with("native/sub/x.rs:1: `#[path]`"), "{:?}", s.refused);
        let s = scan("native/sub/x.rs", "#[cfg_attr(unix, path = \"y.rs\")]\nmod y;\n");
        assert_eq!(s.refused.len(), 1, "{:?}", s.refused);
        for (src, ok) in [
            ("include!(\"y.rs\");", true),
            ("include_str!(\"../z.txt\");", true),
            ("include_bytes!(\"../../build.rs\");", false),
            ("include!(\"/etc/passwd\");", false),
            ("include!(concat!(env!(\"OUT_DIR\"), \"/x.rs\"));", false),
            ("include_str!(\"../../../x\");", false),
        ] {
            let s = scan("native/sub/x.rs", src);
            assert_eq!(s.refused.is_empty(), ok, "{src}: {:?}", s.refused);
        }
    }

    #[test]
    fn a_file_embedded_byte_for_byte_is_named_apart_from_an_included_source() {
        let s = scan("native/sub/x.rs", "include!(\"y.inc\");\ninclude_str!(\"../z.rs\");\ninclude_bytes!(\"w.bin\");\n");
        assert_eq!(s.embedded, vec!["native/z.rs".to_string(), "native/sub/w.bin".to_string()]);
        assert_eq!(s.included, vec!["native/sub/y.inc".to_string()]);
    }

    #[test]
    fn a_reviewed_macro_or_attribute_named_another_way_is_refused() {
        for src in [
            "use std::include as s;\ns!(\"../../src/y.rs\");",
            "use core::arch::{global_asm as g};",
            "pub use std::include_str as include_str;",
            "macro_rules! m { ($i:ident) => { $i!(\"../../src/y.rs\"); }; }\nm!(include);",
            "m!(core::arch::global_asm);",
            "macro_rules! m { ($a:meta) => { #[$a] pub extern \"C\" fn f() {} }; }\nm!(no_mangle);",
            "m!(export_name = \"f\");",
            "fn no_mangle() {}",
            "let asm = 1;",
        ] {
            let s = scan("native/sub/x.rs", src);
            assert_eq!(s.refused.len(), 1, "{src}: {:?}", s.refused);
            assert!(s.refused[0].contains("is named here other than"), "{src}: {:?}", s.refused);
        }
    }

    #[test]
    fn a_raw_identifier_calls_the_macro_it_names() {
        let s = scan("native/sub/x.rs", "r#include!(\"../../src/y.rs\");\nr#global_asm!(\"\");\n#[r#no_mangle]\nfn f() {}\n");
        assert_eq!(s.refused.len(), 1, "{:?}", s.refused);
        assert!(s.refused[0].contains("`include!(\"../../src/y.rs\")` names a file outside native/"), "{:?}", s.refused);
        assert_eq!(s.sites.iter().map(|s| (s.line, s.kind)).collect::<Vec<_>>(), vec![(2, "global_asm"), (3, "no_mangle")]);
    }

    #[test]
    fn an_unclosed_literal_is_refused_not_skipped() {
        let s = scan("native/x.rs", "fn f() {}\nconst A: &str = \"unsafe {\n");
        assert!(s.sites.is_empty());
        assert_eq!(s.refused, vec!["native/x.rs:2: a string is not closed, so its sites cannot be read".to_string()]);
    }
}
