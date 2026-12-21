use crate::render_native_loops::{is_note, let_parts};

fn slot_call(line: &str) -> Option<(&str, &str, &str)> {
    let at = line.find("ALMD_HSLOT_")?;
    let (k, rest) = line[at + 11..].split_once(".with(|s| ")?;
    (!k.is_empty() && k.bytes().all(|b| b.is_ascii_digit())).then_some((&line[..at], k, rest.strip_suffix(");")?))
}

fn store_of(line: &str) -> Option<(&str, &str, &str, bool)> {
    let (pad, k, body) = slot_call(line)?;
    if !pad.chars().all(|c| c == ' ') {
        return None;
    }
    [true, false].into_iter().find_map(|snap| {
        let v = if snap { body.strip_prefix("{ let mut c = s.borrow_mut(); match std::rc::Rc::get_mut(&mut c) { Some(v) => *v = ")?.split_once(", None")?.0 } else { body.strip_prefix("*s.borrow_mut() = ")? };
        (crate::render_native_loops::is_var(v) && body == crate::render_native_addr::store_text(snap, v)).then_some((pad, k, v, snap))
    })
}

fn snapshot_of(line: &str) -> Option<(usize, &str, &str)> {
    let pad = line.len() - line.trim_start_matches(' ').len();
    let rest = line[pad..].strip_prefix("let ")?;
    let (rc, rest) = rest.split_once(": std::rc::Rc<")?;
    let v = rc.strip_suffix("_rc")?;
    let (_, rest) = rest.split_once("> = ALMD_HSLOT_")?;
    let (k, rest) = rest.split_once(".with(|s| std::rc::Rc::clone(")?;
    rest.contains(&format!("; let mut {v}: ")).then_some((pad, v, k))
}

fn names(line: &str, name: &str) -> bool {
    let ident = |c: char| c.is_ascii_alphanumeric() || c == '_';
    line.match_indices(name).any(|(at, _)| {
        !line[..at].ends_with(ident) && !line[at + name.len()..].starts_with(ident)
    })
}

fn alias_of<'l>(line: &'l str, held: &[String]) -> Option<&'l str> {
    let rest = line.trim_start().strip_prefix("let ")?;
    let rest = rest.strip_prefix("mut ").unwrap_or(rest);
    let (lhs, rhs) = rest.split_once(" = ")?;
    let name = lhs.split(':').next()?.trim();
    let rhs = rhs.strip_suffix(';')?;
    held.iter().any(|h| h == rhs).then_some(name)
}

pub(crate) fn release_snapshots(out: &mut String) {
    if !out.contains("std::rc::Rc::clone(") {
        return;
    }
    let mut lines: Vec<String> = out.lines().map(str::to_string).collect();
    let mut i = 0;
    let mut changed = false;
    while i < lines.len() {
        let release = snapshot_of(&lines[i]).and_then(|(pad, v, k)| {
            let slot = format!("ALMD_HSLOT_{k}.with(|s| ");
            let depth = |l: &String| l.len() - l.trim_start_matches(' ').len();
            let mut held = vec![v.to_string()];
            let rc = format!("{v}_rc");
            let mut j = i + 1;
            loop {
                let l = lines.get(j)?;
                if !l.trim().is_empty() && depth(l) < pad {
                    return None;
                }
                if l.contains(&slot) && l.contains("borrow_mut()") {
                    break;
                }
                if names(l, &rc) {
                    return None;
                }
                if let Some(a) = alias_of(l, &held) {
                    held.push(a.to_string());
                }
                j += 1;
            }
            if depth(&lines[j]) != pad {
                return None;
            }
            let after_end = (j..lines.len()).find(|&n| !lines[n].trim().is_empty() && depth(&lines[n]) < pad).unwrap_or(lines.len());
            let used_after = lines[j..after_end].iter().any(|l| names(l, &rc) || held.iter().any(|h| names(l, h)));
            (!used_after).then(|| (j, format!("{}drop({rc});", " ".repeat(pad))))
        });
        if let Some((j, line)) = release {
            lines.insert(j, line);
            changed = true;
        }
        i += 1;
    }
    if changed {
        *out = lines.join("\n");
        out.push('\n');
    }
}

pub(crate) fn chain(out: &mut String) {
    if !out.contains("ALMD_HSLOT_") {
        return;
    }
    let mut lines: Vec<String> = out.lines().map(str::to_string).collect();
    let mut i = 0;
    let mut changed = false;
    while i < lines.len() {
        let next = store_of(&lines[i]).and_then(|(pad, k, v, snap)| {
            let between = |l: &String| is_note(l) || let_parts(l).is_some_and(|(_, ty, rhs)| ty == "i64" && rhs.strip_suffix("i64").is_some_and(|n| n.trim_start_matches('-').bytes().all(|b| b.is_ascii_digit())));
            let j = (i + 1..lines.len()).find(|&j| !between(&lines[j]))?;
            let (d, ty, rhs) = let_parts(&lines[j])?;
            let take = format!("ALMD_HSLOT_{k}.with(|s| {})", crate::render_native_addr::take_text(snap));
            (rhs == take && lines[j].starts_with(pad) && !lines[j][pad.len()..].starts_with(' ')).then(|| (j, format!("{pad}let mut {d}: {ty} = {v};")))
        });
        match next {
            Some((j, moved)) => {
                lines[j] = moved;
                lines.remove(i);
                changed = true;
            }
            None => i += 1,
        }
    }
    if changed {
        *out = lines.join("\n");
        out.push('\n');
    }
}

#[cfg(test)]
#[path = "native_slot_chain_test.rs"]
mod tests;
