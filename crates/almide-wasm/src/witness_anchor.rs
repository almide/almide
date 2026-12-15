use std::collections::HashMap;
use std::sync::Mutex;

#[derive(Default)]
struct State {
    serial: u64,
    open: Vec<u64>,
    sealed: HashMap<u64, u64>,
    remaps: HashMap<u64, HashMap<usize, usize>>,
    renames: HashMap<u64, HashMap<u32, u32>>,
    pass: usize,
    names: HashMap<u64, (usize, String)>,
}

fn state() -> &'static Mutex<Option<State>> {
    use std::sync::OnceLock;
    static S: OnceLock<Mutex<Option<State>>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(None))
}

pub(crate) fn start() {
    *state().lock().expect("anchor sink") = Some(State::default());
}

pub(crate) fn begin_fn() -> u64 {
    match state().lock().expect("anchor sink").as_mut() {
        Some(s) => {
            s.serial += 1;
            s.open.push(s.serial);
            s.serial
        }
        None => 0,
    }
}

pub(crate) fn begin_pass(pass: usize) {
    if let Some(s) = state().lock().expect("anchor sink").as_mut() {
        s.pass = pass;
    }
}

pub(crate) fn name(k: u64, name: &str) {
    if let Some(s) = state().lock().expect("anchor sink").as_mut() {
        let pass = s.pass;
        s.names.insert(k, (pass, name.to_string()));
    }
}

pub(crate) fn at(f: &wasm_encoder::Function) -> String {
    at_back(f, 0)
}

pub(crate) fn at_back(f: &wasm_encoder::Function, back: usize) -> String {
    match state()
        .lock()
        .expect("anchor sink")
        .as_ref()
        .and_then(|s| s.open.last().copied())
    {
        Some(k) => format!("{k}@{}", f.byte_len() - back),
        None => "-".to_string(),
    }
}

pub(crate) fn current() -> Option<u64> {
    state().lock().expect("anchor sink").as_ref().and_then(|s| s.open.last().copied())
}

/// The digest of a body's bytes (without the size prefix).
pub fn body_digest(raw: &[u8]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    raw.hash(&mut h);
    h.finish()
}

pub(crate) fn seal(k: u64, f: &wasm_encoder::Function) {
    let mut g = state().lock().expect("anchor sink");
    let Some(s) = g.as_mut() else { return };
    let Some(at) = s.open.iter().rposition(|&x| x == k) else {
        return;
    };
    s.open.truncate(at);
    let mut v = Vec::new();
    wasm_encoder::Encode::encode(f, &mut v);
    let skip = v.iter().position(|b| b & 0x80 == 0).map_or(0, |i| i + 1);
    s.sealed.insert(k, body_digest(&v[skip..]));
}

fn encoded(f: &wasm_encoder::Function) -> Vec<u8> {
    let mut v = Vec::new();
    wasm_encoder::Encode::encode(f, &mut v);
    let skip = v.iter().position(|b| b & 0x80 == 0).map_or(0, |i| i + 1);
    v.split_off(skip)
}

fn first_offset(raw: &[u8]) -> Option<usize> {
    let body = wasmparser::FunctionBody::new(wasmparser::BinaryReader::new(raw, 0));
    Some(body.get_operators_reader().ok()?.original_position() as usize)
}

fn ends(raw: &[u8]) -> Option<Vec<usize>> {
    let body = wasmparser::FunctionBody::new(wasmparser::BinaryReader::new(raw, 0));
    let mut r = body.get_operators_reader().ok()?;
    let mut out = Vec::new();
    while !r.eof() {
        r.read().ok()?;
        out.push(r.original_position() as usize);
    }
    Some(out)
}

pub(crate) fn retarget(old: &wasm_encoder::Function, new: &wasm_encoder::Function, origin: &[u32], renames: Option<&HashMap<u32, u32>>) {
    let mut g = state().lock().expect("anchor sink");
    let Some(s) = g.as_mut() else { return };
    let (ro, rn) = (encoded(old), encoded(new));
    let d = body_digest(&ro);
    let serials: Vec<u64> = s.sealed.iter().filter(|&(_, &v)| v == d).map(|(&k, _)| k).collect();
    if serials.is_empty() {
        return;
    }
    let (Some(eo), Some(en)) = (ends(&ro), ends(&rn)) else { return };
    let mut map = HashMap::new();
    if let (Some(so), Some(sn)) = (first_offset(&ro), first_offset(&rn)) {
        map.insert(so, sn);
    }
    for (n, &o) in origin.iter().enumerate() {
        if let (Some(&from), Some(&to)) = (eo.get(o as usize), en.get(n)) {
            map.insert(from, to);
        }
    }
    let dn = body_digest(&rn);
    for k in serials {
        s.sealed.insert(k, dn);
        let through = match s.remaps.remove(&k) {
            Some(first) => first.into_iter().filter_map(|(from, mid)| Some((from, *map.get(&mid)?))).collect(),
            None => map.clone(),
        };
        s.remaps.insert(k, through);
        if let Some(r) = renames {
            s.renames.insert(k, r.clone());
        }
    }
}

#[derive(Default)]
pub(crate) struct Sealed {
    pub(crate) sealed: HashMap<u64, u64>,
    pub(crate) remaps: HashMap<u64, HashMap<usize, usize>>,
    pub(crate) renames: HashMap<u64, HashMap<u32, u32>>,
    pub(crate) names: HashMap<u64, (usize, String)>,
}

pub(crate) fn take_all() -> Sealed {
    state()
        .lock()
        .expect("anchor sink")
        .take()
        .map(|s| Sealed { sealed: s.sealed, remaps: s.remaps, renames: s.renames, names: s.names })
        .unwrap_or_default()
}

/// The sealed bodies, `serial -> digest`.
pub fn take() -> HashMap<u64, u64> {
    take_all().sealed
}
