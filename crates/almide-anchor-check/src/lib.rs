//! The translation check of #4011 (d): the bounds and init witnesses'
//! EVENTS are the INSTRUCTIONS the shipped wasm bytes contain.
//!
//! The proven checkers (`BoundsCert.check_bounds_cert`,
//! `InitCert.check_init_cert`) judge an event program the structural emitter
//! records as it emits. That the program describes the bytes was trusted:
//! the recording call sat next to the instruction, by the emitter's
//! discipline. This checker decodes the shipped module ITSELF (wasmparser,
//! with its validator for the operand-stack heights) and holds every located
//! event to the instruction it is anchored at:
//!
//! INIT, a fixed site `h H w W n N r R s i ...` anchored at `a s_0 s_1 ...`:
//! - `a` is `i32.const N*W; call $alloc; local.set B`;
//! - each `s i` is a store of W bytes at offset `H + i*W` whose ADDRESS
//!   operand is pushed by `local.get B`, after `a`, with B written by nothing
//!   in between, at `a`'s control depth with nothing in between leaving it
//!   (no `end` below it, no branch to a label at or outside it);
//! - the stores lie in byte order, and every store in the window addressed
//!   through `local.get B` is one of them (none unrecorded).
//!
//! INIT, a loop fill `h H w W v K r R f L t S` anchored at `a f`:
//! `local.get K; i64.const W; i64.mul; i32.wrap_i64; call $alloc;
//! local.set B` at `a`, then the countdown exactly:
//! `local.get B; i32.const H; i32.add; local.set C; block; loop;
//! local.get L; i64.const 0; i64.le_s; br_if 1; <body>; local.get C;
//! i32.const S; i32.add; local.set C; local.get L; i64.const 1; i64.sub;
//! local.set L; br 0; end; end; local.get B` ending at `f`, where the body
//! holds exactly one store, of W bytes at offset 0 addressed by
//! `local.get C`, no branch, and no write of B, C, L or K.
//!
//! BOUNDS, per token: a `c` is `i64.ge_u` (the list compare) or `i32.eqz`
//! (the Bytes room test), then `if` (empty), then `i32.const` — anchored at
//! the const — and that `if` has no `else` and ends in `unreachable` (the
//! abort); or (#4281, a string's byte) the surface's own `i32.ge_u` /
//! `i32.eqz` test, then an `if` with an `else` — anchored at the `if` —
//! whose `else` holds the access; an `e` (#4280) is `i32.ge_u` then `br_if 1` — anchored at the
//! `br_if` — straight inside a `loop` whose parent `block` it leaves to (a
//! loop's exit test, operands.rs `loop_exit`); an `a` is a load (or a load then the `call` that releases what it
//! loaded); a `w` is a store; a slot's located events lie in one function,
//! in byte order (a `c` before the access it guards).
//!
//! A located event that fails any of these REJECTS. A kill carries no
//! instruction and is anchored `-`. Any other event anchored `-` REJECTS too:
//! an event the anchor file does not place in the shipped bytes is one this
//! check cannot hold to an instruction, and counting it would let a producer
//! that stops locating its events be judged on fewer of them.
//!
//! BOUNDS, the operands (operands.rs): each located `a` / `w` is held to its
//! slot's latest located `c` — the compare tests this access's index against
//! the count of the list it addresses, in the same slot units, the check
//! dominating the access and nothing changing the index or the list's count
//! in between (a recorded copy-on-write judge keeps the count). The anchor
//! file's optional `judges` line locates those judge calls.
//!
//! NAMED ROUTINES (routines.rs): the function a `judges` site calls is held
//! to the copy-on-write judge's body and the one a `holds` site calls to
//! `$inc`'s, before any check reads a site as one.
//!
//! PROVED (proved.rs): the function `alloc <index>` names, the `rcfns`
//! line's rc_inc and the two routines the `proved` line names (the flat
//! release and the free routine) are held, instruction for instruction, to
//! the lists the proof script transcribes.
//!
//! WINDOWS (window.rs): apart from the verdict above, every load and store
//! of the module is swept for a straight-line window (a compare, its
//! aborting arm, the access) and the windows found are printed as bytes for
//! the Rocq kernel to judge with `proofs/GuardWindow.v`. No witness is read.
//!
//! FRESH BLOCKS (fresh.rs): likewise apart from the verdict, every access
//! whose address is a local plus a constant, the local last assigned the
//! allocator's result for a constant size, is printed as three byte strings
//! for the kernel to judge with `proofs/GuardFresh.v`. No bound is tested
//! here: a store past its block is a proposal the kernel refuses.
//!
//! LOOPS (loops.rs): likewise, every access that follows a loop's exit test
//! in one straight-line run, addressed by the block whose count was captured
//! before the loop and by the tested counter, is printed as byte strings for
//! the kernel to judge with `proofs/GuardLoop.v`. No bound, stride, offset
//! or width is tested here.
//!
//! RUNS (runs.rs): a `swaps`, `copies` or `shifts` site is a closed instruction
//! list, matched whole, from the guard that reads the blocks' counts to the
//! end of the loop that walks them. SWAP: `lo >=u hi | hi >=u count` aborts
//! (so `0 <= lo < hi < count`), then two pointers start at slots `lo` and
//! `hi`, exchange 8 bytes, step towards each other and stop once they meet.
//! A swap from slot 0 has no `lo`: `hi >=u count` alone aborts, the front
//! pointer starts at the block itself, and `hi = 0` exchanges slot 0 with
//! itself once and stops (a block is never placed below address 8).
//! COPY: under `n >=u 2 & n <=u count(to) & n <=u count(from)`, two pointers
//! walk `n & -2` slots 16 bytes at a time. SHIFT: under
//! `n >=u 1 & n <u count`, one pointer walks slots `0..n`, storing into each
//! the slot after it, the last one read being slot `n`. Any other instruction in the list
//! REJECTS, so no dataflow is read; the slots are 8 bytes by representation.
//!
//! TRUSTED: the representation R (init); the rest of operands.rs's,
//! routines.rs's, proved.rs's, window.rs's, fresh.rs's and loops.rs's TRUSTED
//! lists.


use wasmparser::Operator as Op;

mod anchors;
mod bounds;
mod census;
mod decode;
mod fields;
mod init;
pub mod lin;
mod operands;
mod proved;
pub mod rc;
mod routines;
mod runs;
pub mod window;
pub mod fresh;
pub mod loops;
pub use anchors::{fields_anchors, parse_anchors, parse_anchors_held, prims_anchors, AnchorsHeld, RcLines};
pub use bounds::{check_bounds, check_bounds_alloc, check_bounds_held, Sites};
pub use census::{census, census_with, Census, Tally};
pub use rc::{check_rc, RcFns, RcReport};
pub use proved::{shipped_routines, Differences};
pub use routines::check_named_routines;
pub use runs::check_runs;
use anchors::{helper_sigs, proved_anchors, rc_names};
use proved::check_proved_routines;
pub use decode::{branch_target, decode, function_imports, store_width, Body};
pub use fields::check_fields;
pub use init::check_init;

/// A located event: a defined function's position and an instruction index.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct At {
    pub func: usize,
    pub op: usize,
}

pub(crate) fn parse_at(t: &str) -> Result<Option<At>, String> {
    if t == "-" {
        return Ok(None);
    }
    let (f, o) = t
        .split_once(':')
        .ok_or_else(|| format!("anchor `{t}` is not position:ordinal"))?;
    match (f.parse(), o.parse()) {
        (Ok(func), Ok(op)) => Ok(Some(At { func, op })),
        _ => Err(format!("anchor `{t}` is not position:ordinal")),
    }
}

/// What a check saw. The three `*_unlocated` counts stay 0: an event the
/// anchor file leaves unlocated is refused, not counted (they keep their
/// place in the printed verdict, which the structural wall reads).
#[derive(Default, Debug)]
pub struct Report {
    pub init_sites: usize,
    pub init_stores: usize,
    pub fill_sites: usize,
    pub init_unlocated: usize,
    pub bounds_checks: usize,
    pub bounds_accesses: usize,
    pub bounds_unlocated: usize,
    /// Located accesses whose guard's operands were held to them.
    pub bounds_operands: usize,
    /// The `swaps` and `copies` sites held to their instruction list (runs.rs).
    pub swap_runs: usize,
    pub copy_runs: usize,
    pub shift_runs: usize,
    /// #4013 / #4279: the fields witness's located construction sites,
    /// their field stores, field accesses (of which `field_guarded` are
    /// variant case fields held to their tag test), tag reads, and events
    /// in bodies that did not ship.
    pub field_sites: usize,
    pub field_stores: usize,
    pub field_accesses: usize,
    pub field_guarded: usize,
    pub field_tags: usize,
    pub field_unlocated: usize,
    /// #4277, when the anchor file carries `rc` lines.
    pub rc: Option<RcReport>,
    /// The runtime routines held to the proof script's lists, each with
    /// where it is not its list byte for byte (proved.rs).
    pub proved: Vec<(&'static str, Differences)>,
    /// Certified functions whose body did not ship (`rcnames` `-`): no
    /// bytes, so no RC frame to hold.
    pub rc_unshipped: usize,
}

struct Ctx<'b, 'a> {
    bodies: &'b [Body<'a>],
    alloc: u32,
}

impl<'a> Ctx<'_, 'a> {
    fn body(&self, at: At) -> Result<&Body<'a>, String> {
        let b = self
            .bodies
            .get(at.func)
            .ok_or_else(|| format!("no defined function at position {}", at.func))?;
        if at.op >= b.ops.len() {
            return Err(format!("function {} has no instruction {}", at.func, at.op));
        }
        Ok(b)
    }

    fn expect(
        &self,
        b: &Body<'a>,
        start: usize,
        want: &[&dyn Fn(&Op<'_>) -> bool],
        what: &str,
    ) -> Result<(), String> {
        for (k, f) in want.iter().enumerate() {
            match b.ops.get(start + k) {
                Some(op) if f(op) => {}
                other => return Err(format!("{what}: instruction {} is {other:?}", start + k)),
            }
        }
        Ok(())
    }

    fn stays(
        &self,
        b: &Body<'a>,
        from: usize,
        to: usize,
        d0: u32,
        what: &str,
    ) -> Result<(), String> {
        for k in from + 1..to {
            if b.depth[k] < d0 || (b.depth[k] == d0 && matches!(b.ops[k], Op::End | Op::Else)) {
                return Err(format!("{what}: instruction {k} leaves the site's block"));
            }
            if let Some(t) = branch_target(&b.ops[k], b.depth[k]) {
                if t <= d0 {
                    return Err(format!(
                        "{what}: instruction {k} ({:?}) branches out of the site's window",
                        b.ops[k]
                    ));
                }
            }
        }
        Ok(())
    }

    fn writes(op: &Op<'_>, l: u32) -> bool {
        matches!(op, Op::LocalSet { local_index } | Op::LocalTee { local_index } if *local_index == l)
    }
}

/// The witness of `property` about `(program)` in a certificate bundle.
pub fn bundle_witness(bundle: &[u8], property: &str) -> Result<String, String> {
    let mut i = bundle
        .iter()
        .position(|&b| b == b'\n')
        .ok_or("bundle: no header")?
        + 1;
    while i < bundle.len() {
        let j = i + bundle[i..]
            .iter()
            .position(|&b| b == b'\n')
            .ok_or("bundle: unterminated line")?;
        let line = std::str::from_utf8(&bundle[i..j]).map_err(|e| e.to_string())?;
        i = j + 1;
        if let Some(rest) = line.strip_prefix("witness ") {
            let mut parts = rest.splitn(3, ' ');
            let (p, n, f) = (
                parts.next().unwrap_or(""),
                parts.next().unwrap_or(""),
                parts.next().unwrap_or(""),
            );
            let n: usize = n
                .parse()
                .map_err(|_| format!("bundle: bad length in `{line}`"))?;
            let w = bundle.get(i..i + n).ok_or("bundle: witness past the end")?;
            if p == property && f == "(program)" {
                return String::from_utf8(w.to_vec()).map_err(|e| e.to_string());
            }
            i += n + 1;
        }
    }
    Ok(String::new())
}

/// Every record of `property` in the bundle, as `(function, bytes)`.
pub fn bundle_records(bundle: &[u8], property: &str) -> Result<Vec<(String, String)>, String> {
    let mut out = Vec::new();
    let mut i = bundle.iter().position(|&b| b == b'\n').ok_or("bundle: no header")? + 1;
    while i < bundle.len() {
        let j = i + bundle[i..].iter().position(|&b| b == b'\n').ok_or("bundle: unterminated line")?;
        let line = std::str::from_utf8(&bundle[i..j]).map_err(|e| e.to_string())?;
        i = j + 1;
        if let Some(rest) = line.strip_prefix("witness ") {
            let mut parts = rest.splitn(3, ' ');
            let (p, n, f) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""), parts.next().unwrap_or(""));
            let n: usize = n.parse().map_err(|_| format!("bundle: bad length in `{line}`"))?;
            let w = bundle.get(i..i + n).ok_or("bundle: witness past the end")?;
            if p == property {
                out.push((f.to_string(), String::from_utf8(w.to_vec()).map_err(|e| e.to_string())?));
            }
            i += n + 1;
        }
    }
    Ok(out)
}

fn required_witness(bundle: &[u8], property: &str) -> Result<String, String> {
    if bundle_records(bundle, property)?.iter().any(|(f, _)| f == "(program)") {
        bundle_witness(bundle, property)
    } else {
        Err(format!("bundle: no `{property}` record — an absent witness is not an empty one"))
    }
}

fn rc_frames_cover(bundle: &[u8], anchors: &str, frames: Option<&[(usize, String)]>) -> Result<usize, String> {
    let certified: Vec<String> = bundle_records(bundle, "ownership")?.into_iter().map(|(f, _)| f).collect();
    if certified.is_empty() {
        return Ok(0);
    }
    let frames = frames.ok_or("anchors: the bundle certifies functions and the anchor file has no `rc` lines")?;
    let names = rc_names(anchors)?.ok_or("anchors: the bundle certifies functions and the anchor file has no `rcnames` line")?;
    let mut seen = std::collections::HashSet::new();
    for (pos, name) in &names {
        if !certified.contains(name) {
            return Err(format!("anchors: `rcnames` names `{name}`, which the bundle does not certify"));
        }
        if !seen.insert(name.as_str()) {
            return Err(format!("anchors: `rcnames` names `{name}` twice"));
        }
        if let Some(p) = pos.filter(|p| !frames.iter().any(|(q, _)| q == p)) {
            return Err(format!("anchors: `{name}` ships at position {p} and has no `rc` frame there"));
        }
    }
    if let Some(missing) = certified.iter().find(|f| !seen.contains(f.as_str())) {
        return Err(format!("anchors: the certified function `{missing}` has no `rcnames` entry (its RC frame is missing)"));
    }
    Ok(names.iter().filter(|(p, _)| p.is_none()).count())
}

fn take_letters_agree(bundle: &[u8], anchors: &str, frames: &[(usize, String)]) -> Result<(), String> {
    let names = rc_names(anchors)?.unwrap_or_default();
    for (function, cert) in bundle_records(bundle, "ownership")? {
        let Some(at) = names.iter().find(|(_, n)| *n == function).and_then(|(p, _)| *p) else { continue };
        let events = frames.iter().find(|(p, _)| *p == at).map_or("", |(_, e)| e.as_str());
        for letter in ['k', 'u'] {
            let certified = cert.contains([letter, letter.to_ascii_uppercase()]);
            if certified != events.split_whitespace().any(|t| t.starts_with(letter)) {
                return Err(format!("rc: function {at} (`{function}`): `{letter}` is on one of its certificate and its anchor line only"));
            }
        }
    }
    Ok(())
}

/// The whole check: the shipped bytes, the bundle's two witnesses and the
/// anchor file (whose `alloc` is a function index, as a `call` names it).
pub fn check(wasm: &[u8], bundle: &[u8], anchors: &str) -> Result<Report, String> {
    let bodies = decode(wasm)?;
    let (alloc, ia, ba, judges, holds, rc_lines) = parse_anchors_held(anchors)?;
    let mut rep = Report { rc_unshipped: rc_frames_cover(bundle, anchors, rc_lines.as_ref().map(|l| l.2.as_slice()))?, ..Report::default() };
    check_init(
        &bodies,
        alloc,
        &required_witness(bundle, "init")?,
        &ia,
        &mut rep,
    )?;
    check_named_routines(&bodies, function_imports(wasm), alloc, &judges, &holds)?;
    let proved_line = proved_anchors(anchors)?;
    if rc_lines.is_some() && proved_line.is_none() {
        return Err("anchors: an `rcfns` line and no `proved` line (the flat release and the free routine are not named)".into());
    }
    rep.proved = check_proved_routines(
        wasm,
        &bodies,
        function_imports(wasm),
        (alloc != u32::MAX).then_some(alloc),
        rc_lines.as_ref().and_then(|l| l.0),
        proved_line.unwrap_or((None, None)),
    )?;
    check_bounds_alloc(&bodies, &required_witness(bundle, "bounds")?, &ba, Sites { judges: &judges, holds: &holds, imports: function_imports(wasm) }, alloc, &mut rep)?;
    check_runs(&bodies, anchors, &mut rep)?;
    check_fields(&bodies, function_imports(wasm), alloc, &required_witness(bundle, "fields")?, &fields_anchors(anchors), &mut rep)?;
    if let Some((inc, decs, frames, arms, routines, helpers)) = rc_lines {
        let mut r = RcReport::default();
        take_letters_agree(bundle, anchors, &frames)?;
        let sigs = helper_sigs(bundle, function_imports(wasm), &frames, &helpers)?;
        check_rc(&bodies, function_imports(wasm), RcFns { inc, releases: &decs, sigs: &sigs, judges: &judges, alloc: Some(alloc), flat: proved_line.and_then(|p| p.0), free: proved_line.and_then(|p| p.1) }, &frames, &[arms, routines], &mut r)?;
        rep.rc = Some(r);
    }
    Ok(rep)
}

/// The wall's per-artifact time limit (seconds) for `check`.
pub const DEADLINE_SECS: u64 = 60;

/// `check` held to a deadline. A check that has not finished when the time
/// runs out is a REJECT, never a pass and never a skip: an artifact whose
/// witness could not be matched in time is one the wall has not certified.
pub fn check_within(wasm: Vec<u8>, bundle: Vec<u8>, anchors: String, limit: std::time::Duration) -> Result<Report, String> {
    deadline(limit, move || check(&wasm, &bundle, &anchors))
}

/// A verdict held to `limit`: one not reached in time is an `Err`.
pub fn deadline<T: Send + 'static>(limit: std::time::Duration, f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    within(limit, f).unwrap_or_else(|| {
        Err(format!("the check did not finish within its {} s deadline; a timeout is a reject", limit.as_secs_f64()))
    })
}

/// Runs `f` on its own thread; `None` when it has not returned within `limit`.
pub fn within<T: Send + 'static>(limit: std::time::Duration, f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    rx.recv_timeout(limit).ok()
}
