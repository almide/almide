use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const LEGACY_DEBT: &[&str] = &[
];

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn governed_files(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let pass_dir = root.join("crates/almide-codegen/src");
    if let Ok(entries) = std::fs::read_dir(&pass_dir) {
        for e in entries.flatten() {
            let p = e.path();
            if let Some(name) = p.file_name().and_then(|n| n.to_str())
                && name.starts_with("pass_") && name.ends_with(".rs") {
                    out.push(p);
                }
        }
    }
    for f in ["fold.rs", "visit.rs", "visit_mut.rs", "substitute.rs", "free_vars.rs"] {
        out.push(root.join("crates/almide-ir/src").join(f));
    }
    out.sort();
    out
}

fn blank_comments_and_strings(src: &str) -> String {
    let b = src.as_bytes();
    let mut out = vec![b' '; b.len()];
    for (i, &c) in b.iter().enumerate() {
        if c == b'\n' { out[i] = b'\n'; }
    }
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c == b'/' && i + 1 < b.len() && b[i + 1] == b'/' {
            while i < b.len() && b[i] != b'\n' { i += 1; }
        } else if c == b'/' && i + 1 < b.len() && b[i + 1] == b'*' {
            i += 2;
            while i + 1 < b.len() && !(b[i] == b'*' && b[i + 1] == b'/') { i += 1; }
            i += 2;
        } else if c == b'"' {
            i += 1;
            while i < b.len() && b[i] != b'"' {
                if b[i] == b'\\' { i += 1; }
                i += 1;
            }
            i += 1;
        } else if c == b'\'' {
            if i + 2 < b.len() && b[i + 1] != b'\\' && b[i + 2] == b'\'' {
                i += 3;
            } else if i + 3 < b.len() && b[i + 1] == b'\\' {
                i += 4;
            } else {
                out[i] = c;
                i += 1;
            }
        } else {
            out[i] = c;
            i += 1;
        }
    }
    String::from_utf8(out).unwrap()
}

#[derive(Debug)]
struct Violation {
    line: usize,
    arm: String,
}

fn find_violations(src: &str) -> Vec<Violation> {
    let b = src.as_bytes();
    let mut violations = Vec::new();

    let mut search = 0;
    while let Some(rel) = src[search..].find("match") {
        let m = search + rel;
        search = m + 5;
        let before_ok = m == 0 || !is_ident_byte(b[m - 1]);
        let after_ok = m + 5 >= b.len() || !is_ident_byte(b[m + 5]);
        if !(before_ok && after_ok) { continue; }

        let mut j = m + 5;
        let mut depth_paren = 0i32;
        let body_open;
        loop {
            if j >= b.len() { body_open = None; break; }
            match b[j] {
                b'(' | b'[' => depth_paren += 1,
                b')' | b']' => depth_paren -= 1,
                b'{' if depth_paren == 0 => { body_open = Some(j); break; }
                _ => {}
            }
            j += 1;
        }
        let Some(open) = body_open else { continue };
        let scrutinee = &src[m + 5..open];
        if !scrutinee.contains(".kind") { continue; }

        let mut depth = 0i32;
        let mut k = open;
        let mut body_close = None;
        while k < b.len() {
            match b[k] {
                b'{' => depth += 1,
                b'}' => { depth -= 1; if depth == 0 { body_close = Some(k); break; } }
                _ => {}
            }
            k += 1;
        }
        let Some(close) = body_close else { continue };

        let body = &src[open..=close];
        let enclosing = enclosing_fn(src, b, open);
        let recurses = has_descent_primitive(body)
            || enclosing.as_ref().is_some_and(|(name, _)| body.contains(&format!("{}(", name)));
        if !recurses {
            continue;
        }

        let defers = match (scrutinee_var(scrutinee), enclosing.as_ref()) {
            (Some(v), Some((_, fn_close))) => {
                let tail = &src[close.min(*fn_close)..*fn_close];
                tail.contains(&format!("{v}.map_children(")) || tail.contains(&format!("{v}.map_exprs("))
            }
            _ => false,
        };

        scan_arms(src, b, open, close, defers, &mut violations);
    }

    violations
}

fn has_descent_primitive(body: &str) -> bool {
    body.contains("walk_expr") || body.contains("walk_stmt")
        || body.contains("map_children") || body.contains("map_exprs")
        || body.contains(".visit_expr") || body.contains(".visit_stmt")
        || body.contains("_expr(") || body.contains("_stmt(")
}

fn enclosing_fn(src: &str, b: &[u8], pos: usize) -> Option<(String, usize)> {
    let mut best: Option<(usize, usize, String)> = None;
    let mut search = 0;
    while let Some(rel) = src[search..].find("fn ") {
        let f = search + rel;
        search = f + 3;
        if f != 0 && is_ident_byte(b[f - 1]) { continue; }
        let mut n = f + 3;
        while n < b.len() && b[n] == b' ' { n += 1; }
        let name_start = n;
        while n < b.len() && is_ident_byte(b[n]) { n += 1; }
        let name = src[name_start..n].to_string();
        let mut j = n;
        let mut paren = 0i32;
        let mut seen_params = false;
        let mut body_open = None;
        while j < b.len() {
            match b[j] {
                b'(' => { paren += 1; seen_params = true; }
                b')' => paren -= 1,
                b'{' if paren == 0 && seen_params => { body_open = Some(j); break; }
                b';' if paren == 0 => break,
                _ => {}
            }
            j += 1;
        }
        let Some(bo) = body_open else { continue };
        let mut depth = 0i32;
        let mut k = bo;
        let mut body_close = None;
        while k < b.len() {
            match b[k] {
                b'{' => depth += 1,
                b'}' => { depth -= 1; if depth == 0 { body_close = Some(k); break; } }
                _ => {}
            }
            k += 1;
        }
        let Some(bc) = body_close else { continue };
        if bo < pos && pos < bc && best.as_ref().is_none_or(|(s, e, _)| bo > *s || bc < *e) {
            best = Some((bo, bc, name));
        }
    }
    best.map(|(_, bc, name)| (name, bc))
}

fn scan_arms(src: &str, b: &[u8], open: usize, close: usize, defers: bool, out: &mut Vec<Violation>) {
    let mut depth = 0i32;
    let mut i = open;
    let mut arm_pat_start = open + 1;
    while i < close {
        match b[i] {
            b'{' | b'(' | b'[' => depth += 1,
            b'}' | b')' | b']' => depth -= 1,
            b'=' if depth == 1 && i + 1 < close && b[i + 1] == b'>' => {
                let pat = src[arm_pat_start..i].trim().to_string();
                let body_start = i + 2;
                let (body, next) = read_arm_body(b, src, body_start, close);
                if let Some(binder) = catchall_binder(&pat)
                    && let Some(reason) = silent_body(&body, binder.as_deref()) {
                        let deferral = reason == "empty" && defers;
                        if !deferral {
                            let line = src[..arm_pat_start].bytes().filter(|&c| c == b'\n').count() + 1;
                            out.push(Violation { line, arm: format!("{} => {}  [{}]", pat, body.trim(), reason) });
                        }
                    }
                i = next;
                arm_pat_start = next;
                continue;
            }
            _ => {}
        }
        i += 1;
        if depth == 1 && (b[i.saturating_sub(1)] == b',' ) {
            arm_pat_start = i;
        }
    }
}

fn read_arm_body(b: &[u8], src: &str, start: usize, close: usize) -> (String, usize) {
    let mut i = start;
    while i < close && (b[i] == b' ' || b[i] == b'\n' || b[i] == b'\t') { i += 1; }
    if i < close && b[i] == b'{' {
        let mut depth = 0i32;
        let bstart = i;
        while i < close {
            match b[i] {
                b'{' => depth += 1,
                b'}' => { depth -= 1; if depth == 0 { i += 1; break; } }
                _ => {}
            }
            i += 1;
        }
        let mut j = i;
        if j < close && b[j] == b',' { j += 1; }
        (src[bstart..i].to_string(), j)
    } else {
        let estart = i;
        let mut depth = 0i32;
        while i < close {
            match b[i] {
                b'{' | b'(' | b'[' => depth += 1,
                b'}' | b')' | b']' => depth -= 1,
                b',' if depth == 0 => break,
                _ => {}
            }
            i += 1;
        }
        let body = src[estart..i].to_string();
        if i < close && b[i] == b',' { i += 1; }
        (body, i)
    }
}

fn is_ident_byte(c: u8) -> bool {
    c == b'_' || c.is_ascii_alphanumeric()
}

fn scrutinee_var(scrutinee: &str) -> Option<String> {
    let head = scrutinee.trim().split(".kind").next()?;
    let ident: String = head.chars().rev()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
        .collect::<String>().chars().rev().collect();
    if ident.is_empty() { None } else { Some(ident) }
}

fn catchall_binder(pat: &str) -> Option<Option<String>> {
    let p = pat.trim();
    if p == "_" { return Some(None); }
    if !p.is_empty()
        && p.chars().next().is_some_and(|c| c.is_ascii_lowercase() || c == '_')
        && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        return Some(Some(p.to_string()));
    }
    None
}

fn silent_body(body: &str, binder: Option<&str>) -> Option<&'static str> {
    let t = body.trim().trim_end_matches(',').trim();
    if t == "{}" || t == "{ }" { return Some("empty"); }
    if let Some(name) = binder
        && t == name { return Some("returns-binding-unrecursed"); }
    if t.ends_with(".kind")
        && t.split(['.', ' ']).next().is_some_and(|h| !h.is_empty())
        && !t.contains('(')
    {
        return Some("returns-scrutinee-kind");
    }
    None
}

#[test]
fn no_silent_catchalls_in_ir_traversal() {
    let root = repo_root();
    let files = governed_files(&root);
    assert!(!files.is_empty(), "no governed files found under {}", root.display());

    let mut offenders: BTreeMap<String, Vec<Violation>> = BTreeMap::new();
    let mut seen_legacy_clean: Vec<String> = Vec::new();

    for path in &files {
        let rel = path
            .strip_prefix(&root)
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/");
        let src = std::fs::read_to_string(path).unwrap_or_default();
        let blanked = blank_comments_and_strings(&src);
        let v = find_violations(&blanked);
        let is_legacy = LEGACY_DEBT.contains(&rel.as_str());
        if !v.is_empty() && !is_legacy {
            offenders.insert(rel, v);
        } else if v.is_empty() && is_legacy {
            seen_legacy_clean.push(rel);
        }
    }

    let mut msg = String::new();
    if !offenders.is_empty() {
        msg.push_str(
            "\nSilent catch-all(s) found in IR-recursion match(es). A `_ => {}` / \
             `other => other` over `expr.kind` drops the children of un-handled node \
             kinds — the native↔WASM divergence class (DIV2).\n\
             Fix: delegate the default arm to the exhaustive primitive \
             (`walk_expr_mut(self, e)` / `e.map_children(..)`), or make it loud \
             (`unreachable!(..)` / `todo!()`), or list the variants explicitly.\n\
             See docs/roadmap/active/codegen-traversal-totality.md.\n\n",
        );
        for (file, vs) in &offenders {
            for v in vs {
                msg.push_str(&format!("  {}:{}  {}\n", file, v.line, v.arm));
            }
        }
    }
    if !seen_legacy_clean.is_empty() {
        msg.push_str(
            "\nThe following files are listed in LEGACY_DEBT but are now CLEAN — \
             remove them from the list so a regression is caught:\n",
        );
        for f in &seen_legacy_clean {
            msg.push_str(&format!("  {}\n", f));
        }
    }

    assert!(offenders.is_empty() && seen_legacy_clean.is_empty(), "{}", msg);
}
