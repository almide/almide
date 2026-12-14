use std::collections::HashMap;
use std::sync::Mutex;

use paths::{Branches, Ev};

#[path = "witness_lines.rs"]
mod lines;
#[path = "witness_paths.rs"]
mod paths;


pub struct WitnessRecorder {
    next_obj: u32,
    /// Every local some hook bound, with the loop depth it was bound at
    /// (#2757: a rebind from a deeper loop is a loop-carried assign).
    bound: HashMap<u32, u32>,
    /// Every event in emission order, with the branch structure it was
    /// emitted under (#2756); rendered per object by witness_paths.rs.
    log: Vec<Ev>,
    /// The open branch sites and loops, and what is dead code right now.
    branches: Branches,
    /// How many loop bodies the emitter is inside (#2757).
    loop_depth: u32,
    /// A hook saw an event it could not attribute — the gate and the
    /// hooks disagree. The certificate becomes the loud `!poison`
    /// sentinel the floor test FAILS on, never a silent under-count.
    poisoned: bool,
    /// An EMISSION-TIME decline (#1696 step 4): the gate admitted the
    /// body's shape, but the route it took has an RC site this phase does
    /// not record (a View result, a native arm that bypasses `lower_arg`).
    /// The certificate becomes `!decline:<reason>` — counted by the
    /// histogram, neither a certificate nor a poison.
    declined: Option<String>,
    /// The argument expressions a hook fired for, by node address, in
    /// order (step 4): the module-call wrapper audits an arm by asking
    /// whether EACH of its own argument nodes went through a hook. A count
    /// stopped being enough once nested arguments were admitted (#2755):
    /// an inner call's argument hooks fire inside the outer arm's window,
    /// so an arm that lowered its argument outside `lower_arg` could still
    /// have matched the count.
    hooked: Vec<usize>,
    /// #2758: the next ReturnError exit is a recorded `!` propagation
    /// (witness_unwrap.rs) — its releases are recorded like the success
    /// exit's, and the site records the value that leaves. Unarmed, an
    /// error exit still poisons.
    err_exit_armed: bool,
    /// The calling conventions this frame's code was emitted under: its own
    /// params (`O` owned / `B` borrowed) and each droppable call argument
    /// (`m` moved into an owned param / `b` lent to a borrowed one). Two
    /// emission passes may legitimately differ here (param_borrow.rs over
    /// a different fn set); the floor test compares their certificates only
    /// where this agrees. Never part of the certificate.
    conv: String,
    /// Per open fused chain, the owner locals its stages bound (witness_rest.rs).
    iter_owned: Vec<Vec<u32>>,
    judged: Option<u32>,
    adopt: Option<u32>,
    adopted: Option<u32>,
}

impl Default for WitnessRecorder {
    fn default() -> Self {
        Self::new()
    }
}

impl WitnessRecorder {
    pub fn new() -> Self {
        Self {
            next_obj: 0,
            bound: HashMap::new(),
            log: Vec::new(),
            branches: Branches::default(),
            loop_depth: 0,
            poisoned: false,
            declined: None,
            hooked: Vec::new(),
            err_exit_armed: false,
            conv: String::new(),
            iter_owned: Vec::new(),
            judged: None,
            adopt: None,
            adopted: None,
        }
    }

    pub fn judged(&mut self, local: u32) {
        self.judged = Some(local);
    }

    /// One argument hook fired for the node at `node` (any convention,
    /// droppable or not).
    pub fn note_arg(&mut self, node: usize) {
        self.hooked.push(node);
    }

    /// The audit window's start: hooks fired so far.
    pub fn arg_hooks(&self) -> usize {
        self.hooked.len()
    }

    /// Did a hook fire for `node` since the window opened at `since`?
    /// Every argument node is alive (borrowed from the IR) for the whole
    /// window, so its address cannot be reused by a clone an arm made.
    pub fn hooked_since(&self, since: usize, node: usize) -> bool {
        self.hooked.get(since..).is_some_and(|w| w.contains(&node))
    }

    /// An owned droppable call result discarded in statement position:
    /// born (the callee's handed-over credit) and released by the route.
    pub fn temp_discarded(&mut self) {
        self.temp_borrowed();
    }

    fn new_obj(&mut self) -> u32 {
        if let Some(o) = self.adopt.take() {
            self.adopted = Some(o);
            return o;
        }
        let o = self.next_obj;
        self.next_obj += 1;
        if !self.branches.dead() {
            self.log.push(Ev::Birth(o));
        }
        o
    }

    fn log(&mut self, ev: Ev) {
        if !self.branches.dead() {
            match ev {
                Ev::Op(_, c @ ('a' | 'd' | 's')) => crate::witness::rc::event(c, None),
                Ev::LOp(l, c @ ('a' | 'd' | 'm' | 's')) => crate::witness::rc::event(c, Some(l)),
                Ev::DecOld(l) => crate::witness::rc::event('o', Some(l)),
                _ => {}
            }
            self.log.push(ev);
        }
    }

    fn fresh_obj(&mut self, local: u32, owner: bool) -> u32 {
        let o = self.new_obj();
        self.log(Ev::Bind { local, obj: o, owner });
        let d = self.loop_depth;
        self.bound.insert(local, d);
        o
    }

    fn ops(&mut self, o: u32, ops: &str) {
        let ops = match self.adopted {
            Some(a) if a == o => {
                self.adopted = None;
                match ops.strip_prefix('i') {
                    Some(rest) => rest,
                    None => {
                        self.poisoned = true;
                        ops
                    }
                }
            }
            _ => ops,
        };
        for c in ops.chars() {
            self.log(Ev::Op(o, c));
        }
    }

    fn held_ops(&mut self, local: u32, ops: &str) -> bool {
        if !self.bound.contains_key(&local) {
            return false;
        }
        for c in ops.chars() {
            self.log(Ev::LOp(local, c));
        }
        true
    }

    /// A droppable param: callee-owned (+1 pre-paid by the call site's
    /// rc_arg_guard) — the object is born owned in this frame.
    pub fn param_owned(&mut self, local: u32) {
        self.conv.push('O');
        let o = self.fresh_obj(local, true);
        self.ops(o, "i");
    }

    /// #2755: a LOOP-CARRIED owner received at the top of an iteration (a
    /// heap `list.fold` accumulator): one credit arrives with the block (`i`),
    /// and the iteration must release it or hand it on before it ends.
    pub fn carried_owned(&mut self, local: u32) {
        let o = self.fresh_obj(local, true);
        self.ops(o, "i");
    }

    /// A droppable param of this frame's signature that it only borrows
    /// (param_borrow.rs): [`Self::param_borrowed`], noted in the convention.
    pub fn param_lent(&mut self, local: u32) {
        self.conv.push('B');
        self.param_borrowed(local);
    }

    /// A droppable call argument's hand-over mode (`m` / `b`).
    pub fn convention(&mut self, c: char) {
        self.conv.push(c);
    }

    /// The frame's calling-convention fingerprint (see the field).
    pub fn context(&self) -> &str {
        &self.conv
    }

    /// A droppable param this frame only BORROWS (param_borrow.rs, #2028):
    /// the object is known, no credit of it is held here — a share or a
    /// ret-move on it balances against nothing this frame owns. A pattern
    /// bind or a loop variable (a view, #2756 / #2757) is the same.
    pub fn param_borrowed(&mut self, local: u32) {
        self.fresh_obj(local, false);
    }

    /// A fresh temporary lent to a borrowed param: born at the site,
    /// released by the site right after the call.
    pub fn temp_borrowed(&mut self) {
        let o = self.new_obj();
        self.ops(o, "id");
    }

    pub(crate) fn temp_region_parked(&mut self) -> u32 {
        let o = self.new_obj();
        self.ops(o, "i");
        o
    }

    /// #1961: the region restore whose instructions are `window` reclaimed
    /// object `o` (`w`, folded like `d`), held by the RC byte check to that
    /// restore — there is no release call to hold it to.
    pub fn region_reclaimed(&mut self, o: u32, window: u64) {
        if self.branches.dead() {
            return;
        }
        self.log(Ev::Op(o, 'w'));
        crate::witness::rc::event_at('w', None, window);
    }

    pub(crate) fn release_unbound(&mut self, local: u32) {
        self.log(Ev::DecOld(local));
    }

    /// Bind of a certainly-fresh rhs (heap literal, block copy): a new
    /// object, one ownership. The Bind route released the local's previous
    /// occupant first (dec-old): a real release only when that block was
    /// bound earlier in the same iteration (#2757, witness_paths.rs).
    pub fn bind_fresh(&mut self, local: u32) {
        self.log(Ev::DecOld(local));
        let o = self.new_obj();
        self.ops(o, "i");
        self.log(Ev::Bind { local, obj: o, owner: true });
        let d = self.loop_depth;
        self.bound.insert(local, d);
    }

    /// A moved assignment (#3104, writeback_move.rs): `dst` takes over the
    /// object `src` holds, credit and all — no share, no release. `src` is
    /// emptied after the store ([`Self::empty_local`]). A var bound outside
    /// the loop being assigned is loop-carried, as in [`Self::assign`].
    pub fn transfer(&mut self, dst: u32, released_old: bool, src: u32) -> bool {
        if !self.rebind_site(dst) {
            return false;
        }
        if !self.bound.contains_key(&src) {
            return false;
        }
        if released_old {
            self.held_ops(dst, "d");
        }
        self.log(Ev::Alias { local: dst, src, owner: true });
        true
    }

    /// A bind that takes over the object of a source dying there (#3661,
    /// rebind_move.rs): no share; `src` is emptied right after.
    pub fn bind_moved(&mut self, local: u32, src: u32) -> bool {
        if !self.bound.contains_key(&src) {
            return false;
        }
        self.log(Ev::DecOld(local));
        self.log(Ev::Alias { local, src, owner: true });
        let d = self.loop_depth;
        self.bound.insert(local, d);
        true
    }

    /// `local` was set to NULL (#3104): it holds nothing from here, so a
    /// later release through it is a release of NULL (skipped).
    pub fn empty_local(&mut self, local: u32) {
        if self.rebind_site(local) {
            self.log(Ev::Bind { local, obj: u32::MAX, owner: false });
        }
    }

    /// Bind of a borrowed Var rhs: the SOURCE local's object gains a
    /// share (`rc_inc_top` at the bind), and the new local aliases it.
    pub fn bind_alias(&mut self, local: u32, src_local: u32) -> bool {
        if !self.held_ops(src_local, "a") {
            return false;
        }
        self.log(Ev::DecOld(local));
        self.log(Ev::Alias { local, src: src_local, owner: true });
        let d = self.loop_depth;
        self.bound.insert(local, d);
        true
    }

    /// #2755 / #2758: `holder` (a pseudo local naming a top-level global or
    /// a captured C-319 cell) is an OUTER holder this frame writes: the frame
    /// borrows its credit for the whole run (witness_carry.rs `frame_carry`).
    /// Marked once, live code or not — the marker places nothing.
    pub fn outer_holder(&mut self, holder: u32) {
        if let std::collections::hash_map::Entry::Vacant(v) = self.bound.entry(holder) {
            v.insert(0);
            self.log.push(Ev::Carry { local: holder, depth: paths::FRAME_HELD });
        }
    }

    fn rebind_site(&mut self, local: u32) -> bool {
        match self.bound.get(&local) {
            None => false,
            Some(&depth) => {
                if depth < self.loop_depth {
                    self.log(Ev::Carry { local, depth });
                }
                true
            }
        }
    }

    /// An `Assign` (#2757): the old occupant was released by the route
    /// (`released_old`), and the local now holds the rhs — a new object
    /// (`src = None`) or a share of `src`'s. A var bound outside the loop
    /// being assigned is loop-carried (#2755, [`Self::rebind_site`]).
    ///
    /// The events follow the emitted order (stmts.rs `lower_assign`): the
    /// rhs is lowered and a borrowed Var rhs takes its `rc_inc_top` BEFORE
    /// the old occupant's release, so a share of `src` is logged before the
    /// `d`. For `x = x` the two name one block: share, then release, nets
    /// to zero (#4339 — logged the other way round, the release reached 0
    /// first and the owned-line probe rejected a share the bytes never make
    /// on a dead block).
    pub fn assign(&mut self, local: u32, released_old: bool, src: Option<u32>) -> bool {
        if self.judged.take() == Some(local) {
            return self.bound.contains_key(&local);
        }
        if !self.rebind_site(local) {
            return false;
        }
        if let Some(s) = src
            && !self.held_ops(s, "a")
        {
            return false;
        }
        if released_old {
            self.held_ops(local, "d");
        }
        match src {
            None => {
                let o = self.new_obj();
                self.ops(o, "i");
                self.log(Ev::Bind { local, obj: o, owner: true });
            }
            Some(s) => self.log(Ev::Alias { local, src: s, owner: true }),
        }
        true
    }

    /// An `Assign` of a view (the [`Self::bind_view`] shape on the Assign
    /// route): the old occupant was released (`released_old`), the route's
    /// `rc_inc_top` is the share on the view, and the local is its owner
    /// from here on.
    pub fn assign_view(&mut self, local: u32, released_old: bool) -> bool {
        if !self.rebind_site(local) {
            return false;
        }
        if released_old {
            self.held_ops(local, "d");
        }
        let o = self.view_obj();
        self.ops(o, "a");
        self.log(Ev::Bind { local, obj: o, owner: true });
        true
    }

    /// A `for` / `while` body opens / closes (#2757), and a `break` /
    /// `continue` ends an iteration.
    pub fn loop_open(&mut self) {
        self.branches.loop_open(&mut self.log);
        self.loop_depth += 1;
    }

    pub fn loop_close(&mut self) {
        self.branches.loop_close(&mut self.log);
        self.loop_depth = self.loop_depth.saturating_sub(1);
    }

    pub fn loop_jump(&mut self) {
        self.branches.jump(&mut self.log);
    }

    /// The heap return of a bound Var: the ret-inc instruction is the
    /// share (`a`), and the value leaving the frame is the move-out
    /// (`m`) — together the transfer of one credit to the caller.
    pub fn ret_move(&mut self, local: u32) -> bool {
        self.held_ops(local, "am")
    }

    /// A READ of the block `local` holds (#3259): the `b` probe (+0, faults
    /// at count 0). Rendered only on a line born by `i` (witness_paths.rs),
    /// so a block this frame does not own — a borrowed param, a view, a
    /// loop activation of an outer block — is read without a probe.
    pub fn read(&mut self, local: u32) {
        self.held_ops(local, "b");
    }

    /// A real `$dec_flat` on the local's object (epilogue / dec-old). In
    /// dead code (after a frame replacement on this path) it is attributed
    /// (the local is known) but not recorded.
    pub fn dec_local(&mut self, local: u32) -> bool {
        self.held_ops(local, "d")
    }

    pub(crate) fn loop_back_release(&mut self, local: u32) -> bool {
        if !self.bound.contains_key(&local) {
            return false;
        }
        if !self.branches.dead() {
            crate::witness::rc::event('D', Some(local));
            self.log.push(Ev::LOp(local, 'd'));
        }
        true
    }

    /// A frame-ending edge (a `return_call`) finished its releases: nothing
    /// emitted after it on this path executes (#2756: inside an arm, only
    /// that arm is over).
    pub fn frame_replaced(&mut self) {
        self.branches.exit(&mut self.log);
    }

    /// #2755: the process ABORTS here (exit_plan.rs `Continuation::Abort`):
    /// the path ends in the checker's abort terminal.
    pub fn abort_end(&mut self) {
        self.branches.abort(&mut self.log);
    }

    /// A branch site opens (`if` / `match`, #2756).
    pub fn branch_open(&mut self) {
        self.branches.open(&mut self.log);
    }

    /// The next arm of the innermost open site begins.
    pub fn branch_arm(&mut self) {
        self.branches.arm(&mut self.log);
    }

    /// `branch_open` / `branch_arm` of an `if` whose arms the RC check
    /// holds to the shipped `if` / `else` (`rc::site_window`).
    pub fn branch_open_at(&mut self, anchor: u64) {
        self.branches.open_at(&mut self.log, Some(anchor));
    }

    pub fn branch_arm_at(&mut self, anchor: u64) {
        self.branches.arm_at(&mut self.log, Some(anchor));
    }

    pub(crate) fn branch_anchor(&mut self, anchor: u64) {
        self.branches.anchor(anchor);
    }

    /// The innermost open site joins.
    pub fn branch_close(&mut self) {
        self.branches.close(&mut self.log);
    }

    /// A local's credit moves without a share (#2757).
    pub fn move_local(&mut self, local: u32) -> bool {
        self.held_ops(local, "m")
    }

    /// [`Self::move_local`] into a routine's hold (#4278 B1): the ownership
    /// op only — the credit's byte-check event is the hold move the routine
    /// logs (`h<hold>`), one event per credit.
    pub fn move_local_into_hold(&mut self, local: u32) -> bool {
        if !self.bound.contains_key(&local) {
            return false;
        }
        if !self.branches.dead() {
            self.log.push(Ev::LOp(local, 'm'));
        }
        true
    }

    /// A droppable Var argument at a call site: the site's `rc_inc` is
    /// the share (`a`), and the credit moves into the callee (`m`).
    pub fn arg_share_move(&mut self, local: u32) -> bool {
        self.held_ops(local, "am")
    }

    pub(crate) fn taken_obj(&mut self) -> u32 {
        self.new_obj()
    }

    pub(crate) fn adopt_next(&mut self, o: u32) {
        if !self.branches.dead() {
            self.adopt = Some(o);
        }
    }

    /// A fresh temporary handed to a callee: born here, consumed there.
    pub fn temp_move(&mut self) {
        let o = self.new_obj();
        self.ops(o, "im");
    }

    /// An owned tail value (a call result or a fresh literal) leaving the
    /// frame as the return: one credit received, one credit moved out.
    pub fn tail_owned_move(&mut self) {
        self.temp_move();
    }

    fn view_obj(&mut self) -> u32 {
        self.new_obj()
    }

    /// A view handed to a new holder: the route's `rc_inc` is the share
    /// (`a`), the holder takes it away (`m`).
    pub fn view_share_move(&mut self) {
        let o = self.view_obj();
        self.ops(o, "am");
    }

    /// #2755: `ops` on a view this frame reads without holding (a callback
    /// value an arm shares and releases again: `ad`). Returns the object, for
    /// a site that settles the share later ([`Self::temp_ops`]).
    pub fn view_ops(&mut self, ops: &str) -> u32 {
        let o = self.view_obj();
        self.ops(o, ops);
        o
    }

    /// A Bind of a view: the Bind route's `rc_inc_top` is the share, and
    /// the local is its owner from here on (its release is the local's).
    pub fn bind_view(&mut self, local: u32) {
        self.log(Ev::DecOld(local));
        let o = self.view_obj();
        self.ops(o, "a");
        self.log(Ev::Bind { local, obj: o, owner: true });
        let d = self.loop_depth;
        self.bound.insert(local, d);
    }
}

#[path = "witness_rest.rs"]
mod rest;

#[path = "witness_gate.rs"]
mod gate;
pub use gate::{effect_subset, straightline_subset, top_let_subset};
pub(crate) use gate::binds_a_local;

type Sink = Mutex<Option<Vec<(String, Cert)>>>;

#[path = "witness_cert.rs"]
mod cert;
use cert::render_log;
pub(crate) use cert::Cert;

fn sink() -> &'static Sink {
    use std::sync::OnceLock;
    static SINK: OnceLock<Sink> = OnceLock::new();
    SINK.get_or_init(|| Mutex::new(None))
}

pub fn start_collecting() {
    *sink().lock().expect("witness sink") = Some(Vec::new());
    crate::witness::modes::start();
    crate::witness::bounds::start();
    crate::witness::init::start();
    crate::witness::fields::start();
    crate::witness::anchor::start();
    crate::witness::rc::start();
    crate::witness::decls::start();
}

/// The call-mode witness of every emission pass (#2758, witness_modes.rs):
/// `(pass, "<signatures>|<sites>")`, for `almide-verify call-modes`.
pub use modes::take as take_modes;

#[path = "witness_modes.rs"]
pub(crate) mod modes;

/// The bounds witness of every emission pass (#4005, witness_bounds.rs):
/// `(pass, stretches)`, for `almide-verify bounds`.
pub use bounds::take as take_bounds;

#[path = "witness_bounds.rs"]
pub(crate) mod bounds;

/// The init witness of every emission pass (#4013, witness_init.rs):
/// `(pass, sites)`, for `almide-verify init`.
pub use init::take as take_init;

#[path = "witness_init.rs"]
pub(crate) mod init;

/// The fields witness of every emission pass (#4013, #4279,
/// witness_fields.rs): `(pass, items)`, for `almide-verify fields`.
pub use fields::take as take_fields;

#[path = "witness_fields.rs"]
pub(crate) mod fields;

/// Where the ownership witness's RC events are (#4277, witness_rc.rs).
#[path = "witness_rc.rs"]
pub mod rc;

/// Where in the bytes each bounds / init event is (#4011 (d),
/// witness_anchor.rs).
#[path = "witness_anchor.rs"]
pub mod anchor;

/// The certificate bundle of one build's shipped pass (witness_bundle.rs):
/// the one producer `almide verify` and the corpus sweep share.
#[path = "witness_bundle.rs"]
pub mod bundle;

/// The per-pass declaration table the name and capability witnesses read
/// (#2759, witness_decls.rs).
#[path = "witness_decls.rs"]
pub mod decls;

#[path = "witness_frames.rs"]
mod frames;
pub(crate) use frames::{mark_pass, mark_shipped};
use frames::CONTEXT_MARK;
pub use frames::{
    take, take_by_pass, take_by_pass_with_context, take_shipped, take_with_shipped, Frames, PassFrame,
    CHECKED_PASS,
};

/// The ownership-path walk's work so far, process-wide (#4614): one per
/// node a path is stepped through, one per loop activation queued.
pub fn path_walk_steps() -> u64 {
    paths::steps()
}

/// Are the sinks armed? A module reused from a cache recorded nothing to
/// judge, so the run cache treats an armed build apart (#4836).
pub fn collecting() -> bool {
    sink().lock().expect("witness sink").is_some()
}

pub(crate) fn push(name: &str, cert: String) {
    push_cert(name, Cert::Text(cert));
}

fn push_cert(name: &str, cert: Cert) {
    if let Some(v) = sink().lock().expect("witness sink").as_mut() {
        v.push((name.to_string(), cert));
    }
}

pub(crate) fn push_recorded(name: &str, w: WitnessRecorder) {
    if !collecting() {
        return;
    }
    push(CONTEXT_MARK, w.context().to_string());
    push_cert(name, w.into_cert());
}

/// The certificate prefix of a DECLINED frame — the measurement channel
/// (#1696 step 4): `!decline:<reason>`, one space-free reason tag. The
/// floor test counts these and fails on neither; only `!poison` fails.
pub const DECLINE_PREFIX: &str = "!decline:";

pub(crate) fn push_decline(name: &str, reason: &str) {
    push(name, format!("{DECLINE_PREFIX}{reason}\n"));
}

pub(crate) fn decline_unrecorded(name: &str, reason: &str) {
    if collecting() {
        push_decline(name, reason);
    }
}

#[path = "witness_helper.rs"]
pub(crate) mod helper;

use crate::{Scalar, SliceTy};

pub(crate) fn heapish_ret(t: SliceTy) -> bool {
    !matches!(t, SliceTy::Unit | SliceTy::Scalar(Scalar::Int | Scalar::Float | Scalar::Bool))
}

#[cfg(test)]
#[path = "witness_tests.rs"]
mod tests;

#[path = "witness_recorder_tail.rs"]
mod recorder_tail;
pub use recorder_tail::balanced;
