pub(crate) fn record(events: &mut String, first: &mut Option<char>, c: char) {
    if c == 'b' {
        if *first == Some('i') {
            events.push(c);
        }
        return;
    }
    first.get_or_insert(c);
    events.push(c);
}

pub(crate) fn net(events: &str) -> i64 {
    items(events)
        .into_iter()
        .map(|it| match it.strip_prefix('{') {
            Some(_) if fold_arm(it).is_some() => 0,
            Some(_) => net(group_arms(it).0),
            None => ops_net(it),
        })
        .sum()
}

fn ops_net(ops: &str) -> i64 {
    ops.chars()
        .map(|c| match c {
            'i' | 'a' => 1,
            'd' | 'm' | 'r' | 'w' => -1,
            _ => 0,
        })
        .sum()
}

pub(crate) fn fold_arm(item: &str) -> Option<&str> {
    let arm = item.strip_prefix('{')?.strip_suffix("|}")?;
    arm.ends_with(['x', 't']).then_some(arm)
}

pub(crate) fn items(events: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut depth = 0;
    for (i, c) in events.char_indices() {
        match c {
            '{' => {
                if depth == 0 {
                    start = i;
                }
                depth += 1;
            }
            '}' => {
                depth -= 1;
                if depth == 0 {
                    out.push(&events[start..=i]);
                }
            }
            _ if depth == 0 => out.push(&events[i..i + c.len_utf8()]),
            _ => {}
        }
    }
    out
}

pub(crate) fn flat_exits(events: &str, aborted: bool) -> Vec<(String, bool)> {
    let mut prefix = String::new();
    let mut out = Vec::new();
    for it in items(events) {
        match fold_arm(it) {
            Some(arm) => {
                let (body, mark) = arm.split_at(arm.len() - 1);
                out.push((format!("{prefix}{body}"), mark == "t"));
            }
            None => prefix.push_str(it),
        }
    }
    out.push((prefix, aborted));
    out
}

pub(crate) fn flat_runs(events: &str, cap: usize) -> Option<Vec<String>> {
    let mut runs = vec![String::new()];
    for it in items(events) {
        let arms = match it.strip_prefix('{').and_then(|b| b.strip_suffix('}')) {
            None if it.contains(['(', ')', '[', ']']) => return None,
            None => vec![it.to_string()],
            Some(body) => {
                if body.contains(['x', 't']) {
                    return None;
                }
                let (mut depth, mut arms) = (0, vec![String::new()]);
                for c in body.chars() {
                    match c {
                        '|' if depth == 0 => {
                            arms.push(String::new());
                            continue;
                        }
                        '{' => depth += 1,
                        '}' => depth -= 1,
                        _ => {}
                    }
                    arms.last_mut()?.push(c);
                }
                let mut flat = Vec::new();
                for arm in arms {
                    flat.extend(flat_runs(&arm, cap)?);
                }
                flat
            }
        };
        runs = runs.iter().flat_map(|r| arms.iter().map(move |a| format!("{r}{a}"))).collect();
        if runs.len() > cap {
            return None;
        }
    }
    Some(runs)
}

pub(crate) fn hoist(events: &str) -> (Vec<String>, String) {
    let mut flat = String::new();
    let mut hoisted = Vec::new();
    for it in items(events) {
        match fold_arm(it) {
            Some(arm) => hoisted.push(format!("{{{flat}{arm}|}}")),
            None => flat.push_str(it),
        }
    }
    (hoisted, flat)
}

pub(crate) fn group_arms(group: &str) -> (&str, &str) {
    let inner = group.strip_prefix('{').and_then(|g| g.strip_suffix('}')).unwrap_or("");
    let mut depth = 0;
    for (i, c) in inner.char_indices() {
        match c {
            '{' => depth += 1,
            '}' => depth -= 1,
            '|' if depth == 0 => return (&inner[..i], &inner[i + 1..]),
            _ => {}
        }
    }
    (inner, "")
}
