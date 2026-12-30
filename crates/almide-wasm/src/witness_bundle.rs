/// One witness: its property, the function it is about, its bytes.
pub struct Record {
    pub property: &'static str,
    pub function: String,
    pub bytes: String,
}

/// The records and the uncertified frames `(function, reason)`.
pub type Witnesses = (Vec<Record>, Vec<(String, String)>);

/// The bundle's `coverage` record (version 8, crates/almide-verify/src/
/// coverage.rs): per defined body of the shipped module, the source
/// functions whose sealed body it is (empty: a body the emitter wrote that
/// is no source function, rendered `*`), and the functions whose body the
/// build pruned.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Coverage {
    pub positions: Vec<Vec<String>>,
    pub unshipped: Vec<String>,
}

/// The witnesses of the build the sinks just recorded. Arm the sinks with
/// [`super::start_collecting`] before the build; `emitted` is the module
/// the structural leg returned (importing `almide.*`), `shipped` its
/// stock-WASI form — the bytes the `names` witness is about. `allow` is an
/// `almide.toml [permissions].allow` list, which narrows what an `effect
/// fn` declares (cert_project.rs `caps_allowed`). Returns the records and
/// the uncertified frames `(function, reason)`, and the coverage of
/// `shipped`. `fmap` is where each defined body of `emitted` ships in
/// `shipped` (`to_wasi_mapped`'s map); `None` when they are one module.
pub fn records(
    emitted: &[u8],
    shipped: &[u8],
    allow: Option<&[String]>,
    fmap: Option<&[Option<u32>]>,
) -> Result<(Witnesses, Coverage), String> {
    let identity;
    let fmap = match fmap {
        Some(m) => m,
        None if emitted == shipped => {
            identity = (0..raw_bodies(emitted)?.len() as u32).map(Some).collect::<Vec<_>>();
            &identity
        }
        None => return Err("no function map from the emitted module to the shipped one".into()),
    };
    records_inner(emitted, shipped, allow, fmap, false).map(|(w, _, c)| (w, c))
}

/// [`records`] plus the ANCHOR file of the shipped pass's bounds and init
/// witnesses (#4011 (d)), the input of `almide-anchor-check`:
///
/// ```text
/// almide-anchors 1
/// alloc <function index of $alloc in the shipped bytes>
/// init <one token per init event: position:ordinal | ->
/// bounds <one token per bounds token: position:ordinal | ->
/// fields <one token per fields event: position:ordinal | ->
/// judges <one token per copy-on-write judge call: position:ordinal | ->
/// holds <one token per list `for` loop's +1 on its subject (#4280)>
/// ```
///
/// followed by the `rcfns` block, the `prims` and `selfhost` lines,
/// `proved <flat release index | -> <free routine index | ->`, `rcnames`,
/// and `droplayouts` (what each release routine hands on: witness_rc.rs
/// `drop_layouts`).
///
/// laid out exactly as the witness texts (`;` between sites / stretches,
/// one token per event). `position` is the defined function's position in
/// the shipped module, `ordinal` the instruction's index in its body; `-`
/// is an event no instruction carries (a kill) or one in a body that did not
/// ship. `fmap` is `to_wasi_mapped`'s map: per defined function of
/// `emitted`, its position in `shipped` (`None`: pruned).
pub fn records_with_anchors(
    emitted: &[u8],
    shipped: &[u8],
    allow: Option<&[String]>,
    fmap: &[Option<u32>],
) -> Result<(Witnesses, String, Coverage), String> {
    records_inner(emitted, shipped, allow, fmap, true)
}

fn records_inner(
    emitted: &[u8],
    shipped: &[u8],
    allow: Option<&[String]>,
    fmap: &[Option<u32>],
    anchors: bool,
) -> Result<(Witnesses, String, Coverage), String> {
    let (pass, frames) = super::take_shipped().ok_or("no shipped pass recorded")?;
    let modes = super::take_modes();
    let bounds = super::take_bounds();
    let init = super::take_init();
    let fields = super::take_fields();
    let fields_anchors = super::fields::take_anchors();
    let bounds_anchors = super::bounds::take_anchors();
    let judge_anchors = super::bounds::take_judges();
    let hold_anchors = super::bounds::take_holds();
    let [swap_anchors, copy_anchors, shift_anchors] = super::bounds::take_runs();
    let prim_anchors = super::bounds::take_prims();
    let heap_params = super::bounds::take_heaps();
    let (rc_frames, rc_releases, rc_arms, rc_routines, rc_window_ids, rc_helpers, rc_layouts) = super::rc::take(pass);
    let init_anchors = super::init::take_anchors();
    let super::anchor::Sealed { sealed: seals, remaps, renames, names: body_names } = super::anchor::take_all();
    let init_renames = renames.clone();
    let decls = super::decls::take_for(emitted).ok_or("no declaration table for the shipped module")?;

    let mut records = Vec::new();
    let mut uncertified = Vec::new();
    let certified_names: std::collections::HashSet<String> = frames
        .iter()
        .filter(|(_, c)| !c.starts_with('!'))
        .map(|(n, _)| n.clone())
        .collect();
    for (name, cert) in frames {
        match cert.strip_prefix(super::DECLINE_PREFIX) {
            Some(reason) => uncertified.push((name, reason.trim().to_string())),
            None if cert.starts_with('!') => uncertified.push((name, cert.trim().to_string())),
            None => records.push(Record { property: "ownership", function: name, bytes: cert }),
        }
    }
    if let Some((_, w)) = modes.into_iter().find(|(p, _)| *p == pass) {
        records.push(Record { property: "call-modes", function: "(program)".into(), bytes: w });
    }
    for (f, record, _) in &rc_helpers {
        records.push(Record { property: "rc-sig", function: format!("${f}"), bytes: record.clone() });
    }
    let pick = |v: Vec<(usize, String)>| v.into_iter().find(|(p, _)| *p == pass).map(|(_, w)| w).unwrap_or_default();
    let (anchored, anchored_map) = if decls.stubs.is_empty() {
        (emitted, fmap.to_vec())
    } else {
        let ei = cp::function_imports(emitted).map_err(|e| format!("imports: {e}"))?;
        (decls.pre_declare.as_slice(), pre_declare_map(&decls.pre_declare, &decls.stubs, ei, fmap)?)
    };
    let coverage = coverage(anchored, &anchored_map, shipped, &seals, &body_names, pass)?;
    let locate = match anchors {
        true => Some(Locator::new(anchored, shipped, seals, (remaps, renames), &anchored_map)?),
        false => None,
    };
    let paired = |events: Vec<(usize, String)>, places: Vec<(usize, String)>| {
        let (events, places) = (pick(events), pick(places));
        match &locate {
            Some(l) => l.shipped_groups(&events, &places),
            None => (events, places),
        }
    };
    let (init, init_anchors) = paired(init, init_anchors);
    let (bounds, bounds_anchors) = (pick(bounds), pick(bounds_anchors));
    let (bounds, bounds_anchors) = match &locate {
        Some(l) => l.shipped_events(&bounds, &bounds_anchors),
        None => (bounds, bounds_anchors),
    };
    let (fields, fields_anchors) = paired(fields, fields_anchors);
    let anchor_file = match &locate {
        None => String::new(),
        Some(locate) => {
    format!(
        "almide-anchors 1\nalloc {}\ninit {}\nbounds {}\nfields {}\njudges {}\nholds {}\n",
        {
            let ei = cp::function_imports(emitted).map_err(|e| format!("imports: {e}"))?;
            let d = (post_declare(crate::F_ALLOC, &decls.stubs, ei) - ei) as usize;
            match fmap.get(d).copied().flatten() {
                Some(j) => (j + cp::function_imports(shipped).map_err(|e| format!("imports: {e}"))?).to_string(),
                None => "-".to_string(),
            }
        },
        locate.text(&init_anchors)?,
        locate.text(&bounds_anchors)?,
        locate.text(&fields_anchors)?,
        locate.text(&locate.live(&pick(judge_anchors)))?,
        locate.text(&locate.live(&pick(hold_anchors)))?,
    ) + &rc_lines(locate, emitted, shipped, fmap, &frames_certified(&rc_frames, &certified_names), &rc_releases, RcRecords { arms: &rc_arms, routines: &rc_routines, window_ids: &rc_window_ids, helpers: &rc_helpers, stubs: &decls.stubs })?
        + &format!("swaps {}\n", locate.text(&locate.live(&pick(swap_anchors)))?)
        + &format!("copies {}\n", locate.text(&locate.live(&pick(copy_anchors)))?)
        + &format!("shifts {}\n", locate.text(&locate.live(&pick(shift_anchors)))?)
        + &format!("prims {}\n", locate.text(&locate.live(&pick(prim_anchors)))?)
        + &format!("selfhost {}\n", locate.heaps(&pick(heap_params)))
        + &{
            let (ei, si) = (
                cp::function_imports(emitted).map_err(|e| format!("imports: {e}"))?,
                cp::function_imports(shipped).map_err(|e| format!("imports: {e}"))?,
            );
            let ship = |f: u32| {
                post_declare(f, &decls.stubs, ei)
                    .checked_sub(ei)
                    .and_then(|d| fmap.get(d as usize).copied().flatten())
                    .map_or("-".to_string(), |j| (j + si).to_string())
            };
            format!("proved {} {}\n", ship(crate::F_DEC_FLAT), ship(crate::F_FREE))
        }
        + &format!("rcnames {}\n", rc_names(locate, &rc_frames, &records))
        + &{
            let (ei, si) = (
                cp::function_imports(emitted).map_err(|e| format!("imports: {e}"))?,
                cp::function_imports(shipped).map_err(|e| format!("imports: {e}"))?,
            );
            let ship = |f: u32| {
                post_declare(f, &decls.stubs, ei)
                    .checked_sub(ei)
                    .and_then(|d| fmap.get(d as usize).copied().flatten())
                    .map(|j| j + si)
            };
            let mut globals = locate.globals.clone();
            let (em, sh) = (bodies(emitted)?, bodies(shipped)?);
            for (f, items) in &rc_layouts {
                if !items.iter().any(|it| matches!(it, super::rc::DropItem::Side(..))) {
                    continue;
                }
                let paired = post_declare(*f, &decls.stubs, ei).checked_sub(ei).and_then(|i| {
                    let j = fmap.get(i as usize).copied().flatten()?;
                    Some((em.get(i as usize)?, sh.get(j as usize)?))
                });
                if let Some(((eraw, _), (sraw, _))) = paired {
                    let _ = align(eraw, sraw, &mut globals);
                }
            }
            format!("droplayouts {}\n", super::rc::drop_layouts(&rc_layouts, ship, |g| globals.get(&g).copied()))
        }
        }
    };
    records.push(Record { property: "bounds", function: "(program)".into(), bytes: bounds });
    let i = crate::used_locals::rename_init(&init, &init_anchors, &init_renames);
    records.push(Record { property: "init", function: "(program)".into(), bytes: i });
    records.push(Record { property: "fields", function: "(program)".into(), bytes: fields });
    use crate::cert_project as cp;
    let named = cp::decl_names(&decls).map_err(|e| format!("decls: {e}"))?;
    let (shipped_imports, emitted_imports) =
        (cp::function_imports(shipped).map_err(|e| format!("imports: {e}"))?, cp::function_imports(emitted).map_err(|e| format!("imports: {e}"))?);
    let label = |i: u32| match i.checked_sub(shipped_imports).and_then(|d| named.get(&(d + emitted_imports))) {
        Some(n) => format!("locals:{n}"),
        _ => format!("locals:func[{i}]"),
    };
    for (function, bytes) in cp::names(shipped, &label).map_err(|e| format!("names: {e}"))? {
        records.push(Record { property: "names", function, bytes });
    }
    let (flat, graph) = cp::caps_allowed(&decls, allow).map_err(|e| format!("caps: {e}"))?;
    for (function, bytes) in flat {
        records.push(Record { property: "caps", function, bytes });
    }
    records.push(Record { property: "caps-transitive", function: "(program)".into(), bytes: graph });
    Ok(((records, uncertified), anchor_file, coverage))
}

fn coverage(
    anchored: &[u8],
    map: &[Option<u32>],
    shipped: &[u8],
    seals: &std::collections::HashMap<u64, u64>,
    names: &std::collections::HashMap<u64, (usize, String)>,
    pass: usize,
) -> Result<Coverage, String> {
    let bodies = raw_bodies(anchored)?;
    if map.len() != bodies.len() {
        return Err(format!("coverage: the function map has {} rows for {} emitted bodies", map.len(), bodies.len()));
    }
    let mut by_digest: std::collections::HashMap<u64, Vec<usize>> = std::collections::HashMap::new();
    for (i, raw) in bodies.iter().enumerate() {
        by_digest.entry(super::anchor::body_digest(raw)).or_default().push(i);
    }
    let mut cov = Coverage { positions: vec![Vec::new(); raw_bodies(shipped)?.len()], unshipped: Vec::new() };
    let mut named: Vec<(&u64, &String)> = names.iter().filter(|(_, (p, _))| *p == pass).map(|(k, (_, n))| (k, n)).collect();
    named.sort();
    for (k, name) in named {
        let name = one_line(name);
        let at = seals.get(k).and_then(|d| by_digest.get(d)).map(Vec::as_slice).unwrap_or_default();
        let ships: Vec<u32> = at.iter().filter_map(|&i| map[i]).collect();
        if ships.is_empty() {
            if !cov.unshipped.contains(&name) {
                cov.unshipped.push(name);
            }
            continue;
        }
        for j in ships {
            let slot = cov.positions.get_mut(j as usize).ok_or_else(|| format!("coverage: body ships at {j}, past the shipped bodies"))?;
            if !slot.contains(&name) {
                slot.push(name.clone());
            }
        }
    }
    let placed: std::collections::HashSet<String> = cov.positions.iter().flatten().cloned().collect();
    cov.unshipped.retain(|n| !placed.contains(n));
    Ok(cov)
}

fn raw_bodies(bytes: &[u8]) -> Result<Vec<Vec<u8>>, String> {
    let mut out = Vec::new();
    for payload in wasmparser::Parser::new(0).parse_all(bytes) {
        if let wasmparser::Payload::CodeSectionEntry(body) = payload.map_err(|e| e.to_string())? {
            let range = body.range();
            out.push(bytes[range.start as usize..range.end as usize].to_vec());
        }
    }
    Ok(out)
}

fn rc_names(locate: &Locator, frames: &[(u64, String, String)], records: &[Record]) -> String {
    let mut seen = std::collections::HashSet::new();
    records
        .iter()
        .filter(|r| r.property == "ownership" && seen.insert(r.function.as_str()))
        .filter_map(|r| {
            let mine: Vec<u64> = frames.iter().filter(|(_, n, _)| *n == r.function).map(|(k, _, _)| *k).collect();
            if mine.is_empty() {
                return None;
            }
            let name = one_line(&r.function);
            Some(match mine.iter().find_map(|k| locate.position(*k)) {
                Some(j) => format!("{j}:{name}"),
                None => format!("-:{name}"),
            })
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn frames_certified(frames: &[(u64, String, String)], names: &std::collections::HashSet<String>) -> Vec<(u64, String)> {
    frames.iter().filter(|(_, n, _)| names.contains(n)).map(|(k, _, e)| (*k, e.clone())).collect()
}

struct RcRecords<'w> {
    arms: &'w [(u64, usize, usize)],
    routines: &'w [(u64, usize, usize)],
    window_ids: &'w std::collections::HashMap<u64, (u64, usize, usize)>,
    helpers: &'w [(u32, String, String)],
    stubs: &'w [u32],
}

fn pre_declare_map(pre: &[u8], stubs: &[u32], ei: u32, fmap: &[Option<u32>]) -> Result<Vec<Option<u32>>, String> {
    use crate::cert_project as cp;
    let base = cp::function_imports(pre).map_err(|e| format!("imports: {e}"))?;
    let n = bodies(pre)?.len() as u32;
    Ok((0..n)
        .map(|i| {
            let f = base + i;
            if stubs.contains(&f) {
                return None;
            }
            fmap.get((post_declare(f, stubs, ei) - ei) as usize).copied().flatten()
        })
        .collect())
}

fn post_declare(f: u32, stubs: &[u32], ei: u32) -> u32 {
    crate::imports::remap_index(f, stubs, ei.saturating_sub(stubs.len() as u32))
}

fn rc_lines(
    locate: &Locator,
    emitted: &[u8],
    shipped: &[u8],
    fmap: &[Option<u32>],
    frames: &[(u64, String)],
    releases: &std::collections::BTreeSet<u32>,
    records: RcRecords<'_>,
) -> Result<String, String> {
    let RcRecords { arms, routines, window_ids, helpers, stubs } = records;
    use crate::cert_project as cp;
    let (ei, si) = (
        cp::function_imports(emitted).map_err(|e| format!("imports: {e}"))?,
        cp::function_imports(shipped).map_err(|e| format!("imports: {e}"))?,
    );
    let ship = |f: u32| post_declare(f, stubs, ei).checked_sub(ei).and_then(|d| fmap.get(d as usize).copied().flatten()).map(|j| j + si);
    let inc = ship(crate::F_INC).map_or("-".to_string(), |i| i.to_string());
    let decs: Vec<String> = releases.iter().filter_map(|&f| ship(f)).map(|i| i.to_string()).collect();
    let placed = |t: &str| -> Result<Option<String>, String> {
        let Some((m, id)) = t.split_once('#') else { return Ok(Some(t.to_string())) };
        let at = match id.parse::<u64>().ok().and_then(|id| window_ids.get(&id)) {
            Some(&(wk, a, b)) => locate.window(wk, a, b)?,
            None => None,
        };
        Ok(match (at, m) {
            (Some((_, x, y)), _) => Some(format!("{m}@{x}-{y}")),
            (None, "(" | "|") => Some(m.to_string()),
            (None, m) if m.starts_with('w') => Some(format!("{m}@?")),
            (None, _) => None,
        })
    };
    let mut rc: Vec<String> = Vec::new();
    for (k, ev) in frames {
        let Some(j) = locate.position(*k) else { continue };
        let mut tokens: Vec<String> = Vec::new();
        for t in ev.split_whitespace() {
            tokens.extend(placed(&locate.shipped_holder(*k, t))?);
        }
        rc.push(format!("{j}|{}", tokens.join(" ")));
    }
    let mut signed: Vec<String> = Vec::new();
    for (f, _, ev) in helpers {
        if let Some(j) = ship(*f) {
            let pos = j - si;
            rc.push(format!("{pos}|{ev}"));
            signed.push(format!("{pos}:${f}"));
        }
    }
    let windows = |w: &[(u64, usize, usize)]| -> Result<String, String> {
        let mut out: Vec<String> = Vec::new();
        for &(k, a, b) in w {
            out.extend(locate.window(k, a, b)?.map(|(j, x, y)| format!("{j}:{x}-{y}")));
        }
        Ok(out.join(" "))
    };
    Ok(format!(
        "rcfns {inc} {}\nrc {}\nrcarms {}\nrcroutines {}\nrchelpers {}\n",
        decs.join(" "),
        rc.join(";"),
        windows(arms)?,
        windows(routines)?,
        signed.join(" ")
    ))
}

struct Locator {
    pos: std::collections::HashMap<u64, usize>,
    ends: Vec<Vec<usize>>,
    ships_at: Vec<Option<u32>>,
    ords: std::collections::HashMap<usize, Vec<usize>>,
    globals: std::collections::HashMap<u32, u32>,
    remaps: std::collections::HashMap<u64, std::collections::HashMap<usize, usize>>,
    renames: std::collections::HashMap<u64, std::collections::HashMap<u32, u32>>,
}

fn align(emitted: &[u8], shipped: &[u8], globals: &mut std::collections::HashMap<u32, u32>) -> Result<Vec<usize>, String> {
    use std::mem::discriminant;
    fn ops(b: &[u8]) -> Result<Vec<wasmparser::Operator<'_>>, String> {
        let body = wasmparser::FunctionBody::new(wasmparser::BinaryReader::new(b, 0));
        body.get_operators_reader().map_err(|e| e.to_string())?.into_iter().collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
    }
    let (e, sh) = (ops(emitted)?, ops(shipped)?);
    let mut out = Vec::with_capacity(e.len());
    let mut j = 0;
    for op in &e {
        let unreachable = matches!(op, wasmparser::Operator::Unreachable);
        while j < sh.len() && discriminant(&sh[j]) != discriminant(op) && unreachable {
            j += 1;
        }
        if j >= sh.len() || discriminant(&sh[j]) != discriminant(op) {
            return Err(format!("anchors: an emitted instruction ({op:?}) has no counterpart in the shipped body"));
        }
        use wasmparser::Operator::{GlobalGet, GlobalSet};
        match (op, &sh[j]) {
            (GlobalGet { global_index: a }, GlobalGet { global_index: b }) | (GlobalSet { global_index: a }, GlobalSet { global_index: b }) => {
                globals.insert(*a, *b);
            }
            _ => {}
        }
        out.push(j);
        j += 1;
    }
    if j != sh.len() {
        return Err("anchors: the shipped body has instructions past the emitted one's".into());
    }
    Ok(out)
}

type Rewrites = (
    std::collections::HashMap<u64, std::collections::HashMap<usize, usize>>,
    std::collections::HashMap<u64, std::collections::HashMap<u32, u32>>,
);

type Body = (Vec<u8>, Vec<usize>);

fn bodies(bytes: &[u8]) -> Result<Vec<Body>, String> {
    let mut out = Vec::new();
    for payload in wasmparser::Parser::new(0).parse_all(bytes) {
        if let wasmparser::Payload::CodeSectionEntry(body) = payload.map_err(|e| e.to_string())? {
            let range = body.range();
            let (start, end) = (range.start as usize, range.end as usize);
            let mut r = body.get_operators_reader().map_err(|e| e.to_string())?;
            let mut ends = Vec::new();
            while !r.eof() {
                r.read().map_err(|e| e.to_string())?;
                ends.push(r.original_position() as usize - start);
            }
            out.push((bytes[start..end].to_vec(), ends));
        }
    }
    Ok(out)
}

impl Locator {
    fn new(
        emitted: &[u8],
        shipped: &[u8],
        seals: std::collections::HashMap<u64, u64>,
        (remaps, renames): Rewrites,
        fmap: &[Option<u32>],
    ) -> Result<Self, String> {
        let em = bodies(emitted)?;
        let sh = bodies(shipped)?;
        let mut by_digest = std::collections::HashMap::new();
        for (i, (raw, _)) in em.iter().enumerate() {
            by_digest.entry(super::anchor::body_digest(raw)).or_insert(i);
        }
        let pos: std::collections::HashMap<u64, usize> = seals.into_iter().filter_map(|(k, d)| by_digest.get(&d).map(|&i| (k, i))).collect();
        if fmap.len() != em.len() {
            return Err(format!("anchors: the function map has {} rows for {} emitted bodies", fmap.len(), em.len()));
        }
        let mut ords = std::collections::HashMap::new();
        let mut globals = std::collections::HashMap::new();
        for &i in pos.values() {
            if ords.contains_key(&i) {
                continue;
            }
            if let Some(j) = fmap[i] {
                let (sraw, _) = sh.get(j as usize).ok_or_else(|| format!("anchors: emitted body {i} ships at {j}, past the shipped bodies"))?;
                ords.insert(i, align(&em[i].0, sraw, &mut globals)?);
            }
        }
        Ok(Locator { pos, ends: em.into_iter().map(|(_, e)| e).collect(), ships_at: fmap.to_vec(), ords, globals, remaps, renames })
    }

    fn window(&self, serial: u64, from: usize, to: usize) -> Result<Option<(u32, usize, usize)>, String> {
        let Some(&i) = self.pos.get(&serial) else { return Ok(None) };
        let Some(j) = self.ships_at[i] else { return Ok(None) };
        let lost = |end: &str, off: usize| format!("anchors: a window of shipped body {j} {end} at byte {off}, which no instruction of the rewritten body stands for");
        let start = self.remap_start(serial, from).ok_or_else(|| lost("starts", from))?;
        let stop = self.remap(serial, to).ok_or_else(|| lost("ends", to))?;
        let ends = &self.ends[i];
        let (Some(first), Some(last)) = (ends.iter().position(|&e| e > start), ends.iter().rposition(|&e| e <= stop)) else { return Ok(None) };
        let Some(ords) = self.ords.get(&i) else { return Ok(None) };
        Ok((first <= last).then(|| (j, ords[first], ords[last])))
    }

    fn remap_start(&self, serial: u64, off: usize) -> Option<usize> {
        match self.remaps.get(&serial) {
            Some(m) => m.iter().filter(|&(&from, _)| from <= off).max_by_key(|&(&from, _)| from).map(|(_, &to)| to),
            None => Some(off),
        }
    }

    fn shipped_holder(&self, serial: u64, t: &str) -> String {
        const GLOBAL_HOLDER: u32 = 0xC000_0000;
        const CELL_HOLDER: u32 = 0xA000_0000;
        let local = |l: u32| self.renames.get(&serial).and_then(|r| r.get(&l)).copied();
        let kind = &t[..1];
        let (num, rest) = t[1..].split_at(t[1..].find(['#', '@']).unwrap_or(t.len() - 1));
        match num.parse::<u32>() {
            Ok(v) if v & 0xF000_0000 == GLOBAL_HOLDER => match self.globals.get(&(v & !GLOBAL_HOLDER)) {
                Some(g) => format!("{kind}{}{rest}", GLOBAL_HOLDER | g),
                None => t.to_string(),
            },
            Ok(v) if v & 0xF000_0000 == CELL_HOLDER => match local(v & !CELL_HOLDER) {
                Some(l) => format!("{kind}{}{rest}", CELL_HOLDER | l),
                None => t.to_string(),
            },
            Ok(v) => match local(v) {
                Some(l) => format!("{kind}{l}{rest}"),
                None => t.to_string(),
            },
            Err(_) => t.to_string(),
        }
    }

    fn heaps(&self, w: &str) -> String {
        w.split_whitespace()
            .filter_map(|t| {
                let (k, ps) = t.split_once(':')?;
                Some(format!("{}:{ps}", self.position(k.parse().ok()?)?))
            })
            .collect::<Vec<_>>()
            .join(" ")
    }

    fn position(&self, serial: u64) -> Option<u32> {
        self.pos.get(&serial).and_then(|&i| self.ships_at[i])
    }

    fn remap(&self, serial: u64, off: usize) -> Option<usize> {
        match self.remaps.get(&serial) {
            Some(m) => m.get(&off).copied(),
            None => Some(off),
        }
    }

    fn token(&self, t: &str) -> String {
        let Some((k, off)) = t.split_once('@') else { return "-".to_string() };
        let (Ok(k), Ok(off)) = (k.parse::<u64>(), off.parse::<usize>()) else { return "?".to_string() };
        let Some(off) = self.remap(k, off) else { return "?".to_string() };
        let Some(&i) = self.pos.get(&k) else { return "-".to_string() };
        let Some(j) = self.ships_at[i] else { return "-".to_string() };
        match self.ends[i].iter().position(|&e| e == off) {
            Some(o) => format!("{j}:{}", self.ords[&i][o]),
            None => "?".to_string(),
        }
    }

    fn pruned(&self, t: &str) -> bool {
        let serial = t.split_once('@').and_then(|(k, _)| k.parse::<u64>().ok());
        serial.and_then(|k| self.pos.get(&k)).is_some_and(|&i| self.ships_at[i].is_none())
    }

    fn live(&self, w: &str) -> String {
        w.split_whitespace().filter(|t| !self.pruned(t)).collect::<Vec<_>>().join(" ")
    }

    fn shipped_groups(&self, events: &str, places: &str) -> (String, String) {
        if events.split(';').count() != places.split(';').count() {
            return (events.to_string(), places.to_string());
        }
        let gone = |g: &str| {
            let mut placed = g.split_whitespace().filter(|t| *t != "-").peekable();
            placed.peek().is_some() && placed.all(|t| self.pruned(t))
        };
        unzip_groups(events.split(';').zip(places.split(';')).filter(|(_, g)| !gone(g)).map(|(e, g)| (e.to_string(), g.to_string())))
    }

    fn shipped_events(&self, events: &str, places: &str) -> (String, String) {
        let sizes = |w: &str| w.split(';').map(|g| g.split_whitespace().count()).collect::<Vec<_>>();
        if sizes(events) != sizes(places) {
            return (events.to_string(), places.to_string());
        }
        unzip_groups(events.split(';').zip(places.split(';')).filter_map(|(e, g)| {
            let kept: Vec<(&str, &str)> = e.split_whitespace().zip(g.split_whitespace()).filter(|(_, t)| !self.pruned(t)).collect();
            let placed = kept.iter().any(|(_, t)| *t != "-") || !g.contains('@');
            let side = |f: fn(&(&str, &str)) -> String| kept.iter().map(f).collect::<Vec<_>>().join(" ");
            placed.then(|| (side(|k| k.0.to_string()), side(|k| k.1.to_string())))
        }))
    }

    fn text(&self, w: &str) -> Result<String, String> {
        Ok(w.split(';')
            .map(|g| g.split_whitespace().map(|t| self.token(t)).collect::<Vec<_>>().join(" "))
            .collect::<Vec<_>>()
            .join(";"))
    }
}

fn unzip_groups(groups: impl Iterator<Item = (String, String)>) -> (String, String) {
    let (events, places): (Vec<String>, Vec<String>) = groups.unzip();
    (events.join(";"), places.join(";"))
}

fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The bundle text. `artifact` is `(sha256 hex, path)` of the shipped file
/// the witnesses describe: present, the bundle is version 2 and
/// almide-verify recomputes the digest from that file and rejects a
/// mismatch; absent, version 1. A bundle whose ownership witness carries an
/// arm share-out `s` (#4278) is version 3 either way; one whose ownership
/// (or helper) lines carry a region reclaim `w` (#1961, certificate format
/// v9) is version 6; one whose lines nest a branch inside a branch arm
/// (certificate format v10) is version 7.
pub fn render(
    producer: &str,
    source: &str,
    artifact: Option<(&str, &str)>,
    records: &[Record],
    uncertified: &[(String, String)],
    coverage: Option<&Coverage>,
) -> String {
    let share_out = records.iter().any(|r| r.property == "ownership" && r.bytes.contains(['s', 'S']));
    let helper_sig = records.iter().any(|r| r.property == "rc-sig");
    let reclaim = records
        .iter()
        .any(|r| (r.property == "ownership" || r.property == "rc-sig") && r.bytes.contains(['w', 'W']));
    let nested = records
        .iter()
        .any(|r| (r.property == "ownership" || r.property == "rc-sig") && nests_branches(&r.bytes));
    let late = if coverage.is_some() { Some(8) } else if nested { Some(7) } else if reclaim { Some(6) } else { None };
    let mut out = match (artifact, share_out, helper_sig) {
        (None, false, false) if late.is_none() => {
            format!("almide-certificate-bundle 1\nproducer {}\nsource {}\n", one_line(producer), one_line(source))
        }
        (None, _, sig) => format!(
            "almide-certificate-bundle {}\nproducer {}\nsource {}\n",
            late.unwrap_or(if sig { 4 } else { 3 }),
            one_line(producer),
            one_line(source)
        ),
        (Some((hex, path)), _, _) => format!(
            "almide-certificate-bundle {}\nproducer {}\nsource {}\nartifact sha256 {hex} {}\n",
            late.unwrap_or(if helper_sig { 4 } else if share_out { 3 } else { 2 }),
            one_line(producer),
            one_line(source),
            one_line(path)
        ),
    };
    for r in records {
        out.push_str(&format!("witness {} {} {}\n{}\n", r.property, r.bytes.len(), one_line(&r.function), r.bytes));
    }
    for (f, reason) in uncertified {
        out.push_str(&format!("uncertified {} {}\n", one_line(f), one_line(reason)));
    }
    if let Some(c) = coverage {
        out.push_str(&format!("coverage {} {}\n", c.positions.len(), c.unshipped.len()));
        for names in &c.positions {
            out.push_str(&if names.is_empty() { "*".to_string() } else { names.join("\t") });
            out.push('\n');
        }
        for n in &c.unshipped {
            out.push_str(n);
            out.push('\n');
        }
    }
    out
}

fn nests_branches(witness: &str) -> bool {
    let mut depth = 0u32;
    witness.chars().any(|c| {
        match c {
            '{' => depth += 1,
            '}' => depth = depth.saturating_sub(1),
            '\n' => depth = 0,
            _ => {}
        }
        depth > 1
    })
}
