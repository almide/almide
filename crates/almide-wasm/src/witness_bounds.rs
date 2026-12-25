use std::sync::Mutex;

pub(crate) type Key = (u32, u32, i64);

#[derive(Default)]
struct Stretch {
    slots: Vec<Key>,
    text: String,
    anchors: String,
}

#[derive(Default)]
struct State {
    pass: usize,
    open: Vec<Stretch>,
    loose: Stretch,
    stretches: Vec<String>,
    stretch_anchors: Vec<String>,
    done: Vec<(usize, String)>,
    done_anchors: Vec<(usize, String)>,
    judges: String,
    done_judges: Vec<(usize, String)>,
    holds: String,
    done_holds: Vec<(usize, String)>,
    runs: [String; 3],
    done_runs: [Vec<(usize, String)>; 3],
    prims: String,
    done_prims: Vec<(usize, String)>,
    prim_count: usize,
    heaps: String,
    done_heaps: Vec<(usize, String)>,
    broken: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Site {
    depth: Option<usize>,
    slot: usize,
}

fn state() -> &'static Mutex<Option<State>> {
    use std::sync::OnceLock;
    static S: OnceLock<Mutex<Option<State>>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(None))
}

fn with(f: impl FnOnce(&mut State)) {
    if let Some(s) = state().lock().expect("bounds sink").as_mut() {
        f(s);
    }
}

pub(crate) fn start() {
    *state().lock().expect("bounds sink") = Some(State::default());
}

pub(crate) fn begin_pass(pass: usize) {
    with(|s| {
        s.flush();
        s.pass = pass;
    });
}

impl State {
    fn close_one(&mut self) {
        if let Some(st) = self.open.pop()
            && !st.text.is_empty()
        {
            self.stretches.push(st.text.trim_end().to_string());
            self.stretch_anchors.push(st.anchors.trim_end().to_string());
        }
    }

    fn flush(&mut self) {
        while !self.open.is_empty() {
            self.close_one();
        }
        let loose = std::mem::take(&mut self.loose);
        if !loose.text.is_empty() {
            self.stretches.push(loose.text.trim_end().to_string());
            self.stretch_anchors.push(loose.anchors.trim_end().to_string());
        }
        if std::mem::take(&mut self.broken) {
            self.stretches.push("x".to_string());
            self.stretch_anchors.push("-".to_string());
        }
        let judges = std::mem::take(&mut self.judges);
        if !judges.is_empty() {
            self.done_judges.push((self.pass, judges.trim_end().to_string()));
        }
        let holds = std::mem::take(&mut self.holds);
        if !holds.is_empty() {
            self.done_holds.push((self.pass, holds.trim_end().to_string()));
        }
        for (runs, done) in self.runs.iter_mut().zip(&mut self.done_runs) {
            let runs = std::mem::take(runs);
            if !runs.is_empty() {
                done.push((self.pass, runs.trim_end().to_string()));
            }
        }
        let prims = std::mem::take(&mut self.prims);
        if !prims.is_empty() {
            self.done_prims.push((self.pass, prims.trim_end().to_string()));
        }
        let heaps = std::mem::take(&mut self.heaps);
        if !heaps.is_empty() {
            self.done_heaps.push((self.pass, heaps.trim_end().to_string()));
        }
        let stretches = std::mem::take(&mut self.stretches);
        let anchors = std::mem::take(&mut self.stretch_anchors);
        if !stretches.is_empty() {
            self.done.push((self.pass, stretches.join(";")));
            self.done_anchors.push((self.pass, anchors.join(";")));
        }
    }

    fn site(&mut self, k: Option<Key>) -> Site {
        match (k, self.open.len()) {
            (Some(k), n) if n > 0 => {
                let st = &mut self.open[n - 1];
                let slot = st.slots.iter().position(|&x| x == k).unwrap_or_else(|| {
                    st.slots.push(k);
                    st.slots.len() - 1
                });
                Site { depth: Some(n - 1), slot }
            }
            _ => {
                self.loose.slots.push((u32::MAX, u32::MAX, 0));
                Site { depth: None, slot: self.loose.slots.len() - 1 }
            }
        }
    }

    fn text_of(&mut self, site: Site) -> Option<&mut Stretch> {
        match site.depth {
            None => Some(&mut self.loose),
            Some(d) if d < self.open.len() => Some(&mut self.open[d]),
            Some(_) => {
                self.broken = true;
                None
            }
        }
    }

    #[cfg(test)]
    fn push(&mut self, site: Site, tag: char) {
        self.push_at(site, tag, "-");
    }

    fn push_at(&mut self, site: Site, tag: char, at: &str) {
        if let Some(t) = self.text_of(site) {
            t.text.push_str(&format!("{tag}{} ", site.slot));
            t.anchors.push_str(&format!("{at} "));
        }
    }

    fn kill(&mut self, v: u32) {
        for st in &mut self.open {
            for (n, &(xs, i, _)) in st.slots.iter().enumerate() {
                if xs == v || i == v {
                    st.text.push_str(&format!("s{n} "));
                    st.anchors.push_str("- ");
                }
            }
        }
    }
}

pub(crate) fn open() {
    with(|s| s.open.push(Stretch::default()));
}

pub(crate) fn close() {
    with(State::close_one);
}

pub(crate) fn site(k: Option<Key>) -> Option<Site> {
    let mut g = state().lock().expect("bounds sink");
    g.as_mut().map(|s| s.site(k))
}

pub(crate) fn check(site: Option<Site>, at: &wasm_encoder::Function) {
    if let Some(site) = site {
        let a = crate::witness::anchor::at(at);
        with(|s| s.push_at(site, 'c', &a));
    }
}

pub(crate) fn access(site: Option<Site>, write: bool, at: &wasm_encoder::Function) {
    if let Some(site) = site {
        let a = crate::witness::anchor::at(at);
        with(|s| s.push_at(site, if write { 'w' } else { 'a' }, &a));
    }
}

pub(crate) fn judge(at: &wasm_encoder::Function) {
    let a = crate::witness::anchor::at(at);
    with(|s| {
        s.judges.push_str(&a);
        s.judges.push(' ');
    });
}

pub(crate) fn loop_header() -> Option<Site> {
    let mut g = state().lock().expect("bounds sink");
    g.as_mut().map(|s| {
        s.open.push(Stretch::default());
        let n = s.open.len();
        s.open[n - 1].slots.push((u32::MAX, u32::MAX, 0));
        Site { depth: Some(n - 1), slot: 0 }
    })
}

thread_local! {
    static MUTED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(crate) fn muted<R>(f: impl FnOnce() -> R) -> R {
    let was = MUTED.with(|m| m.replace(true));
    let r = f();
    MUTED.with(|m| m.set(was));
    r
}

pub(crate) fn helper_loop_exit(f: &wasm_encoder::Function) -> Option<Site> {
    if MUTED.with(std::cell::Cell::get) {
        return None;
    }
    let site = loop_header();
    exit(site, f);
    site
}

pub(crate) fn helper_read(site: Option<Site>, f: &wasm_encoder::Function) {
    if site.is_some() {
        access(site, false, f);
        close();
    }
}

pub(crate) fn exit(site: Option<Site>, at: &wasm_encoder::Function) {
    if let Some(site) = site {
        let a = crate::witness::anchor::at(at);
        with(|s| s.push_at(site, 'e', &a));
    }
}

pub(crate) fn hold(at: &wasm_encoder::Function) {
    let a = crate::witness::anchor::at(at);
    with(|s| {
        s.holds.push_str(&a);
        s.holds.push(' ');
    });
}

#[derive(Clone, Copy)]
pub(crate) enum Run {
    Swap,
    Copy,
    Shift,
}

pub(crate) fn run(kind: Run, at: &wasm_encoder::Function) {
    let a = crate::witness::anchor::at(at);
    with(|s| {
        s.runs[kind as usize].push_str(&a);
        s.runs[kind as usize].push(' ');
    });
}

pub(crate) fn prim(at: &wasm_encoder::Function) {
    let a = crate::witness::anchor::at(at);
    with(|s| {
        s.prims.push_str(&a);
        s.prims.push(' ');
        s.prim_count += 1;
    });
}

pub(crate) fn prim_count() -> usize {
    state().lock().expect("bounds sink").as_ref().map_or(0, |s| s.prim_count)
}

pub(crate) fn heap_params(serial: u64, params: &[(u32, Option<u32>)], name: &str) {
    let list = if params.is_empty() {
        "-".to_string()
    } else {
        params
            .iter()
            .map(|(p, s)| match s {
                Some(s) => format!("{p}={s}"),
                None => p.to_string(),
            })
            .collect::<Vec<_>>()
            .join(",")
    };
    with(|s| {
        let name: String = name.chars().map(|c| if c.is_whitespace() || c == ':' { '_' } else { c }).collect();
        s.heaps.push_str(&format!("{serial}:{list}:{name} "));
    });
}

pub(crate) fn kill(v: u32) {
    with(|s| s.kill(v));
}

/// Every pass's bounds witness, in emission order.
pub fn take() -> Vec<(usize, String)> {
    let mut g = state().lock().expect("bounds sink");
    let Some(mut s) = g.take() else { return Vec::new() };
    s.flush();
    *taken_anchors().lock().expect("bounds anchors") = std::mem::take(&mut s.done_anchors);
    *taken_judges().lock().expect("bounds judges") = std::mem::take(&mut s.done_judges);
    *taken_holds().lock().expect("bounds holds") = std::mem::take(&mut s.done_holds);
    *taken_runs().lock().expect("bounds runs") = std::mem::take(&mut s.done_runs);
    *taken_prims().lock().expect("bounds prims") = std::mem::take(&mut s.done_prims);
    *taken_heaps().lock().expect("bounds heaps") = std::mem::take(&mut s.done_heaps);
    s.done
}

fn taken_judges() -> &'static Mutex<Vec<(usize, String)>> {
    use std::sync::OnceLock;
    static J: OnceLock<Mutex<Vec<(usize, String)>>> = OnceLock::new();
    J.get_or_init(|| Mutex::new(Vec::new()))
}

/// The judge-call anchors of the passes the last [`take`] flushed.
pub fn take_judges() -> Vec<(usize, String)> {
    std::mem::take(&mut *taken_judges().lock().expect("bounds judges"))
}

fn taken_holds() -> &'static Mutex<Vec<(usize, String)>> {
    use std::sync::OnceLock;
    static H: OnceLock<Mutex<Vec<(usize, String)>>> = OnceLock::new();
    H.get_or_init(|| Mutex::new(Vec::new()))
}

/// The loop-hold anchors of the passes the last [`take`] flushed.
pub fn take_holds() -> Vec<(usize, String)> {
    std::mem::take(&mut *taken_holds().lock().expect("bounds holds"))
}

type Runs = [Vec<(usize, String)>; 3];

fn taken_runs() -> &'static Mutex<Runs> {
    use std::sync::OnceLock;
    static R: OnceLock<Mutex<Runs>> = OnceLock::new();
    R.get_or_init(|| Mutex::new(Runs::default()))
}

/// The swap, copy and shift run anchors of the passes the last [`take`] flushed.
pub fn take_runs() -> [Vec<(usize, String)>; 3] {
    std::mem::take(&mut *taken_runs().lock().expect("bounds runs"))
}

fn taken_prims() -> &'static Mutex<Vec<(usize, String)>> {
    use std::sync::OnceLock;
    static P: OnceLock<Mutex<Vec<(usize, String)>>> = OnceLock::new();
    P.get_or_init(|| Mutex::new(Vec::new()))
}

/// The prim-access anchors of the passes the last [`take`] flushed.
pub fn take_prims() -> Vec<(usize, String)> {
    std::mem::take(&mut *taken_prims().lock().expect("bounds prims"))
}

fn taken_heaps() -> &'static Mutex<Vec<(usize, String)>> {
    use std::sync::OnceLock;
    static P: OnceLock<Mutex<Vec<(usize, String)>>> = OnceLock::new();
    P.get_or_init(|| Mutex::new(Vec::new()))
}

/// The self-host bodies' heap parameters of the passes the last [`take`]
/// flushed (`serial:params` tokens).
pub fn take_heaps() -> Vec<(usize, String)> {
    std::mem::take(&mut *taken_heaps().lock().expect("bounds heaps"))
}

fn taken_anchors() -> &'static Mutex<Vec<(usize, String)>> {
    use std::sync::OnceLock;
    static A: OnceLock<Mutex<Vec<(usize, String)>>> = OnceLock::new();
    A.get_or_init(|| Mutex::new(Vec::new()))
}

/// The anchors of the witness the last [`take`] returned, per pass: per
/// stretch (`;`-joined) one anchor per token, `serial@offset` or `-` (a
/// kill, which no instruction carries).
pub fn take_anchors() -> Vec<(usize, String)> {
    std::mem::take(&mut *taken_anchors().lock().expect("bounds anchors"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(f: impl FnOnce(&mut State)) -> String {
        let mut s = State::default();
        f(&mut s);
        s.flush();
        s.done.into_iter().map(|(_, w)| w).collect::<Vec<_>>().join("|")
    }

    #[test]
    fn the_flip_records_two_checks_and_four_accesses() {
        let w = run(|s| {
            s.open.push(Stretch::default());
            let (lo, hi) = (s.site(Some((1, 2, 0))), s.site(Some((1, 3, 0))));
            s.push(lo, 'c');
            s.push(lo, 'a');
            s.push(hi, 'c');
            s.push(hi, 'a');
            s.push(lo, 'w');
            s.push(hi, 'w');
            s.close_one();
        });
        assert_eq!(w, "c0 a0 c1 a1 w0 w1");
    }

    #[test]
    fn an_assignment_kills_every_slot_naming_the_variable_in_every_open_stretch() {
        let w = run(|s| {
            s.open.push(Stretch::default());
            let a = s.site(Some((1, 2, 0)));
            s.push(a, 'c');
            s.push(a, 'a');
            s.open.push(Stretch::default());
            let b = s.site(Some((5, 2, 1)));
            s.push(b, 'c');
            s.push(b, 'a');
            s.kill(2);
            s.close_one();
            s.close_one();
        });
        assert_eq!(w, "c0 a0 s0;c0 a0 s0");
    }

    #[test]
    fn an_empty_stretch_leaves_nothing() {
        assert_eq!(
            run(|s| {
                s.open.push(Stretch::default());
                s.close_one();
            }),
            ""
        );
    }

    #[test]
    fn a_non_candidate_access_gets_a_fresh_loose_slot() {
        let w = run(|s| {
            let a = s.site(None);
            s.push(a, 'c');
            s.push(a, 'a');
            let b = s.site(None);
            s.push(b, 'w');
        });
        assert_eq!(w, "c0 a0 w1");
    }

    #[test]
    fn a_for_loop_header_is_a_stretch_of_its_own() {
        let w = run(|s| {
            s.open.push(Stretch::default());
            let a = s.site(Some((1, 2, 0)));
            s.push(a, 'c');
            s.open.push(Stretch::default());
            s.open[1].slots.push((u32::MAX, u32::MAX, 0));
            let h = Site { depth: Some(1), slot: 0 };
            s.push(h, 'e');
            s.push(h, 'a');
            s.kill(2);
            s.close_one();
            s.push(a, 'a');
            s.close_one();
        });
        assert_eq!(w, "e0 a0;c0 s0 a0");
    }

    #[test]
    fn a_site_that_outlives_its_stretch_breaks_the_witness() {
        let w = run(|s| {
            s.open.push(Stretch::default());
            let a = s.site(Some((1, 2, 0)));
            s.close_one();
            s.push(a, 'a');
        });
        assert_eq!(w, "x");
    }
}
