use std::collections::BTreeMap;
use std::sync::Mutex;

#[derive(Default)]
struct Pass {
    sigs: BTreeMap<u32, Vec<u8>>,
    sites: Vec<(u32, Vec<u8>)>,
    open: Vec<Vec<u8>>,
}

#[derive(Default)]
struct State {
    pass: usize,
    cur: Pass,
    done: Vec<(usize, String)>,
}

fn state() -> &'static Mutex<Option<State>> {
    use std::sync::OnceLock;
    static S: OnceLock<Mutex<Option<State>>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(None))
}

fn with(f: impl FnOnce(&mut State)) {
    if let Some(s) = state().lock().expect("modes sink").as_mut() {
        f(s);
    }
}

pub(crate) fn start() {
    *state().lock().expect("modes sink") = Some(State::default());
}

pub(crate) fn begin_pass(pass: usize) {
    with(|s| {
        flush(s);
        s.pass = pass;
    });
}

fn flush(s: &mut State) {
    let p = std::mem::take(&mut s.cur);
    if !p.sigs.is_empty() || !p.sites.is_empty() {
        s.done.push((s.pass, render(&p)));
    }
}

fn render(p: &Pass) -> String {
    let index: BTreeMap<u32, usize> = p.sigs.keys().enumerate().map(|(i, &k)| (k, i)).collect();
    let modes = |m: &[u8]| m.iter().map(u8::to_string).collect::<Vec<_>>().join(" ");
    let sigs: Vec<String> = p.sigs.values().map(|m| modes(m)).collect();
    let sites: Vec<String> = p
        .sites
        .iter()
        .map(|(callee, m)| {
            let i = index.get(callee).copied().unwrap_or(p.sigs.len());
            if m.is_empty() { i.to_string() } else { format!("{i} {}", modes(m)) }
        })
        .collect();
    format!("{}|{}", sigs.join(";"), sites.join(";"))
}

pub(crate) fn signature(index: u32, modes: Vec<u8>) {
    with(|s| {
        let e = s.cur.sigs.entry(index).or_insert_with(|| modes.clone());
        if *e != modes {
            e.push(2);
        }
    });
}

pub(crate) fn site_begin() -> usize {
    let mut d = 0;
    with(|s| {
        d = s.cur.open.len();
        s.cur.open.push(Vec::new());
    });
    d
}

pub(crate) fn site_arg(moved: bool) {
    with(|s| {
        if let Some(top) = s.cur.open.last_mut() {
            top.push(u8::from(moved));
        }
    });
}

pub(crate) fn site_end(depth: usize, callee: u32) {
    with(|s| {
        if s.cur.open.len() > depth {
            s.cur.open.truncate(depth + 1);
            let m = s.cur.open.pop().unwrap_or_default();
            s.cur.sites.push((callee, m));
        }
    });
}

/// Every pass's call-mode witness, in emission order.
pub fn take() -> Vec<(usize, String)> {
    let mut g = state().lock().expect("modes sink");
    let Some(mut s) = g.take() else { return Vec::new() };
    flush(&mut s);
    s.done
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pass(sigs: &[(u32, &[u8])], sites: &[(u32, &[u8])]) -> String {
        let mut p = Pass::default();
        p.sigs.extend(sigs.iter().map(|&(k, m)| (k, m.to_vec())));
        p.sites.extend(sites.iter().map(|&(k, m)| (k, m.to_vec())));
        render(&p)
    }

    #[test]
    fn signatures_are_indexed_in_wasm_index_order_and_sites_name_them() {
        assert_eq!(pass(&[(7, &[1, 0]), (3, &[])], &[(7, &[1, 0]), (3, &[])]), ";1 0|1 1 0;0");
    }

    #[test]
    fn a_callee_without_a_signature_is_out_of_range() {
        assert_eq!(pass(&[(1, &[1])], &[(9, &[1])]), "1|1 1");
    }
}
