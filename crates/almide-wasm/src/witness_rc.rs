use std::collections::{BTreeSet, HashMap};
use std::sync::Mutex;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum DropItem {
    Field(u32, u32),
    Case(u32, u32, Vec<(u32, u32)>),
    Elems(u32, Vec<(u32, u32)>),
    Side(u32, u32),
}

#[derive(Default)]
struct State {
    pass: usize,
    open: HashMap<u64, String>,
    frames: Vec<(usize, u64, String, String)>,
    releases: HashMap<usize, BTreeSet<u32>>,
    arms: HashMap<usize, Vec<(u64, usize, usize)>>,
    routines: HashMap<usize, Vec<(u64, usize, usize)>>,
    open_windows: Vec<u64>,
    next_window: u64,
    window_ids: HashMap<usize, HashMap<u64, (u64, usize, usize)>>,
    helpers: HashMap<usize, Vec<(u32, String, String)>>,
    layouts: HashMap<usize, Vec<(u32, Vec<DropItem>)>>,
}

fn state() -> &'static Mutex<Option<State>> {
    use std::sync::OnceLock;
    static S: OnceLock<Mutex<Option<State>>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(None))
}

fn with(f: impl FnOnce(&mut State)) {
    if let Some(s) = state().lock().expect("rc sink").as_mut() {
        f(s);
    }
}

pub(crate) fn start() {
    *state().lock().expect("rc sink") = Some(State::default());
}

pub(crate) fn begin_pass(pass: usize) {
    with(|s| s.pass = pass);
}

pub(crate) fn event(kind: char, local: Option<u32>) {
    let Some(serial) = crate::witness::anchor::current() else { return };
    with(|s| {
        let window = s.open_windows.last().copied();
        let moves = matches!(kind, 'm' | 'h');
        if moves && (window.is_none() || local.is_none()) {
            return;
        }
        let e = s.open.entry(serial).or_default();
        e.push(kind);
        match local {
            Some(l) => e.push_str(&l.to_string()),
            None => e.push('-'),
        }
        if moves || kind == 's' || (local.is_none() && window.is_some()) {
            e.push_str(&format!("#{}", window.unwrap_or(0)));
        }
        e.push(' ');
    });
}

pub(crate) fn event_at(kind: char, local: Option<u32>, window: u64) {
    let Some(serial) = crate::witness::anchor::current() else { return };
    with(|s| {
        let e = s.open.entry(serial).or_default();
        e.push(kind);
        match local {
            Some(l) => e.push_str(&l.to_string()),
            None => e.push('-'),
        }
        e.push_str(&format!("#{window} "));
    });
}

pub(crate) fn mark(c: char) {
    let Some(serial) = crate::witness::anchor::current() else { return };
    with(|s| {
        let e = s.open.entry(serial).or_default();
        e.push(c);
        e.push(' ');
    });
}

pub(crate) fn mark_at(c: char, anchor: Option<u64>) {
    let Some(serial) = crate::witness::anchor::current() else { return };
    with(|s| {
        let e = s.open.entry(serial).or_default();
        e.push(c);
        if let Some(id) = anchor {
            e.push_str(&format!("#{id}"));
        }
        e.push(' ');
    });
}

pub(crate) fn site_id() -> u64 {
    let mut id = 0;
    with(|s| {
        s.next_window += 1;
        id = s.next_window;
    });
    id
}

pub(crate) fn site_window(id: u64, from: usize, to: usize) {
    let Some(serial) = crate::witness::anchor::current() else { return };
    with(|s| {
        s.window_ids.entry(s.pass).or_default().insert(id, (serial, from, to));
    });
}

pub(crate) fn window_open() -> u64 {
    let mut id = 0;
    with(|s| {
        s.next_window += 1;
        id = s.next_window;
        s.open_windows.push(id);
    });
    id
}

fn close(s: &mut State, id: u64, serial: Option<(u64, usize, usize)>) {
    if let Some(at) = s.open_windows.iter().rposition(|&w| w == id) {
        s.open_windows.truncate(at);
    }
    if let Some(w) = serial {
        s.window_ids.entry(s.pass).or_default().insert(id, w);
    }
}

pub(crate) fn window_dropped(id: u64) {
    with(|s| close(s, id, None));
}

pub(crate) fn frame(serial: u64, name: &str) {
    with(|s| {
        let ev = s.open.remove(&serial).unwrap_or_default();
        s.frames.push((s.pass, serial, name.to_string(), ev.trim_end().to_string()));
    });
}

pub(crate) fn arm(id: u64, from: usize, to: usize) {
    let Some(serial) = crate::witness::anchor::current() else { return };
    with(|s| {
        s.arms.entry(s.pass).or_default().push((serial, from, to));
        close(s, id, Some((serial, from, to)));
    });
}

pub(crate) fn routine(id: u64, from: usize, to: usize) {
    let Some(serial) = crate::witness::anchor::current() else { return };
    with(|s| {
        s.routines.entry(s.pass).or_default().push((serial, from, to));
        close(s, id, Some((serial, from, to)));
    });
}

pub(crate) fn helper(f: u32, sig: &crate::helper_sig::HelperSig) {
    with(|s| {
        s.helpers.entry(s.pass).or_default().push((f, sig.record(), sig.events()));
    });
}

pub(crate) fn drop_layout(f: u32, items: Vec<DropItem>) {
    with(|s| {
        s.layouts.entry(s.pass).or_default().push((f, items));
    });
}

pub(crate) fn drop_layouts(
    layouts: &[(u32, Vec<DropItem>)],
    ship: impl Fn(u32) -> Option<u32>,
    ship_global: impl Fn(u32) -> Option<u32>,
) -> String {
    let pairs = |fs: &[(u32, u32)]| -> Option<Vec<String>> {
        let mut out = vec![fs.len().to_string()];
        for &(off, dec) in fs {
            out.push(off.to_string());
            out.push(ship(dec)?.to_string());
        }
        Some(out)
    };
    let mut tokens = std::collections::BTreeMap::new();
    for (f, items) in layouts {
        let Some(j) = ship(*f) else { continue };
        let code = items.iter().try_fold(Vec::<String>::new(), |mut acc, item| {
            match item {
                DropItem::Field(off, dec) => acc.extend(["1".to_string(), off.to_string(), ship(*dec)?.to_string()]),
                DropItem::Case(tag_off, tag, fs) => {
                    acc.extend(["2".to_string(), tag_off.to_string(), tag.to_string()]);
                    acc.extend(pairs(fs)?);
                }
                DropItem::Elems(stride, fs) => {
                    acc.extend(["3".to_string(), stride.to_string()]);
                    acc.extend(pairs(fs)?);
                }
                DropItem::Side(flag, clear) => {
                    acc.extend(["4".to_string(), ship_global(*flag)?.to_string(), ship(*clear)?.to_string()])
                }
            }
            Some(acc)
        });
        if let Some(code) = code {
            tokens.insert(j, if code.is_empty() { "-".to_string() } else { code.join(",") });
        }
    }
    tokens.into_iter().map(|(j, c)| format!("{j}:{c}")).collect::<Vec<_>>().join(" ")
}

pub(crate) fn release_fn(f: u32) {
    with(|s| {
        s.releases.entry(s.pass).or_default().insert(f);
    });
}

pub(crate) type Taken = (
    Vec<(u64, String, String)>,
    BTreeSet<u32>,
    Vec<(u64, usize, usize)>,
    Vec<(u64, usize, usize)>,
    HashMap<u64, (u64, usize, usize)>,
    Vec<(u32, String, String)>,
    Vec<(u32, Vec<DropItem>)>,
);

pub(crate) fn take(pass: usize) -> Taken {
    let Some(mut s) = state().lock().expect("rc sink").take() else { return Default::default() };
    let frames = s.frames.into_iter().filter(|f| f.0 == pass).map(|(_, k, n, e)| (k, n, e)).collect();
    let mut releases = s.releases.remove(&pass).unwrap_or_default();
    releases.insert(crate::F_DEC_FLAT);
    (
        frames,
        releases,
        s.arms.remove(&pass).unwrap_or_default(),
        s.routines.remove(&pass).unwrap_or_default(),
        s.window_ids.remove(&pass).unwrap_or_default(),
        s.helpers.remove(&pass).unwrap_or_default(),
        s.layouts.remove(&pass).unwrap_or_default(),
    )
}
