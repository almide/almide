//! The structural leg's certificate BUNDLE: every witness one build's
//! shipped pass recorded, in the format `almide-verify bundle` reads
//! (crates/almide-verify/src/bundle.rs). One producer for both callers —
//! `almide verify` (src/cli/verify.rs) and the corpus sweep's
//! `examples/emit_structural_bundle.rs` — so the bundle a user verifies is
//! the bundle proofs/structural-wall.sh judges.
//!
//! The witnesses, for the pass that shipped:
//! - `ownership`, one per frame (witness.rs), and an `uncertified` record for
//!   every declined frame;
//! - `call-modes`, the program's call-mode witness (witness_modes.rs);
//! - `bounds`, every `xs[i]` / `b[i]` access with the check before it
//!   (witness_bounds.rs, #4005);
//! - `init`, every construction site the emitter fills itself — the
//!   allocation and the slot stores that initialize it (witness_init.rs,
//!   #4013);
//! - `fields`, every record / tuple / variant construction site and field
//!   access, held to the kind's layout (witness_fields.rs, #4279);
//! - `names`, over the stock-WASI bytes the build ships: `(module:<space>)`
//!   per shared index space, `locals:<fn>` per function (cert_project.rs);
//! - `caps` per source-declared function and one `caps-transitive` call
//!   graph `(program)`, over the structural module (cert_project.rs).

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
    let prim_anchors = super::bounds::take_prims();
    let heap_params = super::bounds::take_heaps();
    let (rc_frames, rc_releases, rc_arms, rc_routines, rc_window_ids, rc_helpers, rc_layouts) = super::rc::take(pass);
    let init_anchors = super::init::take_anchors();
    let init_sites = init_anchors.clone();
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
    // #4278 B1: each shipped runtime helper's own certificate, named by its
    // emitted function index (the anchor file's `rchelpers` line places it).
    for (f, record, _) in &rc_helpers {
        records.push(Record { property: "rc-sig", function: format!("${f}"), bytes: record.clone() });
    }
    // A pass with no index access records no stretch; its witness is the
    // empty program, which the checker accepts vacuously.
    let pick = |v: Vec<(usize, String)>| v.into_iter().find(|(p, _)| *p == pass).map(|(_, w)| w).unwrap_or_default();
    // The anchors name the bodies as the emitter wrote them: before the
    // declare post-pass re-encoded every call (#2275), when it ran.
    let (anchored, anchored_map) = if decls.stubs.is_empty() {
        (emitted, fmap.to_vec())
    } else {
        let ei = cp::function_imports(emitted).map_err(|e| format!("imports: {e}"))?;
        (decls.pre_declare.as_slice(), pre_declare_map(&decls.pre_declare, &decls.stubs, ei, fmap)?)
    };
    let coverage = coverage(anchored, &anchored_map, shipped, &seals, &body_names, pass)?;
    let anchor_file = match anchors {
        false => String::new(),
        true => {
    let locate = Locator::new(anchored, shipped, seals, (remaps, renames), &anchored_map)?;
    format!(
        "almide-anchors 1\nalloc {}\ninit {}\nbounds {}\nfields {}\njudges {}\nholds {}\n",
        {
            // `$alloc`'s slot, through the same map (the prune renumbers).
            let ei = cp::function_imports(emitted).map_err(|e| format!("imports: {e}"))?;
            let d = (post_declare(crate::F_ALLOC, &decls.stubs, ei) - ei) as usize;
            match fmap.get(d).copied().flatten() {
                Some(j) => (j + cp::function_imports(shipped).map_err(|e| format!("imports: {e}"))?).to_string(),
                None => "-".to_string(),
            }
        },
        locate.text(&pick(init_anchors))?,
        locate.text(&pick(bounds_anchors))?,
        locate.text(&pick(fields_anchors))?,
        locate.text(&pick(judge_anchors))?,
        locate.text(&pick(hold_anchors))?,
    ) + &rc_lines(&locate, emitted, shipped, fmap, &frames_certified(&rc_frames, &certified_names), &rc_releases, RcRecords { arms: &rc_arms, routines: &rc_routines, window_ids: &rc_window_ids, helpers: &rc_helpers, stubs: &decls.stubs })?
        // #4005 A4: every self-host prim access the pass emitted, located.
        + &format!("prims {}\n", locate.text(&pick(prim_anchors))?)
        // #4005 A4: each self-host body's heap-typed parameters, by its
        // shipped position (a body that did not ship is left out).
        + &format!("selfhost {}\n", locate.heaps(&pick(heap_params)))
        // The flat release and the free routine, as they ship: with
        // `alloc` and the `rcfns` line's rc_inc, the four routines the
        // proof script transcribes (almide-anchor-check proved.rs).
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
        // Per certified function, where its RC frame ships (`-`: its body
        // did not ship): the anchor check refuses a certified function with
        // no entry, or one whose position carries no `rc` frame.
        + &format!("rcnames {}\n", rc_names(&locate, &rc_frames, &records))
        // What each release routine built from a list of slots hands on at
        // its last reference, as the emitter built it (witness_rc.rs
        // `DropItem`): a reader of the shipped body can compare.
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
            // A side item's flag global as it ships (the prune renumbers
            // globals): its emitted index through the renumbering read off
            // the paired bodies -- the located ones, and each recorded
            // routine's own.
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
    let b = bounds.into_iter().find(|(p, _)| *p == pass).map(|(_, w)| w).unwrap_or_default();
    records.push(Record { property: "bounds", function: "(program)".into(), bytes: b });
    let i = init.into_iter().find(|(p, _)| *p == pass).map(|(_, w)| w).unwrap_or_default();
    let i = crate::used_locals::rename_init(&i, &pick(init_sites), &init_renames);
    records.push(Record { property: "init", function: "(program)".into(), bytes: i });
    let fw = fields.into_iter().find(|(p, _)| *p == pass).map(|(_, w)| w).unwrap_or_default();
    records.push(Record { property: "fields", function: "(program)".into(), bytes: fw });
    use crate::cert_project as cp;
    // `to_wasi` keeps every defined function's order and moves it by the
    // change in the import count — up for the imports it adds, down for the
    // uncalled ones it prunes (#3114) — so a declared function keeps its
    // name in the stock-WASI bytes; any other function is named by index.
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

/// The `coverage` record: each shipped defined body named by the source
/// functions of the shipped `pass` whose sealed body it is, found by the
/// digest the seal took (the body as the emitter wrote it, `anchored`) and
/// the map to where it ships; a named body that maps to no shipped body is
/// unshipped.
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
    // A function placed at a body is not also unshipped.
    let placed: std::collections::HashSet<String> = cov.positions.iter().flatten().cloned().collect();
    cov.unshipped.retain(|n| !placed.contains(n));
    Ok(cov)
}

/// Each defined body's bytes (its locals and instructions), undecoded.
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

/// The `rcnames` tokens: each `ownership` record's function, at the shipped
/// position of its rc frame (`-` when that body did not ship). A certified
/// function the rc sink recorded no frame for gets no token, which the anchor
/// check refuses.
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

/// The rc sink's frames that the shipped pass certified.
fn frames_certified(frames: &[(u64, String, String)], names: &std::collections::HashSet<String>) -> Vec<(u64, String)> {
    frames.iter().filter(|(_, n, _)| names.contains(n)).map(|(k, _, e)| (*k, e.clone())).collect()
}

/// #4277 (witness_rc.rs): the
/// release routines as shipped function indices, and per certified frame its
/// shipped position and live RC events:
///
/// ```text
/// rcfns <inc index | -> <release index> ...
/// rc <position>|<events>;...
/// rcarms <position>:<from>-<to> ...
/// rcroutines <position>:<from>-<to> ...
/// rchelpers <position>:$<emitted index> ...
/// ```
///
/// A signed runtime helper's body (#4278 B1) is an `rc` frame like any
/// other, and `rchelpers` names, per such body, the bundle's `rc-sig`
/// record that declares it.
///
/// An `m<local>#<window id>` event (a credit moved into an arm or a routine)
/// renders as `m<local>@<from>-<to>`: that window's instruction ordinals.
/// The rc sink's records beside the frames: each taken arm's and compound
/// routine's instruction window, the window a move event's id names, and the
/// signed runtime helpers (#4278 B1).
struct RcRecords<'w> {
    arms: &'w [(u64, usize, usize)],
    routines: &'w [(u64, usize, usize)],
    window_ids: &'w std::collections::HashMap<u64, (u64, usize, usize)>,
    helpers: &'w [(u32, String, String)],
    /// The pre-declare indices of the stubs that became imports.
    stubs: &'w [u32],
}

/// The function map of the module BEFORE the declare post-pass: its
/// defined body `i` is the post-declare body [`post_declare`] names (a stub
/// became an import: no body, `None`), then through `fmap` as it ships.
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

/// Where a function the emitter numbered BEFORE the `imports::declare`
/// post-pass (#2275) is in the finished module `emitted` (`ei` function
/// imports): an `@extern(wasm, …)` hook's stub and a JS-host fan protocol
/// helper become imports, so every defined function moves. The runtime
/// routines (`F_ALLOC`, `F_INC`, the releases, a helper body) are named by
/// their emit-time index; with no stub the map is the identity.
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
    let mut rc: Vec<String> = frames
        .iter()
        .filter_map(|(k, ev)| {
            let ev: Vec<String> = ev
                .split_whitespace()
                .map(|t| locate.shipped_holder(*k, t))
                .filter_map(|t| match t.split_once('#') {
                    // A move into a window this body does not ship (pruned)
                    // is dropped with it.
                    Some((m, id)) => {
                        let at = window_ids.get(&id.parse::<u64>().ok()?).and_then(|&(wk, a, b)| locate.window(wk, a, b));
                        match (at, m) {
                            (Some((_, x, y)), _) => Some(format!("{m}@{x}-{y}")),
                            // An `if` site whose anchor did not ship stays a
                            // plain site mark (its arms are then not paired).
                            (None, "(" | "|") => Some(m.to_string()),
                            // #1961: a region reclaim is held to the restore
                            // its window names; a window that did not ship
                            // leaves it nothing to be held to — kept, with
                            // `?` for its window, so the RC check refuses it
                            // instead of never seeing it.
                            (None, m) if m.starts_with('w') => Some(format!("{m}@?")),
                            (None, _) => None,
                        }
                    }
                    None => Some(t.to_string()),
                })
                .collect();
            // A body the self-tail-call loop conversion rewrote after sealing
            // (tco.rs) ships like any other: its anchors and windows were
            // retargeted to the rewritten body (witness_anchor.rs
            // `retarget`), and the loop-back's release of a carried local is
            // the release its next rebind or an exit performs — the
            // iteration-end rule of a `for` body (witness_paths.rs
            // `end_iteration`), which the RC check already holds.
            locate.position(*k).map(|j| format!("{j}|{}", ev.join(" ")))
        })
        .collect();
    let mut signed: Vec<String> = Vec::new();
    for (f, _, ev) in helpers {
        if let Some(j) = ship(*f) {
            let pos = j - si;
            rc.push(format!("{pos}|{ev}"));
            signed.push(format!("{pos}:${f}"));
        }
    }
    let windows = |w: &[(u64, usize, usize)]| -> String {
        w.iter()
            .filter_map(|&(k, a, b)| locate.window(k, a, b).map(|(j, x, y)| format!("{j}:{x}-{y}")))
            .collect::<Vec<_>>()
            .join(" ")
    };
    Ok(format!(
        "rcfns {inc} {}\nrc {}\nrcarms {}\nrcroutines {}\nrchelpers {}\n",
        decs.join(" "),
        rc.join(";"),
        windows(arms),
        windows(routines),
        signed.join(" ")
    ))
}

/// Turns the sinks' `serial@offset` anchors into `position:ordinal`.
struct Locator {
    /// serial -> defined position in the emitted module.
    pos: std::collections::HashMap<u64, usize>,
    /// Per emitted defined position, each instruction's end offset in its
    /// body, and the position it ships at.
    ends: Vec<Vec<usize>>,
    ships_at: Vec<Option<u32>>,
    /// Per located emitted body, each instruction's index in the shipped
    /// body (`to_wasi` puts `i32.const 1; call $exit` before every
    /// `unreachable`).
    ords: std::collections::HashMap<usize, Vec<usize>>,
    /// Emitted global index -> shipped, read off the paired bodies.
    globals: std::collections::HashMap<u32, u32>,
    /// Per serial of a body rewritten after sealing (tco.rs), its recorded
    /// end offsets -> the rewritten body's (witness_anchor.rs `retarget`).
    remaps: std::collections::HashMap<u64, std::collections::HashMap<usize, usize>>,
    renames: std::collections::HashMap<u64, std::collections::HashMap<u32, u32>>,
}

/// Each emitted instruction's index in the shipped body: the two walk in
/// step, the shipped one allowed to run ahead only into an `unreachable`
/// (the exit `to_wasi` injects before it).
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
        // The prune renumbers globals: a global read or written here names
        // its shipped index at the paired instruction.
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

/// A defined body's bytes and its instructions' end offsets.
type Body = (Vec<u8>, Vec<usize>);

/// Each defined body's bytes and its instructions' end offsets.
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

    /// Body `serial`'s instructions between byte offsets `from` and `to`, as
    /// `(shipped position, first ordinal, last ordinal)` in the shipped body;
    /// `None` for a body that did not ship or an empty window.
    /// A body rewritten after sealing (tco.rs) reads its windows through
    /// the retarget map.
    fn window(&self, serial: u64, from: usize, to: usize) -> Option<(u32, usize, usize)> {
        let (from, to) = (self.remap(serial, from)?, self.remap(serial, to)?);
        let &i = self.pos.get(&serial)?;
        let j = self.ships_at[i]?;
        let ends = &self.ends[i];
        let first = ends.iter().position(|&e| e > from)?;
        let last = ends.iter().rposition(|&e| e <= to)?;
        let ords = self.ords.get(&i)?;
        (first <= last).then(|| (j, ords[first], ords[last]))
    }

    /// An rc event token whose variable is an outer global holder
    /// (`0xC000_0000 | g`, the recorder's emitted global index) renamed to
    /// the global's shipped index.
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

    /// `serial:params` tokens as `position:params`, the bodies that shipped.
    fn heaps(&self, w: &str) -> String {
        w.split_whitespace()
            .filter_map(|t| {
                let (k, ps) = t.split_once(':')?;
                Some(format!("{}:{ps}", self.position(k.parse().ok()?)?))
            })
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// The shipped position of body `serial`, when it shipped.
    fn position(&self, serial: u64) -> Option<u32> {
        self.pos.get(&serial).and_then(|&i| self.ships_at[i])
    }

    /// A recorded end offset of body `serial` in the body that shipped.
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
            // A sealed body whose recorded offset is no instruction's end:
            // the checker refuses `?`.
            None => "?".to_string(),
        }
    }

    fn text(&self, w: &str) -> Result<String, String> {
        Ok(w.split(';')
            .map(|g| g.split_whitespace().map(|t| self.token(t)).collect::<Vec<_>>().join(" "))
            .collect::<Vec<_>>()
            .join(";"))
    }
}

/// One framing-safe line: a name or reason may not break the bundle's lines.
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
    // Version 3 (#4278): an ownership witness carries an arm share-out `s`,
    // which a reader before version 3 must refuse rather than skip.
    let share_out = records.iter().any(|r| r.property == "ownership" && r.bytes.contains(['s', 'S']));
    // Version 4 (#4278, B1): a runtime helper's own certificate (`rc-sig`).
    let helper_sig = records.iter().any(|r| r.property == "rc-sig");
    // Version 6 (#1961): an ownership (or helper) line carries a region
    // reclaim `w`, a byte every reader before version 6 skipped as noise.
    let reclaim = records
        .iter()
        .any(|r| (r.property == "ownership" || r.property == "rc-sig") && r.bytes.contains(['w', 'W']));
    // Version 7 (format v10): an ownership (or helper) line nests a branch
    // inside a branch arm, which every reader before version 7 poisoned.
    let nested = records
        .iter()
        .any(|r| (r.property == "ownership" || r.property == "rc-sig") && nests_branches(&r.bytes));
    // Version 8: the `coverage` record, which every reader before refuses.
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

/// Does a certificate nest a `{…}` inside another on one line (format v10)?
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
