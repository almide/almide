use super::*;

fn shown(p: &Path) -> String {
    if p.aborted && net(&p.events) != 0 {
        format!("{}t", p.events)
    } else {
        p.events.clone()
    }
}

fn probed_apart(set: &BTreeSet<String>) -> String {
    let mut apart: BTreeSet<String> = BTreeSet::new();
    let mut items = String::new();
    for s in set {
        let (hoisted, flat) = hoist(s);
        for item in hoisted {
            match item.strip_prefix('{').and_then(|i| i.strip_suffix("x|}")) {
                Some(left) if left.contains('u') && !left.contains('{') => {
                    apart.insert(left.to_string());
                }
                _ if !items.contains(&item) => items.push_str(&item),
                _ => {}
            }
        }
        if flat.ends_with('t') {
            items.push_str(&format!("{{{flat}|}}"));
        } else if !flat.is_empty() {
            apart.insert(flat);
        }
    }
    if !items.is_empty() {
        apart.insert(items);
    }
    apart.into_iter().collect::<Vec<_>>().join("\n")
}

pub(super) fn line(paths: &[Path], exits: Exits) -> Result<String, String> {
    let returning: Vec<String> = paths.iter().filter(|p| !p.aborted || net(&p.events) == 0).map(shown).collect();
    let covered = |p: &Path| p.aborted && net(&p.events) != 0 && returning.iter().any(|q| q.starts_with(&p.events));
    let set: BTreeSet<String> = paths.iter().filter(|p| !covered(p)).map(shown).collect();
    if let [one] = set.iter().collect::<Vec<_>>().as_slice()
        && !one.ends_with('t')
    {
        if exits == Exits::Join && !super::join::markers_flat(one) {
            return Err("branch-paths:join-nested".into());
        }
        return Ok((*one).clone());
    }
    if set.iter().any(|s| s.contains('u')) {
        return Ok(probed_apart(&set));
    }
    let mut hoisted: BTreeSet<String> = BTreeSet::new();
    let mut flats: BTreeSet<String> = BTreeSet::new();
    for s in &set {
        let (h, f) = hoist(s);
        hoisted.extend(h);
        flats.insert(f);
    }
    let head: String = hoisted.into_iter().collect();
    let v: Vec<&str> = flats.iter().map(String::as_str).collect();
    let body = match v.as_slice() {
        [one] if one.ends_with('t') => format!("{{{one}|}}"),
        [one] => (*one).to_string(),
        [a, b] if !(a.ends_with('t') && b.ends_with('t')) => format!("{{{a}|{b}}}"),
        more if exits == Exits::Paths => return Err(format!("branch-paths:{}", more.len())),
        more if exits == Exits::Join => {
            let (aborting, returning): (Vec<&str>, Vec<&str>) = more.iter().partition(|p| p.ends_with('t'));
            let items: String = aborting.iter().map(|p| format!("{{{p}|}}")).collect();
            let chain = returning.iter().rev().fold(None::<String>, |acc, p| {
                Some(match acc {
                    None => (*p).to_string(),
                    Some(rest) => format!("{{{p}|{rest}}}"),
                })
            });
            format!("{items}{}", chain.unwrap_or_default())
        }
        more => {
            let (aborting, returning): (Vec<&str>, Vec<&str>) = more.iter().partition(|p| p.ends_with('t'));
            let (tail, rest) = returning.split_last().map_or(("", &[][..]), |(t, r)| (*t, r));
            let items: String = aborting
                .iter()
                .map(|p| format!("{{{p}|}}"))
                .chain(rest.iter().map(|p| format!("{{{p}x|}}")))
                .collect();
            format!("{items}{tail}")
        }
    };
    let line = format!("{head}{body}");
    if exits == Exits::Join && !super::join::markers_flat(&line) {
        return Err("branch-paths:join-nested".into());
    }
    Ok(line)
}
