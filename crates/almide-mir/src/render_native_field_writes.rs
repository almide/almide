use crate::render_native_loops::{indent_of, is_note, is_var, mentions, var_lines};
use std::collections::{BTreeSet, HashMap};

pub(crate) fn in_place_fields(out: String) -> String {
    if !out.contains(" = AlmdRec") {
        return out;
    }
    let mut lines: Vec<String> = out.lines().map(str::to_string).collect();
    let named = var_lines(&lines);
    let mut gone: BTreeSet<usize> = BTreeSet::new();
    let mut writes: Vec<(usize, Vec<String>)> = Vec::new();
    for at in 0..lines.len() {
        if let Some(r) = rebuilt_record(&lines, at, &named) {
            gone.extend(r.gone);
            gone.insert(at);
            writes.push((r.store, r.writes));
        }
    }
    if writes.is_empty() {
        return out;
    }
    for (store, w) in writes {
        lines[store] = w.join("\n");
    }
    let kept: Vec<String> = lines.into_iter().enumerate().filter(|(i, _)| !gone.contains(i)).map(|(_, l)| l).collect();
    let mut s = grown_fields(kept.join("\n").lines().map(str::to_string).collect()).join("\n");
    if out.ends_with('\n') {
        s.push('\n');
    }
    s
}

struct Rebuilt {
    gone: Vec<usize>,
    store: usize,
    writes: Vec<String>,
}

fn binding(l: &str) -> Option<(&str, &str)> {
    let (left, rhs) = l.trim_start().strip_prefix("let mut ")?.strip_suffix(';')?.split_once(" = ")?;
    Some((left.split_once(':').map_or(left, |(v, _)| v), rhs))
}

fn next_code(lines: &[String], at: usize) -> Option<usize> {
    (at + 1..lines.len()).find(|&i| !is_note(&lines[i]))
}

fn rebuilt_record(lines: &[String], at: usize, named: &HashMap<String, Vec<usize>>) -> Option<Rebuilt> {
    let (v, literal) = lines[at].trim_start().strip_suffix(" };")?.split_once(" = AlmdRec")?;
    if !is_var(v) {
        return None;
    }
    let (ty, slots) = literal.split_once(" { ")?;
    let fields = slots.split(", ").count();
    let whole = (0..fields).map(|i| format!("f{i}: {v}_f{i}")).collect::<Vec<_>>().join(", ");
    if slots != whole {
        return None;
    }
    let store = next_code(lines, at)?;
    let target = lines[store].trim_start().strip_suffix(&format!(" = {v};"))?;
    let place = target.strip_prefix('*').unwrap_or(target);
    if !is_var(place) || place == v {
        return None;
    }
    let indent = indent_of(&lines[at]);
    let declared = format!("let mut {v}: AlmdRec{ty};");
    let start = (0..at).rev().take_while(|&i| indent_of(&lines[i]) == indent || is_note(&lines[i])).find(|&i| lines[i].trim_start() == declared)?;
    let slot_at: HashMap<&str, usize> = (start..at).filter_map(|i| binding(&lines[i]).map(|(x, _)| (x, i))).collect();
    let mut gone = vec![start];
    let mut writes = Vec::new();
    let pad = " ".repeat(indent);
    for i in 0..fields {
        let slot = format!("{v}_f{i}");
        let line = *slot_at.get(slot.as_str())?;
        match own_field(lines, line, &format!("{place}.f{i}"), &slot_at, named) {
            Some(moved) => gone.extend(moved),
            None => writes.push(format!("{pad}{place}.f{i} = {slot};")),
        }
    }
    (writes.len() < fields).then_some(Rebuilt { gone, store, writes })
}

fn own_field(lines: &[String], line: usize, field: &str, slot_at: &HashMap<&str, usize>, named: &HashMap<String, Vec<usize>>) -> Option<Vec<usize>> {
    let mut moved = vec![line];
    let (_, mut rhs) = binding(&lines[line])?;
    while is_var(rhs) {
        let from = *slot_at.get(rhs)?;
        if named.get(rhs).map(Vec::as_slice) != Some(&[from, *moved.last()?][..]) {
            return None;
        }
        moved.push(from);
        rhs = binding(&lines[from])?.1;
    }
    (rhs == field || rhs.strip_prefix("std::mem::take(&mut ")?.strip_suffix(')')? == field).then_some(moved)
}

fn grown_fields(mut lines: Vec<String>) -> Vec<String> {
    let named = var_lines(&lines);
    for store in 0..lines.len() {
        let grown = grown_field(&lines, store, &named);
        if let Some((join, text)) = grown {
            lines[join] = text;
        }
    }
    lines
}

fn only_carrier<'a>(lines: &'a [String], name: &str, store: usize, named: &HashMap<String, Vec<usize>>) -> Option<(usize, &'a str)> {
    let at = |v: &str| (0..store).rev().find(|&i| binding(&lines[i]).is_some_and(|(x, _)| x == v));
    let mut line = at(name)?;
    let mut rhs = binding(&lines[line])?.1;
    while is_var(rhs) {
        if named.get(rhs).map_or(0, Vec::len) != 2 {
            return None;
        }
        line = at(rhs)?;
        rhs = binding(&lines[line])?.1;
    }
    Some((line, rhs))
}

fn grown_field(lines: &[String], store: usize, named: &HashMap<String, Vec<usize>>) -> Option<(usize, String)> {
    let (field, slot) = lines[store].trim_start().strip_suffix(';')?.split_once(" = ")?;
    let (place, f) = field.split_once(".f")?;
    if !is_var(place) || !f.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let (join, rhs) = only_carrier(lines, slot, store, named)?;
    let (read, tail, grown) = joined(rhs, field)?;
    let (whence, source) = only_carrier(lines, read, join, named)?;
    if named.get(read).map_or(0, Vec::len) != 2 || (source != format!("&{field}[..]") && source != format!("&{field}")) {
        return None;
    }
    let level = indent_of(&lines[store]);
    let apart = |l: &str| !mentions(l, field) && !uses_whole(l, place);
    let between = (whence + 1..store).filter(|&i| i != join && !is_note(&lines[i])).all(|i| indent_of(&lines[i]) == level && apart(&lines[i]));
    if indent_of(&lines[whence]) != level || !between || !apart(tail) || !words(tail).all(|v| clear_of(lines, join, v, field, place)) {
        return None;
    }
    let (left, _) = lines[join].split_once(" = ")?;
    Some((join, format!("{left} = {grown};")))
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).filter(|w| w.starts_with('v') && w[1..].starts_with(|c: char| c.is_ascii_digit()))
}

fn uses_whole(l: &str, place: &str) -> bool {
    let mut from = 0;
    while let Some(k) = l[from..].find(place) {
        let (at, end) = (from + k, from + k + place.len());
        let word = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
        if !word(l[..at].chars().next_back()) && !word(l[end..].chars().next()) && !l[end..].starts_with(".f") {
            return true;
        }
        from = end;
    }
    false
}

fn clear_of(lines: &[String], upto: usize, v: &str, field: &str, place: &str) -> bool {
    let Some(at) = (0..upto).rev().find(|&i| binding(&lines[i]).is_some_and(|(x, _)| x == v)) else {
        return lines[..upto].iter().filter(|l| mentions(l, v)).all(|l| !mentions(l, field) && !uses_whole(l, place));
    };
    let Some((_, rhs)) = binding(&lines[at]) else { return false };
    let owned = [": AlmideString = ", ": i64 = ", ": f64 = ", ": bool = "].iter().any(|t| lines[at].contains(t));
    owned || (!mentions(rhs, field) && !uses_whole(rhs, place) && words(rhs).filter(|w| *w != v && *w != place).all(|w| clear_of(lines, at, w, field, place)))
}

fn joined<'a>(rhs: &'a str, field: &str) -> Option<(&'a str, &'a str, String)> {
    let taken = format!("std::mem::take(&mut {field})");
    if let Some((read, tail)) = rhs.strip_prefix("rt_str_concat(").and_then(|r| r.strip_suffix(')')).and_then(|r| r.split_once(", ")) {
        return (is_var(read) && !mentions(tail, read)).then(|| (read, tail, format!("{taken}.concat({tail})")));
    }
    let body = rhs.strip_prefix("{ let mut r: AlmideList<")?.split_once("> = AlmideList::with_capacity(")?.1;
    let (read, rest) = body.split_once(".len() + ")?;
    let (_, pushes) = rest.split_once(&format!("); r.extend_from_slice({read}); "))?;
    (is_var(read) && !mentions(pushes, read) && pushes.starts_with("r.push(")).then(|| (read, pushes, format!("{{ let mut r = {taken}; {pushes}")))
}

#[cfg(test)]
mod tests {
    use super::in_place_fields;

    const PUSH: &str = "    let mut v5: &str = &v0.f1[..];\n    let mut v6: AlmideString = rt_str_concat(v5, v1);\n    let mut v8: AlmdRec0;\n    // v9: the address of v8\n    let mut v14: &[i64] = &v0.f0[..];\n    let mut v15 = std::mem::take(&mut v0.f0);\n    let mut v8_f0: AlmideList<i64> = v15;\n    let mut v8_f1: AlmideString = v6;\n    let mut v29: i64 = v0.f2;\n    let mut v8_f2: i64 = v29;\n    v8 = AlmdRec0 { f0: v8_f0, f1: v8_f1, f2: v8_f2 };\n    // drop: scope-end\n    *v0 = v8;\n";

    fn code(s: &str) -> Vec<&str> {
        s.lines().map(str::trim).filter(|l| !l.starts_with("//")).collect()
    }

    #[test]
    fn a_field_joined_with_a_tail_grows_where_it_stands() {
        let got = in_place_fields(PUSH.to_string());
        assert_eq!(
            code(&got),
            [
                "let mut v5: &str = &v0.f1[..];",
                "let mut v6: AlmideString = std::mem::take(&mut v0.f1).concat(v1);",
                "let mut v14: &[i64] = &v0.f0[..];",
                "let mut v8_f1: AlmideString = v6;",
                "v0.f1 = v8_f1;"
            ]
        );
    }

    #[test]
    fn a_tail_read_from_the_same_record_keeps_the_join() {
        let got = in_place_fields(PUSH.replace("rt_str_concat(v5, v1)", "rt_str_concat(v5, &v0.f1[..])"));
        assert!(got.contains("rt_str_concat(v5, &v0.f1[..])") && got.contains("v0.f1 = v8_f1;"), "{got}");
    }

    #[test]
    fn a_field_moved_to_another_slot_is_written() {
        let crossed = PUSH.replace("std::mem::take(&mut v0.f0)", "std::mem::take(&mut v0.f3)");
        let got = in_place_fields(crossed);
        assert!(got.contains("v0.f0 = v8_f0;") && got.contains("std::mem::take(&mut v0.f3)"), "{got}");
    }

    #[test]
    fn a_taken_field_read_again_stays_taken() {
        let again = PUSH.replace("    let mut v29", "    let mut v40: i64 = v15.len() as i64;\n    let mut v29");
        let got = in_place_fields(again);
        assert!(got.contains("let mut v15 = std::mem::take(&mut v0.f0);") && got.contains("v0.f0 = v8_f0;"), "{got}");
    }

    #[test]
    fn a_record_stored_elsewhere_or_built_across_a_block_is_left_alone() {
        for other in [PUSH.replace("*v0 = v8;", "v7 = v8;").replace("&v0", "&v3").replace("= v0", "= v3").replace("&mut v0", "&mut v3"), PUSH.replace("    let mut v29", "    if v1 {\n        x();\n    }\n    let mut v29")] {
            assert_eq!(in_place_fields(other.clone()), other);
        }
    }

    #[test]
    fn a_pushed_list_field_grows_where_it_stands() {
        let src = "    let mut v6: &[AlmideString] = &v0.f1[..];\n    let mut v7 = v6;\n    let mut v15: AlmideList<AlmideString> = { let mut r: AlmideList<AlmideString> = AlmideList::with_capacity(v7.len() + 1); r.extend_from_slice(v7); r.push(v9_e0); r };\n    let mut v16 = v15;\n    let mut v18: AlmdRec0;\n    let mut v25 = std::mem::take(&mut v0.f0);\n    let mut v18_f0: AlmideList<i64> = v25;\n    let mut v18_f1: AlmideList<AlmideString> = v16;\n    v18 = AlmdRec0 { f0: v18_f0, f1: v18_f1 };\n    *v0 = v18;\n";
        let got = in_place_fields(src.to_string());
        assert!(got.contains("{ let mut r = std::mem::take(&mut v0.f1); r.push(v9_e0); r }") && !got.contains("v18 ="), "{got}");
    }
}
