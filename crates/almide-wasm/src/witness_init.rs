use std::sync::Mutex;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Site(usize);

#[derive(Default)]
struct State {
    pass: usize,
    sites: Vec<String>,
    anchors: Vec<String>,
    done: Vec<(usize, String)>,
    done_anchors: Vec<(usize, String)>,
}

fn state() -> &'static Mutex<Option<State>> {
    use std::sync::OnceLock;
    static S: OnceLock<Mutex<Option<State>>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(None))
}

fn with<T>(f: impl FnOnce(&mut State) -> T) -> Option<T> {
    state().lock().expect("init sink").as_mut().map(f)
}

pub(crate) fn start() {
    *state().lock().expect("init sink") = Some(State::default());
}

impl State {
    fn flush(&mut self) {
        let sites = std::mem::take(&mut self.sites);
        let anchors = std::mem::take(&mut self.anchors);
        if !sites.is_empty() {
            self.done.push((self.pass, sites.iter().map(|s| s.trim_end()).collect::<Vec<_>>().join(";")));
            self.done_anchors.push((self.pass, anchors.iter().map(|s| s.trim_end()).collect::<Vec<_>>().join(";")));
        }
    }
}

pub(crate) fn begin_pass(pass: usize) {
    with(|s| {
        s.flush();
        s.pass = pass;
    });
}

pub(crate) fn site(hdr: u32, width: u32, count: usize, repr: u32, at: &wasm_encoder::Function) -> Option<Site> {
    let a = crate::witness::anchor::at(at);
    with(|s| {
        s.sites.push(format!("h{hdr} w{width} n{count} r{repr} "));
        s.anchors.push(format!("{a} "));
        Site(s.sites.len() - 1)
    })
}

pub(crate) fn fill_site(hdr: u32, width: u32, count_local: u32, repr: u32, at: &wasm_encoder::Function) -> Option<Site> {
    let a = crate::witness::anchor::at(at);
    with(|s| {
        s.sites.push(format!("h{hdr} w{width} v{count_local} r{repr} "));
        s.anchors.push(format!("{a} "));
        Site(s.sites.len() - 1)
    })
}

pub(crate) fn fill(site: Option<Site>, counter: u32, step: u32, at: &wasm_encoder::Function) {
    if let Some(Site(k)) = site {
        let a = crate::witness::anchor::at(at);
        with(|s| {
            if let Some(t) = s.sites.get_mut(k) {
                t.push_str(&format!("f{counter} t{step} "));
            }
            if let Some(t) = s.anchors.get_mut(k) {
                t.push_str(&format!("{a} "));
            }
        });
    }
}

pub(crate) fn store(site: Option<Site>, i: usize, at: &wasm_encoder::Function) {
    if let Some(Site(k)) = site {
        let a = crate::witness::anchor::at(at);
        with(|s| {
            if let Some(t) = s.sites.get_mut(k) {
                t.push_str(&format!("s{i} "));
            }
            if let Some(t) = s.anchors.get_mut(k) {
                t.push_str(&format!("{a} "));
            }
        });
    }
}

/// Every pass's init witness, in emission order.
pub fn take() -> Vec<(usize, String)> {
    let mut g = state().lock().expect("init sink");
    let Some(mut s) = g.take() else {
        return Vec::new();
    };
    s.flush();
    *taken_anchors().lock().expect("init anchors") = std::mem::take(&mut s.done_anchors);
    s.done
}

fn taken_anchors() -> &'static Mutex<Vec<(usize, String)>> {
    use std::sync::OnceLock;
    static A: OnceLock<Mutex<Vec<(usize, String)>>> = OnceLock::new();
    A.get_or_init(|| Mutex::new(Vec::new()))
}

/// The anchors of the witness the last [`take`] returned, per pass: per
/// site (`;`-joined) the anchor of each event, `serial@offset` or `-`.
pub fn take_anchors() -> Vec<(usize, String)> {
    std::mem::take(&mut *taken_anchors().lock().expect("init anchors"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_site_lists_its_header_slots_and_stores_and_sites_join_with_semicolons() {
        let mut s = State::default();
        s.sites.push("h12 w8 n2 r3 ".into());
        s.sites[0].push_str("s0 s1 ");
        s.sites.push("h12 w4 n0 r5 ".into());
        s.flush();
        assert_eq!(s.done, vec![(0, "h12 w8 n2 r3 s0 s1;h12 w4 n0 r5".to_string())]);
    }
}
