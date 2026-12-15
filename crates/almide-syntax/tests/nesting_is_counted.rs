use almide_syntax::lexer::{Lexer, TokenType, keyword_spellings};
use almide_syntax::parser::Parser;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

const STACK: usize = 256 << 20;
const LINKS: usize = 64;

fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn files_with(dir: &Path, extension: &str, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .map(|entry| entry.unwrap().path())
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            files_with(&path, extension, out);
        } else if path.extension().is_some_and(|e| e == extension) {
            out.push(path);
        }
    }
}

fn read_all(dir: &Path, extension: &str) -> Vec<String> {
    let mut files = Vec::new();
    files_with(dir, extension, &mut files);
    files.iter().map(|f| std::fs::read_to_string(f).unwrap_or_else(|e| panic!("{}: {e}", f.display()))).collect()
}

fn is_ident(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

fn code_only(src: &str) -> String {
    let c: Vec<char> = src.chars().collect();
    let mut out = String::with_capacity(c.len());
    let mut i = 0;
    while i < c.len() {
        let next = c.get(i + 1).copied();
        if c[i] == '/' && next == Some('/') {
            while i < c.len() && c[i] != '\n' {
                i += 1;
            }
        } else if c[i] == '/' && next == Some('*') {
            i += 2;
            while i < c.len() && !(c[i] == '*' && c.get(i + 1) == Some(&'/')) {
                i += 1;
            }
            i += 2;
        } else if c[i] == '"' {
            i += 1;
            while i < c.len() && c[i] != '"' {
                i += if c[i] == '\\' { 2 } else { 1 };
            }
            i += 1;
            out.push_str("\"\"");
        } else if c[i] == '\'' {
            let close = if next == Some('\\') {
                c.iter().skip(i + 3).position(|&x| x == '\'').map(|p| i + 3 + p)
            } else if c.get(i + 2) == Some(&'\'') {
                Some(i + 2)
            } else {
                None
            };
            match close {
                Some(end) => {
                    out.push_str("' '");
                    i = end + 1;
                }
                None => {
                    out.push('\'');
                    i += 1;
                }
            }
        } else {
            out.push(c[i]);
            i += 1;
        }
    }
    match out.find("#[cfg(test)]") {
        Some(at) => out[..at].to_string(),
        None => out,
    }
}

fn functions(code: &str) -> Vec<(String, String)> {
    let c: Vec<char> = code.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i + 2 < c.len() {
        let at_fn = c[i] == 'f' && c[i + 1] == 'n' && c[i + 2].is_whitespace() && (i == 0 || !is_ident(c[i - 1]));
        if !at_fn {
            i += 1;
            continue;
        }
        let mut j = i + 2;
        while j < c.len() && c[j].is_whitespace() {
            j += 1;
        }
        let start = j;
        while j < c.len() && is_ident(c[j]) {
            j += 1;
        }
        let name: String = c[start..j].iter().collect();
        let mut round = 0i32;
        while j < c.len() && !(round == 0 && (c[j] == '{' || c[j] == ';')) {
            match c[j] {
                '(' | '[' => round += 1,
                ')' | ']' => round -= 1,
                _ => {}
            }
            j += 1;
        }
        if name.is_empty() || j >= c.len() || c[j] == ';' {
            i = j.max(i + 1);
            continue;
        }
        let open = j;
        let mut curly = 0i32;
        while j < c.len() {
            match c[j] {
                '{' => curly += 1,
                '}' => curly -= 1,
                _ => {}
            }
            j += 1;
            if curly == 0 {
                break;
            }
        }
        out.push((name, c[open..j].iter().collect()));
        i = open + 1;
    }
    out
}

fn word_before(c: &[char], end: usize) -> String {
    let mut start = end;
    while start > 0 && is_ident(c[start - 1]) {
        start -= 1;
    }
    c[start..end].iter().collect()
}

fn calls(body: &str, names: &BTreeSet<String>) -> BTreeSet<String> {
    let c: Vec<char> = body.chars().collect();
    let mut out = BTreeSet::new();
    let mut i = 0;
    while i < c.len() {
        if !is_ident(c[i]) {
            i += 1;
            continue;
        }
        let start = i;
        while i < c.len() && is_ident(c[i]) {
            i += 1;
        }
        let word: String = c[start..i].iter().collect();
        let mut after = i;
        while after < c.len() && c[after].is_whitespace() {
            after += 1;
        }
        if c.get(after) != Some(&'(') || !names.contains(&word) {
            continue;
        }
        let mut before = start;
        while before > 0 && c[before - 1].is_whitespace() {
            before -= 1;
        }
        let ours = if before > 0 && c[before - 1] == '.' {
            let mut dot = before - 1;
            while dot > 0 && c[dot - 1].is_whitespace() {
                dot -= 1;
            }
            matches!(word_before(&c, dot).as_str(), "self" | "p" | "parser" | "sub_parser")
        } else if before > 1 && c[before - 1] == ':' && c[before - 2] == ':' {
            matches!(word_before(&c, before - 2).as_str(), "Self" | "Parser" | "super")
        } else {
            true
        };
        if ours {
            out.insert(word);
        }
    }
    out
}

fn find_cycle<'a>(
    node: &'a str,
    edges: &'a BTreeMap<String, BTreeSet<String>>,
    done: &mut BTreeSet<&'a str>,
    path: &mut Vec<&'a str>,
) -> Option<Vec<String>> {
    if let Some(at) = path.iter().position(|p| *p == node) {
        return Some(path[at..].iter().map(|s| s.to_string()).collect());
    }
    if done.contains(node) {
        return None;
    }
    path.push(node);
    for next in edges.get(node).into_iter().flatten() {
        if let Some(cycle) = find_cycle(next.as_str(), edges, done, path) {
            return Some(cycle);
        }
    }
    path.pop();
    done.insert(node);
    None
}

fn uncounted_cycle(sources: &[String]) -> Option<Vec<String>> {
    let mut bodies: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for src in sources {
        for (name, body) in functions(&code_only(src)) {
            bodies.entry(name).or_default().push(body);
        }
    }
    let names: BTreeSet<String> = bodies.keys().cloned().collect();
    let mut edges: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (name, defs) in &bodies {
        if defs.iter().any(|body| body.contains("enter_depth(") || body.contains("nested(")) {
            continue;
        }
        edges.insert(name.clone(), defs.iter().flat_map(|body| calls(body, &names)).collect());
    }
    let mut done = BTreeSet::new();
    let mut path = Vec::new();
    edges.keys().find_map(|start| find_cycle(start.as_str(), &edges, &mut done, &mut path))
}

#[test]
fn every_parser_recursion_draws_on_the_nesting_budget() {
    let sources = read_all(&crate_dir().join("src/parser"), "rs");
    assert!(sources.len() > 10, "found {} parser sources", sources.len());
    let parsers = sources.iter().flat_map(|s| functions(&code_only(s))).filter(|(name, _)| name.starts_with("parse_")).count();
    assert!(parsers > 100, "read {parsers} parse_* functions out of the parser sources");
    if let Some(cycle) = uncounted_cycle(&sources) {
        panic!(
            "these parser functions call each other in a cycle and none of them counts a nesting level, \
             so a long enough input overflows the stack before the `nesting` budget can refuse it: {cycle:?}\n\
             make the recursive call through `self.nested(|p| p.the_call())`"
        );
    }

    let uncounted = "impl Parser { fn parse_a(&mut self) -> R { self.parse_b() } \
                     fn parse_b(&mut self) -> R { if self.more() { self.parse_a() } else { last() } } }";
    assert_eq!(
        uncounted_cycle(&[uncounted.to_string()]),
        Some(vec!["parse_a".to_string(), "parse_b".to_string()]),
        "control: a recursion that counts nothing was not reported"
    );
    let counted = uncounted.replace("self.parse_a()", "self.nested(|p| p.parse_a())");
    assert_eq!(uncounted_cycle(&[counted]), None, "control: a recursion that counts was reported");
}

fn one_token(text: &str) -> bool {
    let count = Lexer::tokenize(text)
        .iter()
        .filter(|t| !matches!(t.token_type, TokenType::Newline | TokenType::EOF | TokenType::Comment))
        .count();
    count == 1
}

fn string_literals(src: &str) -> Vec<String> {
    let c: Vec<char> = src.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < c.len() {
        if c[i] != '"' {
            i += 1;
            continue;
        }
        i += 1;
        let mut text = String::new();
        let mut closed = false;
        while i < c.len() && c[i] != '\n' {
            if c[i] == '"' {
                closed = true;
                i += 1;
                break;
            }
            if c[i] == '\\' && matches!(c.get(i + 1), Some('"') | Some('\\')) {
                i += 1;
            }
            text.push(c[i]);
            i += 1;
        }
        if closed && !text.is_empty() && text.chars().count() <= 16 {
            out.push(text);
        }
    }
    out
}

fn vocabulary() -> BTreeSet<String> {
    let mut words: BTreeSet<String> = ["x", "T", "1", "1.5", "\"s\"", "_"].iter().map(|w| w.to_string()).collect();
    words.extend(keyword_spellings().map(str::to_string));
    for src in read_all(&crate_dir().join("src"), "rs") {
        words.extend(string_literals(&src).into_iter().filter(|text| one_token(text)));
    }
    let stdlib = crate_dir().join("../../stdlib");
    for src in read_all(&stdlib, "almd") {
        for token in Lexer::tokenize(&src) {
            let spelled = !matches!(
                token.token_type,
                TokenType::Ident
                    | TokenType::TypeName
                    | TokenType::Int
                    | TokenType::Float
                    | TokenType::String
                    | TokenType::InterpolatedString
                    | TokenType::Comment
                    | TokenType::Newline
                    | TokenType::EOF
            );
            if spelled && !words.contains(&token.value) && one_token(&token.value) {
                words.insert(token.value);
            }
        }
    }
    words
}

const FRAMES: &[(&str, &str, &str, &str)] = &[
    ("expression", "fn f() -> Int = ", "\n", "x"),
    ("statement", "fn f() -> Int = {\n  ", "\n  1\n}\n", "x"),
    ("argument", "fn f() -> Int = g(", ")\n", "x"),
    ("hole", "fn f() -> String = \"${", "}\"\n", "x"),
    ("type", "fn f(a: ", ") -> Int = 1\n", "T"),
    ("pattern", "fn f(a: Int) -> Int = match a {\n  ", " => 1,\n  _ => 0,\n}\n", "x"),
    ("binding", "fn f() -> Int = {\n  let ", " = 1\n  1\n}\n", "x"),
    ("declaration", "", "\n", "x"),
];

const PAIRS: &[(&str, &str)] = &[("(", ")"), ("[", "]"), ("{", "}"), ("\"${", "}\"")];

fn runs(token: &str, atom: &str, links: usize) -> Vec<(&'static str, String)> {
    vec![
        ("before", format!("{}{atom}", format!("{token} ").repeat(links))),
        ("before-tight", format!("{}{atom}", token.repeat(links))),
        ("between", format!("{atom}{}", format!(" {token} {atom}").repeat(links))),
        ("between-tight", format!("{atom}{}", format!("{token}{atom}").repeat(links))),
        ("between-lines", format!("{atom}{}", format!("\n    {token} {atom}").repeat(links))),
        ("after", format!("{atom}{}", format!(" {token}").repeat(links))),
        ("after-tight", format!("{atom}{}", token.repeat(links))),
    ]
}

fn pair_runs(open: &str, close: &str, atom: &str, links: usize) -> Vec<(&'static str, String)> {
    vec![
        ("around", format!("{}{atom}{}", open.repeat(links), close.repeat(links))),
        ("after-empty", format!("{atom}{}", format!("{open}{close}").repeat(links))),
        ("after-full", format!("{atom}{}", format!("{open}{atom}{close}").repeat(links))),
        ("before-empty", format!("{}{atom}", format!("{open}{close}").repeat(links))),
        ("method", format!("{atom}{}", format!(".{atom}{open}{close}").repeat(links))),
    ]
}

fn tree_height(value: &serde_json::Value) -> usize {
    let mut deepest = 0;
    let mut stack = vec![(value, 0usize)];
    while let Some((node, above)) = stack.pop() {
        match node {
            serde_json::Value::Object(map) => {
                let here = above + usize::from(map.contains_key("kind"));
                deepest = deepest.max(here);
                stack.extend(map.values().map(|v| (v, here)));
            }
            serde_json::Value::Array(items) => stack.extend(items.iter().map(|v| (v, above))),
            _ => {}
        }
    }
    deepest
}

struct Measured {
    height: usize,
    counted: usize,
}

impl Measured {
    fn uncounted(&self) -> bool {
        self.height > self.counted * 4 + 8
    }
}

fn measure(source: &str) -> Option<Measured> {
    let mut parser = Parser::new(Lexer::tokenize(source));
    let program = parser.parse().ok()?;
    let value = serde_json::to_value(&program).ok()?;
    Some(Measured { height: tree_height(&value), counted: parser.nesting_reached() })
}

fn judge(label: String, source: &str, over: &mut Vec<String>) {
    match std::panic::catch_unwind(|| measure(source)) {
        Ok(Some(m)) if m.uncounted() => over.push(format!("{label}: a tree {} deep, counted as {} levels", m.height, m.counted)),
        Ok(_) => {}
        Err(_) => over.push(format!("{label}: the parser panicked")),
    }
}

fn on_a_deep_stack<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> std::thread::JoinHandle<T> {
    std::thread::Builder::new().stack_size(STACK).spawn(work).expect("spawn")
}

#[test]
fn a_repeated_token_never_builds_a_tree_the_parser_did_not_count() {
    assert!(Measured { height: LINKS, counted: 3 }.uncounted(), "control: a {LINKS}-deep tree counted as 3 levels must be reported");
    let run = format!("fn f() -> Int = 1{}\n", " + 1".repeat(LINKS));
    let counted_run = on_a_deep_stack(move || measure(&run)).join().expect("control").expect("the control run parses");
    assert!(
        counted_run.height >= LINKS && counted_run.counted >= LINKS && !counted_run.uncounted(),
        "control: a run of {LINKS} operators must parse into a tree at least that deep and be counted as such, \
         measured a tree {} deep counted as {} levels",
        counted_run.height,
        counted_run.counted
    );

    let words: Vec<String> = vocabulary().into_iter().collect();
    for must in ["+", ".", "(", "!", "?", "|>", "not", "and", "effect", "elif", "@", "??", "^", "-"] {
        assert!(words.iter().any(|w| w == must), "the vocabulary lost `{must}`: {} words", words.len());
    }

    let workers = std::thread::available_parallelism().map_or(2, |n| n.get()).min(8);
    let mut handles = Vec::new();
    for worker in 0..workers {
        let share: Vec<String> = words.iter().skip(worker).step_by(workers).cloned().collect();
        handles.push(on_a_deep_stack(move || {
            let mut over = Vec::new();
            for token in &share {
                for &(frame, before, after, atom) in FRAMES {
                    for (form, run) in runs(token, atom, LINKS) {
                        judge(format!("`{token}` {form} in {frame}"), &format!("{before}{run}{after}"), &mut over);
                    }
                }
            }
            over
        }));
    }
    handles.push(on_a_deep_stack(move || {
        let mut over = Vec::new();
        for &(open, close) in PAIRS {
            for &(frame, before, after, atom) in FRAMES {
                for (form, run) in pair_runs(open, close, atom, LINKS) {
                    judge(format!("`{open}{close}` {form} in {frame}"), &format!("{before}{run}{after}"), &mut over);
                }
            }
        }
        over
    }));
    let over: Vec<String> = handles.into_iter().flat_map(|h| h.join().expect("a worker died")).collect();
    assert!(
        over.is_empty(),
        "{} inputs that repeat one token {LINKS} times parsed into a tree deeper than the levels the parser counted \
         (so the `nesting` budget cannot bound it), or made the parser panic. First ones:\n{}",
        over.len(),
        over.iter().take(20).cloned().collect::<Vec<_>>().join("\n")
    );
}
