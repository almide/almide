//! Where the ownership witness's RC events are in the bytes (#4277): the
//! producer half of the byte check that each recorded `a` (rc_inc) and `d`
//! (release) of a certified frame is a call in the shipped body, on the
//! value the event names, and that the body holds no other.
//!
//! The recorder logs its events per object and renders them per path, away
//! from the instruction (a frame's exit releases are emitted, then recorded).
//! So this sink does not anchor an event to an offset: it records, per frame
//! body, the LIVE `a` / `d` events the recorder logged — each with the local
//! it names, or `-` for a temporary — and, per pass, the function indices
//! the emitter used as releases (every index `dec_fn_of` handed out: the one
//! place a release routine is chosen). `almide-anchor-check` then matches the
//! events against the calls of the shipped body (anchor-check `rc.rs`).
//!
//! The anchor file always carries the `rc` lines, so the structural wall's
//! anchor check (proofs/structural-wall.sh) judges every certified fixture's
//! RC calls on every build.

use std::collections::{BTreeSet, HashMap};
use std::sync::Mutex;

/// What a release routine hands on at its last reference, as the emitter
/// built it (runtime_alloc.rs `emit_drop_shape` / `emit_drop_list` /
/// `emit_drop_entries` / `emit_drop_map_spine`): one item of the anchor
/// file's `droplayouts` line. Offsets are from the block's address; a
/// routine is its emitted function index.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum DropItem {
    /// The word at `offset`, to the release routine.
    Field(u32, u32),
    /// When the word at the tag's offset is the tag: each `(offset, routine)`.
    Case(u32, u32, Vec<(u32, u32)>),
    /// At every place from the payload, `stride` apart, below the payload's
    /// length: each `(offset from the place, routine)`.
    Elems(u32, Vec<(u32, u32)>),
    /// Under the index side table's flag (that global, as emitted): the
    /// block's entry cleared by the routine.
    Side(u32, u32),
}

#[derive(Default)]
struct State {
    pass: usize,
    /// Per open body serial, its events so far.
    open: HashMap<u64, String>,
    /// `(pass, serial, frame name, events)` of every finished frame.
    frames: Vec<(usize, u64, String, String)>,
    /// Per pass, the release routines handed out.
    releases: HashMap<usize, BTreeSet<u32>>,
    /// Per pass, every stdlib arm's instruction window `(serial, from, to)`
    /// in body byte offsets — where RC the arm does inside itself lies.
    arms: HashMap<usize, Vec<(u64, usize, usize)>>,
    /// Per pass, every taken compound routine's window (in-place append,
    /// string building, map edits — `Emitter::routine`).
    routines: HashMap<usize, Vec<(u64, usize, usize)>>,
    /// The windows open right now (innermost last), by id: an `m` logged
    /// while one is open is a move into that arm or routine.
    open_windows: Vec<u64>,
    next_window: u64,
    /// Per pass, each closed window's id and `(serial, from, to)`.
    window_ids: HashMap<usize, HashMap<u64, (u64, usize, usize)>>,
    /// Per pass, every shipped runtime helper that declares an RC signature
    /// (#4278 B1, helper_sig.rs): its emitted function index, its `rc-sig`
    /// record and its body's anchor events.
    helpers: HashMap<usize, Vec<(u32, String, String)>>,
    /// Per pass, each release routine built from a list of slots: its emitted
    /// function index and what it hands on (the `droplayouts` line).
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

/// The recorder logged a live `a` / `d` / `o` / `s` on `local` (`None`: a
/// temporary), or an `m`: the variable's credit moved into the arm or
/// routine whose window is open (`#<window id>`; outside every window an
/// `m` is no RC event and is not logged), or an `h`: a credit moved into the
/// open routine through the pooled hold `local`, a name the checker scopes
/// to that window (the slot holds other values outside it).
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
        // A move names its window; so does a temporary's event logged inside
        // one (the arm or routine may release that temporary in its callee),
        // and an arm's share-out (#4278), held to the `rc_inc` in its arm.
        if moves || kind == 's' || (local.is_none() && window.is_some()) {
            e.push_str(&format!("#{}", window.unwrap_or(0)));
        }
        e.push(' ');
    });
}

/// #4278 B1: an event held to the instruction window `window` names (an
/// [`site_id`] closed by [`site_window`]) — a container slot's replaced
/// occupant (`r`), released inside that window before the slot is stored.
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

/// A branch site of the recorder opens (`(`) or joins (`)`): an event
/// between them happens on some of the site's paths, one outside every site
/// on each path through the frame (the RC check reads one release per path
/// only for the latter).
pub(crate) fn mark(c: char) {
    let Some(serial) = crate::witness::anchor::current() else { return };
    with(|s| {
        let e = s.open.entry(serial).or_default();
        e.push(c);
        e.push(' ');
    });
}

/// `mark`, the site anchored to the window `anchor` names (`<c>#<id>`,
/// rendered `<c>@<if>-<else>`): the wasm `if` and its `else`.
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

/// A fresh id for an `if` site's anchor window, closed by [`site_window`].
/// Not an RC window: nothing is moved into it.
pub(crate) fn site_id() -> u64 {
    let mut id = 0;
    with(|s| {
        s.next_window += 1;
        id = s.next_window;
    });
    id
}

/// The anchored `if` site `id` spans byte offsets `from` (its `if`) to `to`
/// (just past its `else`).
pub(crate) fn site_window(id: u64, from: usize, to: usize) {
    let Some(serial) = crate::witness::anchor::current() else { return };
    with(|s| {
        s.window_ids.entry(s.pass).or_default().insert(id, (serial, from, to));
    });
}

/// An arm's or a compound routine's instruction window opens; the id names
/// it to [`arm`] / [`routine`] / [`window_dropped`] when it closes.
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

/// A routine route that was not taken: its window records nothing.
pub(crate) fn window_dropped(id: u64) {
    with(|s| close(s, id, None));
}

/// The frame whose body is `serial` finished as `name`.
pub(crate) fn frame(serial: u64, name: &str) {
    with(|s| {
        let ev = s.open.remove(&serial).unwrap_or_default();
        s.frames.push((s.pass, serial, name.to_string(), ev.trim_end().to_string()));
    });
}

/// A stdlib arm was emitted into the open body between byte offsets
/// `from` and `to`.
pub(crate) fn arm(id: u64, from: usize, to: usize) {
    let Some(serial) = crate::witness::anchor::current() else { return };
    with(|s| {
        s.arms.entry(s.pass).or_default().push((serial, from, to));
        close(s, id, Some((serial, from, to)));
    });
}

/// A compound routine that does RC inside itself was taken, emitted into
/// the open body between byte offsets `from` and `to`.
pub(crate) fn routine(id: u64, from: usize, to: usize) {
    let Some(serial) = crate::witness::anchor::current() else { return };
    with(|s| {
        s.routines.entry(s.pass).or_default().push((serial, from, to));
        close(s, id, Some((serial, from, to)));
    });
}

/// The runtime helper at emitted index `f` ships with the declared
/// signature `sig` (#4278 B1).
pub(crate) fn helper(f: u32, sig: &crate::helper_sig::HelperSig) {
    with(|s| {
        s.helpers.entry(s.pass).or_default().push((f, sig.record(), sig.events()));
    });
}

/// The release routine at emitted index `f` hands `items` on at its last
/// reference, in that order, and nothing else.
pub(crate) fn drop_layout(f: u32, items: Vec<DropItem>) {
    with(|s| {
        s.layouts.entry(s.pass).or_default().push((f, items));
    });
}

/// The `droplayouts` tokens: per release routine built from a list of slots
/// (`$drop_<shape>`, `$drop_list`, `$drop_entries`, a map's spine, a
/// closure's environment, a cell), `<shipped function index>:<items>`. The
/// items are comma-separated numbers, in the order the routine hands them
/// on at its last reference:
///
/// ```text
/// 1,<offset>,<routine>                         the word at block+offset, to the routine
/// 2,<tag offset>,<tag>,<n>,(<offset>,<routine>)*   under `word at block+tag offset == tag`
/// 3,<stride>,<n>,(<offset>,<routine>)*         at every place of the payload, stride apart
/// 4,<global>,<routine>                         under that global, the index side table's entry cleared
/// ```
///
/// `-` is a routine that hands nothing on. Routines are shipped function
/// indices and the global its shipped index; a routine that did not ship, or
/// that names a routine or a global with no shipped index, has no token.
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

/// `f` was handed out as a release routine.
pub(crate) fn release_fn(f: u32) {
    with(|s| {
        s.releases.entry(s.pass).or_default().insert(f);
    });
}

/// One pass's RC record: its frames `(serial, name, events)`, its release
/// routines, its arm windows and its compound-routine windows, each
/// `(serial, from, to)`, the windows by the id an `m` event names, its
/// signed runtime helpers `(emitted index, rc-sig record, events)`, and its
/// release routines' layouts `(emitted index, what it hands on)`.
pub(crate) type Taken = (
    Vec<(u64, String, String)>,
    BTreeSet<u32>,
    Vec<(u64, usize, usize)>,
    Vec<(u64, usize, usize)>,
    HashMap<u64, (u64, usize, usize)>,
    Vec<(u32, String, String)>,
    Vec<(u32, Vec<DropItem>)>,
);

/// The shipped pass's RC record.
pub(crate) fn take(pass: usize) -> Taken {
    let Some(mut s) = state().lock().expect("rc sink").take() else { return Default::default() };
    let frames = s.frames.into_iter().filter(|f| f.0 == pass).map(|(_, k, n, e)| (k, n, e)).collect();
    // `$dec_flat` is the runtime's own release, in every module whether or
    // not a frame's `dec_fn_of` handed it out: the runtime routines that
    // take a block (`$list_push`, `$bytes_push`, `$str_append`) release
    // through it, and the checker's every-path rule must see that.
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
