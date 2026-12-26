pub(crate) fn iterator_loops(out: String) -> String {
    let mut lines: Vec<String> = out.lines().map(str::to_string).collect();
    let starts: Vec<usize> = (0..lines.len()).filter(|&i| lines[i].trim() == "loop {").collect();
    for &s in starts.iter().rev() {
        if let Some(new) = rewrite_at(&lines, s) {
            lines = new;
        }
    }
    let lines = crate::render_native_streams::streamed_sources(lines);
    let mut s = lines.join("\n");
    if out.ends_with('\n') {
        s.push('\n');
    }
    crate::render_native_fold_loops::fold_loops(s)
}

pub(crate) fn is_note(l: &str) -> bool {
    l.trim_start().starts_with("//")
}

pub(crate) fn indent_of(l: &str) -> usize {
    l.len() - l.trim_start().len()
}

pub(crate) fn is_var(s: &str) -> bool {
    s.len() > 1 && s.starts_with('v') && s[1..].bytes().all(|b| b.is_ascii_digit())
}

/// The lines of `region`, comments aside, that [`mentions`] each local, so a loop with many
/// candidates reads its text once.
pub(crate) fn var_lines(region: &[String]) -> std::collections::HashMap<String, Vec<usize>> {
    let mut out: std::collections::HashMap<String, Vec<usize>> = std::collections::HashMap::new();
    for (i, l) in region.iter().enumerate().filter(|(_, l)| !is_note(l)) {
        for word in l.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).filter(|w| is_var(w)) {
            match out.get_mut(word) {
                Some(at) if at.last() == Some(&i) => {}
                Some(at) => at.push(i),
                None => {
                    out.insert(word.to_string(), vec![i]);
                }
            }
        }
    }
    out
}

pub(crate) fn mentions(text: &str, v: &str) -> bool {
    let b = text.as_bytes();
    let mut from = 0;
    while let Some(k) = text[from..].find(v) {
        let at = from + k;
        let end = at + v.len();
        let before_ok = at == 0 || !(b[at - 1].is_ascii_alphanumeric() || b[at - 1] == b'_');
        let after_ok = end == b.len() || !(b[end].is_ascii_alphanumeric() || b[end] == b'_');
        if before_ok && after_ok {
            return true;
        }
        from = end;
    }
    false
}

pub(crate) fn let_parts(l: &str) -> Option<(&str, &str, &str)> {
    let t = l.trim();
    let t = t.strip_prefix("let mut ").or_else(|| t.strip_prefix("let "))?;
    let (v, rest) = t.split_once(": ")?;
    let (ty, rhs) = rest.split_once(" = ")?;
    let rhs = rhs.strip_suffix(';')?;
    is_var(v).then_some((v, ty, rhs))
}

pub(crate) fn assigned_var(l: &str) -> Option<&str> {
    let t = l.trim();
    let (v, _) = t.split_once(" = ")?;
    is_var(v).then_some(v)
}

fn counter_outside(lines: &[String], (s, e): (usize, usize), ind: usize, i: &str, one: &str) -> Option<usize> {
    let init = (0..s).rev().find(|&k| let_parts(&lines[k]).is_some_and(|(v, _, _)| v == i))?;
    if let_parts(&lines[init]) != Some((i, "i64", "0i64")) || indent_of(&lines[init]) != ind {
        return None;
    }
    let one_def = (0..s).rev().find(|&k| let_parts(&lines[k]).is_some_and(|(v, _, _)| v == one))?;
    if let_parts(&lines[one_def]).map(|p| p.2) != Some("1i64") {
        return None;
    }
    let between = &lines[init + 1..s];
    if between.iter().filter(|l| !is_note(l)).any(|l| assigned_var(l) == Some(i) || assigned_var(l) == Some(one) || l.contains(&format!("&mut {i}"))) {
        return None;
    }
    let fn_end = (e + 1..lines.len()).find(|&k| lines[k] == "}").unwrap_or(lines.len());
    if lines[e + 1..fn_end].iter().any(|l| !is_note(l) && mentions(l, i)) {
        return None;
    }
    Some(init)
}

fn rewrite_at(lines: &[String], s: usize) -> Option<Vec<String>> {
    let ind = indent_of(&lines[s]);
    let pad = " ".repeat(ind);
    let inner = " ".repeat(ind + 4);
    let (c, ty, rhs) = let_parts(lines.get(s + 1)?)?;
    if ty != "bool" || indent_of(&lines[s + 1]) != ind + 4 {
        return None;
    }
    let (i, len) = rhs.split_once(" < ")?;
    if !is_var(i) || !is_var(len) || lines.get(s + 2)?.trim() != format!("if !{c} {{ break; }}") {
        return None;
    }
    let e = (s + 1..lines.len())
        .find(|&k| !lines[k].trim().is_empty() && indent_of(&lines[k]) <= ind)
        .filter(|&k| indent_of(&lines[k]) == ind && lines[k].trim() == "}")?;
    let (n, nty, step) = let_parts(lines.get(e - 2)?)?;
    let one = step.strip_prefix(&format!("{i}.wrapping_add("))?.strip_suffix(')')?;
    if nty != "i64" || lines[e - 1].trim() != format!("{i} = {n};") || !is_var(one) {
        return None;
    }
    let body: Vec<&String> = lines[s + 3..e - 2].iter().filter(|l| !is_note(l)).collect();
    let body_text: String = body.iter().map(|l| l.as_str()).collect::<Vec<_>>().join("\n");
    if body.iter().any(|l| matches!(assigned_var(l), Some(v) if v == i || v == len))
        || body_text.contains(&format!("&mut {i}"))
        || body_text.contains("continue")
    {
        return None;
    }
    let init = counter_outside(lines, (s, e), ind, i, one)?;
    let source = iter_source(lines, s, len, i, &body);
    let collected = collected_result(lines, s, len, &body, &body_text);

    let drop_lines = vec![init];
    let elem = format!("__e_{i}");
    let rewrite_body = |ls: &[&String]| -> Vec<String> {
        ls.iter()
            .map(|l| match &source {
                Some((_, ix)) => l.replace(ix.as_str(), &format!("(*{elem})")),
                None => l.to_string(),
            })
            .collect()
    };
    let counter = format!("{inner}let {i}: i64 = {i} as i64;");
    let collected = collected.filter(|_| {
        let before = &body[..body.len() - 1];
        closure_safe(before, &before.iter().map(|l| l.as_str()).collect::<Vec<_>>().join("\n"))
    });
    let mut out: Vec<String> = (0..s).filter(|k| !drop_lines.contains(k)).map(|k| lines[k].clone()).collect();
    match collected {
        Some((r, rty, _, expr)) => {
            let _ = rty;
            let head = match &source {
                Some((src, _)) => format!("{pad}{r}.extend({src}.iter().enumerate().map(|({i}, {elem})| {{"),
                None => format!("{pad}{r}.extend((0i64..{len}).map(|{i}: i64| {{"),
            };
            out.push(head);
            if source.is_some() {
                out.push(counter);
            }
            out.extend(rewrite_body(&body[..body.len() - 1]));
            out.push(format!("{inner}{expr}"));
            out.push(format!("{pad}}}));"));
        }
        _ => {
            let mut body = rewrite_body(&body);
            let iter = source_iter(lines, (s, e), source.as_ref(), &elem, &mut body);
            let head = match &source {
                Some((src, _)) => format!("{pad}for ({i}, {elem}) in {src}.{iter}().enumerate() {{"),
                None => format!("{pad}for {i} in 0i64..{len} {{"),
            };
            out.push(head);
            if source.is_some() {
                out.push(counter);
            }
            out.extend(body);
            out.push(format!("{pad}}}"));
        }
    }
    out.extend(lines[e + 1..].iter().cloned());
    Some(out)
}

fn source_iter(lines: &[String], at: (usize, usize), source: Option<&(String, String)>, elem: &str, body: &mut [String]) -> &'static str {
    match source {
        Some((src, _)) if moves_out_of_dying_source(lines, at, src, elem, body) => "iter_mut",
        _ => "iter",
    }
}

fn moves_out_of_dying_source(lines: &[String], (s, e): (usize, usize), src: &str, elem: &str, body: &mut [String]) -> bool {
    let owned = (0..s).rev().find_map(|k| let_parts(&lines[k]).filter(|(v, _, _)| *v == src))
        .is_some_and(|(_, ty, _)| ty == "AlmideList<AlmideString>" || ty.starts_with("AlmideList<AlmideList<"));
    let dies = lines[e + 1..].iter().find(|l| !is_note(l)).is_some_and(|l| l.trim() == format!("drop({src});"));
    let copy = format!("(*{elem}).clone()");
    let at: Vec<usize> = (0..body.len()).filter(|&k| body[k].contains(&copy)).collect();
    let [c] = at[..] else { return false };
    if !owned || !dies || body[c].matches(&copy).count() != 1 {
        return false;
    }
    let level = body.iter().filter(|l| !l.trim().is_empty()).map(|l| indent_of(l)).min().unwrap_or(0);
    let mut ind = indent_of(&body[c]);
    for l in body[..c].iter().rev() {
        if ind <= level {
            break;
        }
        if !l.trim().is_empty() && indent_of(l) < ind {
            let t = l.trim();
            if !(t.ends_with('{') && (t.starts_with("if ") || t.starts_with("} else"))) {
                return false;
            }
            ind = indent_of(l);
        }
    }
    let refs: Vec<&str> = body[..c].iter().filter_map(|l| let_parts(l).filter(|(_, ty, _)| ty.starts_with('&')).map(|(v, _, _)| v)).collect();
    if body[c + 1..].iter().any(|l| mentions(l, elem) || refs.iter().any(|r| mentions(l, r))) {
        return false;
    }
    body[c] = body[c].replace(&copy, &format!("std::mem::take(&mut *{elem})"));
    true
}

fn iter_source(lines: &[String], s: usize, len: &str, i: &str, body: &[&String]) -> Option<(String, String)> {
    let def = (0..s).rev().find(|&k| let_parts(&lines[k]).is_some_and(|(v, _, _)| v == len))?;
    let (_, _, rhs) = let_parts(&lines[def])?;
    let src = rhs.strip_suffix(".len() as i64").filter(|v| is_var(v))?;
    let o = body.iter().find_map(|l| {
        let (o, _, rhs) = let_parts(l)?;
        rhs.strip_prefix(&format!("{i}.wrapping_mul("))?.strip_suffix(')')?;
        Some(o)
    })?;
    let ix = format!("{src}[(0usize + (({o} as u64) >> 3u32) as usize)]");
    let reads_only_ix = body.iter().all(|l| !mentions(&l.replace(&ix, ""), src));
    (reads_only_ix && body.iter().any(|l| l.contains(&ix))).then(|| (src.to_string(), ix))
}

fn collected_result(lines: &[String], s: usize, len: &str, body: &[&String], body_text: &str) -> Option<(String, String, usize, String)> {
    let last = body.last()?.trim();
    let (r, rest) = last.split_once(".push(").filter(|(r, _)| is_var(r))?;
    let expr = rest.strip_suffix(");")?;
    let decl = (0..s).rev().find(|&k| let_parts(&lines[k]).is_some_and(|(v, _, _)| v == r))?;
    let (_, rty, rhs) = let_parts(&lines[decl])?;
    if rhs != crate::render_native_addr::reserved_vec(len) {
        return None;
    }
    let without_push = &body_text[..body_text.len() - body.last()?.len()];
    let read_elsewhere = mentions(without_push, r) || mentions(expr, r) || lines[decl + 1..s].iter().any(|l| !is_note(l) && mentions(l, r));
    (!read_elsewhere).then_some(())?;
    Some((r.to_string(), rty.to_string(), decl, expr.to_string()))
}

fn closure_safe(body: &[&String], body_text: &str) -> bool {
    if ["break", "continue", "return", "?;", "?)", "std::process::exit"].iter().any(|k| body_text.contains(k)) {
        return false;
    }
    let declared: Vec<&str> = body.iter().filter_map(|l| let_parts(l).map(|p| p.0)).collect();
    let writes_outer = body.iter().any(|l| matches!(assigned_var(l), Some(v) if !declared.contains(&v)));
    let borrows_outer = body_text.match_indices("&mut ").any(|(k, _)| {
        let v: String = body_text[k + 5..].chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
        !declared.contains(&v.as_str())
    });
    let outer_method = body.iter().any(|l| {
        ["push(", "pop(", "insert(", "remove(", "clear(", "truncate(", "extend(", "swap(", "sort", "retain("]
            .iter()
            .any(|m| l.match_indices(&format!(".{m}")).any(|(k, _)| {
                let head = &l[..k];
                let v = head.rsplit(|c: char| !c.is_ascii_alphanumeric()).next().unwrap_or("");
                is_var(v) && !declared.contains(&v)
            }))
    });
    !writes_outer && !borrows_outer && !outer_method
}

#[cfg(test)]
mod tests {
    use super::iterator_loops;

    const MAP: &str = r#"    let mut v4: AlmideList<i64> = almd_build(v3);
    let mut v8: i64 = v4.len() as i64;
    let mut v9: AlmideList<i64> = { let mut r = AlmideList::new(); if r.try_reserve_exact(v8.max(0) as usize).is_err() { eprintln!("Error: out of memory"); std::process::exit(1); } r };
    let mut v11: i64 = 0i64;
    let mut v12: i64 = 1i64;
    loop {
        let v13: bool = v11 < v8;
        if !v13 { break; }
        let mut v15: i64 = 8i64;
        let mut v14: i64 = v11.wrapping_mul(v15);
        // v18: v4 + 12 bytes
        let mut v16: i64 = v4[(0usize + ((v14 as u64) >> 3u32) as usize)];
        // v23: v9 + 12 bytes
        let mut v21: i64 = v16.wrapping_add(v12);
        v9.push(v21);
        let mut v25: i64 = v11.wrapping_add(v12);
        v11 = v25;
    }
    let mut v29: i64 = v9.len() as i64;
}
"#;

    #[test]
    fn a_map_loop_over_a_list_collects_from_its_iterator() {
        let got = iterator_loops(MAP.to_string());
        assert!(got.contains("    v9.extend(v4.iter().enumerate().map(|(v11, __e_v11)| {"), "{got}");
        assert!(got.contains("let mut v16: i64 = (*__e_v11);"), "{got}");
        assert!(got.contains("        v21\n    }));"), "{got}");
        assert!(!got.contains("v9.push") && got.contains("try_reserve_exact(v8") && !got.contains("let mut v11: i64 = 0i64;"), "{got}");
    }

    #[test]
    fn a_fold_loop_becomes_a_for_over_the_list() {
        let src = MAP.replace("        v9.push(v21);\n", "        v9 = v21;\n").replace("AlmideList<i64> = { let mut r = AlmideList::new(); if r.try_reserve_exact(v8.max(0) as usize).is_err() { eprintln!(\"Error: out of memory\"); std::process::exit(1); } r }", "i64 = 0i64");
        let got = iterator_loops(src);
        assert!(got.contains("for (v11, __e_v11) in v4.iter().enumerate() {"), "{got}");
        assert!(got.contains("        v9 = v21;"), "{got}");
    }

    #[test]
    fn a_counter_read_after_the_loop_keeps_the_loop() {
        let src = MAP.replace("let mut v29: i64 = v9.len() as i64;", "let mut v29: i64 = v11;");
        assert_eq!(iterator_loops(src.clone()), src);
    }

    #[test]
    fn a_body_that_writes_the_source_keeps_the_index() {
        let src = MAP.replace("        v9.push(v21);\n", "        v4.push(v21);\n        v9.push(v21);\n");
        let got = iterator_loops(src);
        assert!(got.contains("for v11 in 0i64..v8 {"), "{got}");
        assert!(got.contains("v4[(0usize"), "{got}");
    }

    #[test]
    fn a_break_in_the_body_keeps_the_push() {
        let src = MAP.replace("        v9.push(v21);\n", "        if v21 > 3 { break; }\n        v9.push(v21);\n");
        let got = iterator_loops(src);
        assert!(got.contains("for (v11, __e_v11) in v4.iter().enumerate() {") && got.contains("v9.push(v21);"), "{got}");
    }

    const FILTER: &str = r#"    let mut v4: AlmideList<AlmideString> = almd_build(v3);
    let mut v8: i64 = v4.len() as i64;
    let mut v9: AlmideList<AlmideString> = (0..v8.max(0)).map(|_| AlmideString::new()).collect();
    let mut v10: i64 = 0i64;
    let mut v11: i64 = 0i64;
    let mut v12: i64 = 1i64;
    loop {
        let v13: bool = v11 < v8;
        if !v13 { break; }
        let mut v15: i64 = 8i64;
        let mut v14: i64 = v11.wrapping_mul(v15);
        let mut v16: &str = &v4[(0usize + ((v14 as u64) >> 3u32) as usize)][..];
        let mut v17: i64 = rt_string_eq(v16, "x");
        if v17 != 0 {
            let mut v18 = v4[(0usize + ((v14 as u64) >> 3u32) as usize)].clone();
            v9[(0usize + ((v10 as u64) >> 3u32) as usize)] = v18;
            v10 = v10.wrapping_add(v12);
        } else {
        }
        let mut v25: i64 = v11.wrapping_add(v12);
        v11 = v25;
    }
    drop(v4);
    v9.truncate(v10 as usize);
}
"#;

    #[test]
    fn a_filter_over_a_dying_list_moves_the_kept_values() {
        let got = iterator_loops(FILTER.to_string());
        assert!(got.contains("for (v11, __e_v11) in v4.iter_mut().enumerate() {"), "{got}");
        assert!(got.contains("let mut v18 = std::mem::take(&mut *__e_v11);") && !got.contains(".clone()"), "{got}");
    }

    #[test]
    fn a_filter_keeps_the_copy_where_the_value_is_read_after_it_or_the_list_lives_on() {
        for src in [
            FILTER.replace("            v10 = v10.wrapping_add(v12);\n", "            v10 = v10.wrapping_add(v12);\n            let mut v19: i64 = rt_string_eq(v16, \"y\");\n"),
            FILTER.replace("    drop(v4);\n", "    let mut v30: i64 = v4.len() as i64;\n    drop(v4);\n"),
            FILTER.replace("AlmideList<AlmideString> = almd_build", "AlmideList<AlmdRec0> = almd_build"),
        ] {
            let got = iterator_loops(src);
            assert!(got.contains("v4.iter().enumerate()") && got.contains("(*__e_v11).clone()") && !got.contains("mem::take"), "{got}");
        }
    }
}
