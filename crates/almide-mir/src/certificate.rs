use crate::{CallArg, Capability, MirFunction, Op, PrimKind, ValueId};
use std::collections::{BTreeMap, BTreeSet};

/// The name-totality witness (proofs/NameTotality.v, the 2nd flight-grade
/// property): the DEFINED value ids (params + op results) and the USED value ids
/// (operands/args). The kernel-proven `check_names` accepts iff `used ⊆ defined`
/// — i.e. no dangling MIR reference (a use of an undefined value = undefined
/// behavior). Emitted like the ownership certificate, for the proven checker.
pub struct NameWitness {
    pub defined: Vec<ValueId>,
    pub used: Vec<ValueId>,
}

/// Serialize the name-totality witness in the format `proofs/NameTotality.v`'s
/// `check_names_cert` parses: `<defined ids>|<used ids>` (space-separated nats).
/// The proven checker accepts iff `used ⊆ defined` (no dangling reference).
pub fn name_witness_string(func: &MirFunction) -> String {
    let w = name_witness(func);
    format!(
        "{}|{}",
        sorted_dedup_ids(w.defined.iter().map(|x| x.0)),
        sorted_dedup_ids(w.used.iter().map(|x| x.0))
    )
}

fn sorted_dedup_ids(ids: impl Iterator<Item = u32>) -> String {
    let mut v: Vec<u32> = ids.collect();
    v.sort_unstable();
    v.dedup();
    v.iter()
        .map(|x| x.to_string())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Collect the (defined, used) value ids of a function for name-totality.
/// Duplicates are harmless — the proven checker is set-membership.
pub fn name_witness(func: &MirFunction) -> NameWitness {
    let mut w = NameWitness {
        defined: func.params.iter().map(|p| p.value).collect(),
        used: Vec::new(),
    };
    for op in &func.ops {
        w.record(op);
    }
    if let Some(r) = func.ret {
        w.used.push(r);
    }
    w
}

impl NameWitness {
    fn record(&mut self, op: &Op) {
        match op {
            Op::Alloc { dst, .. } | Op::Const { dst } | Op::ConstInt { dst, .. } => {
                self.define(*dst)
            }
            Op::FuncRef { dst, .. } => self.define(*dst),
            Op::Dup { dst, src } => {
                self.define(*dst);
                self.use_one(*src);
            }
            Op::Pure { dst, uses } => {
                self.define(*dst);
                self.use_many(uses.iter().copied());
            }
            Op::IntBinOp { dst, a, b, .. } => {
                self.define(*dst);
                self.use_many([*a, *b]);
            }
            Op::Prim { dst, args, .. } => {
                self.define_opt(*dst);
                self.use_many(args.iter().copied());
            }
            Op::Call { dst, args, .. }
            | Op::CallFn { dst, args, .. }
            | Op::CallImport { dst, args, .. } => {
                self.define_opt(*dst);
                self.use_call_args(args);
            }
            Op::CallIndirect {
                dst,
                table_idx,
                args,
                ..
            } => {
                self.define_opt(*dst);
                self.use_one(*table_idx);
                self.use_call_args(args);
            }
            Op::ListLit { dst, elems } => {
                self.define(*dst);
                self.use_many(elems.iter().copied());
            }
            Op::ListGetScalar { dst, list, idx } => {
                self.define(*dst);
                self.use_many([*list, *idx]);
            }
            _ => self.record_control(op),
        }
    }

    fn record_control(&mut self, op: &Op) {
        match op {
            Op::Charge { .. } | Op::ChargeDyn { .. } => {}
            Op::LoopStart | Op::LoopEnd => {}
            Op::Drop { v }
            | Op::DropListStr { v }
            | Op::DropValue { v }
            | Op::DropListValue { v }
            | Op::DropListStrValue { v }
            | Op::DropListStrStr { v }
            | Op::DropListIntStr { v }
            | Op::DropListStrInt { v }
            | Op::DropResultListValue { v }
            | Op::DropResultValue { v }
            | Op::DropResultStrInt { v }
            | Op::DropResultValueInt { v }
            | Op::DropResultListValueInt { v }
            | Op::DropResultListStrInt { v }
            | Op::DropResultListStr { v }
            | Op::DropListListStr { v }
            | Op::DropVariant { v, .. }
            | Op::DropWrapperRec { v, .. }
            | Op::Consume { v }
            | Op::Borrow { v }
            | Op::MakeUnique { v }
            | Op::LoopBreakUnless { cond: v } => self.use_one(*v),
            Op::IfThen { cond, dst } => {
                self.use_one(*cond);
                self.define_opt(*dst);
            }
            Op::Else { val } | Op::EndIf { val } | Op::Return { val } => {
                self.use_many(val.iter().copied())
            }
            Op::SetLocal { local, src } => self.use_many([*local, *src]),
            Op::ListSetScalar { list, idx, val } => self.use_many([*list, *idx, *val]),
            _ => unreachable!("record_control reached a value-producing op"),
        }
    }

    fn define(&mut self, v: ValueId) {
        self.defined.push(v);
    }

    fn define_opt(&mut self, v: Option<ValueId>) {
        if let Some(v) = v {
            self.defined.push(v);
        }
    }

    fn use_one(&mut self, v: ValueId) {
        self.used.push(v);
    }

    fn use_many(&mut self, vs: impl IntoIterator<Item = ValueId>) {
        self.used.extend(vs);
    }

    fn use_call_args(&mut self, args: &[CallArg]) {
        for a in args {
            if let CallArg::Handle(v) | CallArg::Scalar(v) = a {
                self.used.push(*v);
            }
        }
    }
}

/// The capability-bound witness (proofs/CapabilityBound.v, the 4th flight-grade
/// property): the DECLARED capability allowlist (the function's effect
/// signature) and the USED capabilities (those its body's runtime calls reach).
/// The kernel-proven `check_caps` accepts iff `used ⊆ allowed` — i.e. the
/// function reaches no host effect it did not declare (the sandbox promise).
pub struct CapWitness {
    pub allowed: Vec<Capability>,
    pub used: Vec<Capability>,
}

fn funcref_name(func: &MirFunction, v: ValueId) -> Option<&str> {
    func.ops.iter().find_map(|op| match op {
        Op::FuncRef { dst, name } if *dst == v => Some(name.as_str()),
        _ => None,
    })
}

pub fn cap_witness(func: &MirFunction) -> CapWitness {
    let mut used: Vec<Capability> = Vec::new();
    for op in &func.ops {
        if let Op::CallImport { target, .. } = op {
            used.extend(crate::native_foreign::import_caps(*target));
        }
        cap_witness_op_call(op, &mut used);
        cap_witness_op_host_call(op, &mut used);
        cap_witness_op_prim_floor(op, &mut used);
        cap_witness_op_call_indirect(func, op, &mut used);
    }
    CapWitness {
        allowed: func.declared_caps.clone(),
        used,
    }
}

fn cap_witness_op_host_call(op: &Op, used: &mut Vec<Capability>) {
    if let Op::CallFn { name, .. } = op {
        used.extend_from_slice(crate::host_ops::host_op_capabilities(name));
    }
}

fn cap_witness_op_call(op: &Op, used: &mut Vec<Capability>) {
    if let Op::Call { func: rt, .. } = op {
        if let Some(cap) = rt.capability() {
            used.push(cap);
        }
    }
}

fn cap_witness_op_prim_floor(op: &Op, used: &mut Vec<Capability>) {
    let Op::Prim { kind, .. } = op else { return };
    if let Some(cap) = prim_floor_capability(kind) {
        used.push(cap);
    }
}

fn prim_floor_capability(kind: &crate::PrimKind) -> Option<Capability> {
    use crate::PrimKind as P;
    let cap = match kind {
        P::FdWrite => Capability::Stdout,
        P::RandomGet => Capability::Entropy,
        P::ArgsGetList | P::EnvGet => Capability::CliArgs,
        P::ReadTextFile | P::ReadBytesFile | P::ReadDir | P::PathExists | P::PathFilestat
        | P::PathFilestatNoFollow => Capability::FsRead,
        P::WriteTextFile | P::MakeDir | P::RemoveAll | P::Rename => Capability::FsWrite,
        P::ClockTimeGet => Capability::Clock,
        P::ReadLine | P::ReadNBytes => Capability::Stdin,
        _ => return None,
    };
    Some(cap)
}

fn cap_witness_op_call_indirect(func: &MirFunction, op: &Op, used: &mut Vec<Capability>) {
    if let Op::CallIndirect { table_idx, .. } = op {
        if funcref_name(func, *table_idx).is_none() {
            used.push(Capability::Stdout);
        }
    }
}

/// Serialize the capability witness in the format `proofs/CapabilityBound.v`'s
/// `check_caps_cert` parses: `<allowed ids>|<used ids>` (space-separated
/// registry ids, via [`Capability::id`]). The proven checker accepts iff
/// `used ⊆ allowed` (no undeclared host effect).
pub fn cap_witness_string(func: &MirFunction) -> String {
    let w = cap_witness(func);
    format!(
        "{}|{}",
        sorted_dedup_ids(w.allowed.iter().map(|c| c.id())),
        sorted_dedup_ids(w.used.iter().map(|c| c.id()))
    )
}

/// The capabilities a function reaches TRANSITIVELY: its direct caps (its own
/// runtime calls) plus those of every function it calls via [`Op::CallFn`], to a
/// fixpoint. `program` maps a function name to its MIR; `visited` breaks cycles.
/// This is the COMPILER-side reachability fold — the proven checker re-verifies
/// the result by the per-call-site subset rule (`check_caps`), so a program is
/// rejected for a capability a CALLEE reaches even with no direct effect.
///
/// NOTE (honest scope): a callee NOT in `program` (out of the lowering subset)
/// contributes no caps here — sound only when every reachable function lowers;
/// treating an unknown callee as reaching ANY capability (conservative reject)
/// is the hardening that makes it sound in general.
pub fn reachable_caps(
    name: &str,
    program: &BTreeMap<String, MirFunction>,
    visited: &mut std::collections::BTreeSet<String>,
) -> Vec<Capability> {
    let mut caps: Vec<Capability> = Vec::new();
    if !visited.insert(name.to_string()) {
        return caps;
    }
    let func = match program.get(name) {
        Some(f) => f,
        None => return caps,
    };
    caps.extend(cap_witness(func).used);
    for op in &func.ops {
        if let Op::CallFn { name: callee, .. } = op {
            caps.extend(reachable_caps(callee, program, visited));
        }
        if let Op::FuncRef { name: callee, .. } = op {
            caps.extend(reachable_caps(callee, program, visited));
        }
    }
    caps
}

/// The TRANSITIVE capability witness for a caller: `<declared ids>|<reachable
/// ids>` (reachable = direct ∪ all callees' caps, transitively). The proven
/// `check_caps_cert` accepts iff `reachable ⊆ declared` — the per-call-site
/// subset rule applied across the call graph, with the checker doing only the
/// subset (the compiler did the reachability fold).
pub fn transitive_cap_witness_string(
    func: &MirFunction,
    program: &BTreeMap<String, MirFunction>,
) -> String {
    let mut visited = std::collections::BTreeSet::new();
    let reachable = reachable_caps(func.name.as_str(), program, &mut visited);
    format!(
        "{}|{}",
        sorted_dedup_ids(func.declared_caps.iter().map(|c| c.id())),
        sorted_dedup_ids(reachable.iter().map(|c| c.id()))
    )
}

const SENTINEL_CAP: u32 = 1_000_000;

/// Emit the TRANSITIVE capability witness as a CALL GRAPH for the kernel-proven
/// `check_prog_cert` (proofs/CapabilityReach.v): functions `;`-separated, each
/// `<declared ids>|<direct ids>|<callee indices>`, callees as 0-based indices into the
/// emitted (sorted-by-name) order. Unlike [`transitive_cap_witness_string`] — which makes the
/// COMPILER fold reachability and emits the result — this emits only the GRAPH, and the proven
/// checker COMPUTES the transitive reach and checks `reach ⊆ declared` per function. The
/// reachability fold thus moves OUT of the untrusted compiler INTO the proof.
///
/// An unknown / cross-file / `is_elided` callee (whose effects this graph cannot see) is
/// pointed at a sentinel UNIVERSE node (appended last) that directly reaches [`SENTINEL_CAP`],
/// a capability no real function declares — so any caller transitively reaching it is REJECTED.
/// This is the same conservative direction as [`reaches_capability_or_unknown`], now decided by
/// the proof. UNIVERSE declares the sentinel itself, so it passes its own `reach ⊆ declared`.
pub fn program_cap_graph_witness(
    program: &BTreeMap<String, MirFunction>,
    is_known_free: &dyn Fn(&str) -> bool,
    is_elided: &dyn Fn(&str) -> bool,
) -> String {
    let names: Vec<&str> = program.keys().map(|s| s.as_str()).collect();
    let index_of: BTreeMap<&str, usize> = names.iter().enumerate().map(|(i, n)| (*n, i)).collect();
    let universe = names.len();
    let mut fns: Vec<String> = Vec::with_capacity(names.len() + 1);
    for name in &names {
        let func = &program[*name];
        let mut callees: Vec<usize> = Vec::new();
        if is_elided(name) {
            callees.push(universe);
        }
        for op in &func.ops {
            let callee = match op {
                Op::CallFn { name: c, .. } | Op::FuncRef { name: c, .. } => Some(c.as_str()),
                _ => None,
            };
            if let Some(c) = callee {
                if let Some(&idx) = index_of.get(c) {
                    callees.push(idx);
                } else if !is_known_free(c) {
                    callees.push(universe);
                }
            }
        }
        let cs = sorted_dedup_ids(callees.iter().map(|i| *i as u32));
        fns.push(format!(
            "{}|{}|{}",
            sorted_dedup_ids(func.declared_caps.iter().map(|c| c.id())),
            sorted_dedup_ids(cap_witness(func).used.iter().map(|c| c.id())),
            cs
        ));
    }
    fns.push(format!("{}|{}|", SENTINEL_CAP, SENTINEL_CAP));
    fns.join(";")
}

/// Project the `almide.toml [permissions].allow` MANIFEST vocabulary (the
/// production permission strings `cli::check_permissions` consumes: `IO` /
/// `Rand` / `Env` / `Time` / …) onto the MIR [`Capability`] registry. This is
/// the DECLARED side of the capability witness when a manifest exists — the
/// operator's written bound, not the vacuous effect-fn-declares-everything
/// default. `Net` projects to [`Capability::Net`], the capability the http host
/// ops reach (`crate::host_ops`). Effects with no modeled MIR capability yet
/// (`Fan`) project to nothing: they cannot silently widen the bound.
pub fn manifest_caps(allow: &[String]) -> Vec<Capability> {
    use almide_ir::effect::Effect;
    let mut caps: Vec<Capability> = Vec::new();
    for leaf in allow.iter().filter_map(|p| Effect::granted_by(p)).flatten() {
        if let Some(c) = leaf_capability(leaf).filter(|c| !caps.contains(c)) {
            caps.push(c);
        }
    }
    caps
}

pub fn leaf_capability(leaf: almide_ir::effect::Effect) -> Option<Capability> {
    use almide_ir::effect::Effect;
    match leaf {
        Effect::FsRead => Some(Capability::FsRead),
        Effect::FsWrite => Some(Capability::FsWrite),
        Effect::IoStdin => Some(Capability::Stdin),
        Effect::IoStdout | Effect::IoStderr => Some(Capability::Stdout),
        Effect::EnvRead | Effect::EnvWrite => Some(Capability::CliArgs),
        Effect::Proc => Some(Capability::Process),
        Effect::Time => Some(Capability::Clock),
        Effect::Rand => Some(Capability::Entropy),
        Effect::NetFetch | Effect::NetListen => Some(Capability::Net),
        Effect::Kv => Some(Capability::Kv),
        Effect::Wasm => Some(Capability::Wasm),
        Effect::System => Some(Capability::System),
        Effect::Fan | Effect::Abort => None,
    }
}

/// Refine an EFFECT function's declared capability bound to the manifest
/// (`[permissions].allow` → `effect fn` declares ONLY those capabilities — the
/// roadmap's Phase-1 semantics on the witness path). A pure `fn` keeps ∅: a
/// manifest can never GRANT host access the effect system denies (the
/// pure-stays-pure soundness floor is untouched). Before this refinement an
/// `effect fn` declared every modeled capability, so `used ⊆ declared` could
/// never REJECT it — the manifest makes the sandbox promise non-vacuous.
pub fn apply_manifest_caps(func: &mut MirFunction, allow: &[String]) {
    if func.declared_caps.contains(&Capability::Foreign) {
        let granted = manifest_caps(allow);
        func.declared_caps.retain(|cap| *cap == Capability::Foreign || granted.contains(cap));
    } else if !func.declared_caps.is_empty() {
        func.declared_caps = manifest_caps(allow);
    }
}

const MODE_BORROW: u32 = 0;

/// Emit the CALL-MODE SIGNATURE witness for the kernel-proven `check_modes_cert`
/// (proofs/CallModes.v, certificate format v1 brick 2c): `<sigs>|<sites>` —
/// signatures `;`-separated in the emitted (sorted-by-name) function order, each
/// the space-separated heap-param modes of that function; call sites
/// `;`-separated, each `<callee index> <actual modes…>`. The proven checker
/// accepts iff every site's actual modes EQUAL its callee's declared signature —
/// the ground fact that makes per-function ownership certs COMPOSE
/// (`CallModes.check_fill_sound`): a callee that assumed move while its caller
/// assumed borrow (both per-function-balanced, inlined = double-free) can no
/// longer slip through.
///
/// Honest scope: [`Op::CallFn`] sites, plus [`Op::CallIndirect`] sites via the
/// POSSIBLE-CALLEE set (brick 5c). A runtime [`Op::Call`] follows the fixed
/// borrow-args/owned-result convention (a renderer contract, not a per-function
/// signature). An out-of-program callee with a KNOWN calling convention
/// (`is_known_convention` — the caller's policy, e.g. dotted self-hosted stdlib
/// names, purity-gated at lowering and borrowing their heap args by the same
/// renderer contract as [`Op::Call`]) is omitted; any OTHER unknown /
/// cross-file callee gets an out-of-range index, which the checker REJECTS
/// (conservative, same discipline as the caps graph's universe node).
///
/// CLOSURE SIGNATURES (brick 5c): a [`Op::CallIndirect`] dispatches through a
/// funcref whose runtime target the caller cannot name — but every funcref
/// VALUE originates from some [`Op::FuncRef`] in the program (the closure-table
/// ground truth, the same fact the caps fold uses at FuncRef creation). The
/// site's possible-callee set = the FuncRef targets whose param SHAPE matches
/// the site (arity + per-position heapness — the `call_indirect` type gate
/// traps on any other target, fail-stop). The witness emits ONE agreement row
/// PER POSSIBLE CALLEE — `forallb site_ok` in the proven checker then IS the
/// "agreement against every member of the set" Forall lift, with no new Coq
/// surface. A site whose set is EMPTY, or reaching a FuncRef target that never
/// lowered (its signature unseeable), emits the out-of-range sentinel —
/// conservative REJECT, never a silent skip.
pub fn call_modes_witness(
    program: &BTreeMap<String, MirFunction>,
    is_known_convention: &dyn Fn(&str) -> bool,
) -> String {
    let names: Vec<&str> = program.keys().map(|s| s.as_str()).collect();
    let index_of: BTreeMap<&str, usize> = names.iter().enumerate().map(|(i, n)| (*n, i)).collect();
    let unknown = names.len();
    let sigs = call_modes_witness_sigs(program, &names);
    let (table_targets, table_unseeable) = call_modes_witness_func_table(program, &names);
    let sites = call_modes_witness_sites(
        program,
        &names,
        &index_of,
        unknown,
        is_known_convention,
        (&table_targets, table_unseeable),
    );
    format!("{}|{}", sigs.join(";"), sites.join(";"))
}

/// Conservative transitive capability-reachability — the SOUND basis for a
/// corpus capability gate across `Op::CallFn` edges. A function's empty (direct)
/// capability witness is a sound claim of effect-freedom ONLY if this returns
/// `false`: the direct witness alone misses what a CALLEE reaches, and
/// [`reachable_caps`] treats an unknown callee as contributing ∅ — unsound for an
/// effectful one (its honest-scope caveat). This closes that hole conservatively.
///
/// Returns `true` if `name` reaches a host capability DIRECTLY (it has an
/// `Op::Call` whose `RtFn` bears one) or through ANY `Op::CallFn` callee that is
/// not provably effect-free. A callee NOT in `program` is provably free only when
/// `is_known_free(callee)` — the CALLER supplies that policy (e.g. variant
/// constructors, known effect-free builtins, purity-gated stdlib `Module` calls).
/// Any other unknown callee (a walled or cross-file user function whose effects
/// are unseen) is treated as reaching a capability — the conservative direction,
/// so a gate built on this NEVER over-accepts. `visited` breaks cycles.
///
/// `is_elided(name)` reports a function whose source had MORE call nodes than its
/// MIR has call-ops — i.e. a call ELIDED by Opaque lowering (a list element, a
/// ctor payload, a BinOp operand). An elided call's effects are absent from
/// `func.ops`, so this fold cannot see them; such a function (and so any caller)
/// is conservatively TAINTED — its capability witness is incompletely captured
/// and must not be claimed safe.
pub fn reaches_capability_or_unknown(
    name: &str,
    program: &BTreeMap<String, MirFunction>,
    is_known_free: &dyn Fn(&str) -> bool,
    is_elided: &dyn Fn(&str) -> bool,
    visited: &mut std::collections::BTreeSet<String>,
) -> bool {
    if !visited.insert(name.to_string()) {
        return false;
    }
    let func = match program.get(name) {
        Some(f) => f,
        None => return !is_known_free(name),
    };
    if is_elided(name) {
        return true;
    }
    if !cap_witness(func).used.is_empty() {
        return true;
    }
    func.ops.iter().any(|op| match op {
        Op::CallFn { name: callee, .. } => {
            reaches_capability_or_unknown(callee, program, is_known_free, is_elided, visited)
        }
        Op::FuncRef { name: callee, .. } => {
            reaches_capability_or_unknown(callee, program, is_known_free, is_elided, visited)
        }
        _ => false,
    })
}

/// The transitive reachable capabilities of `name`, or `None` if its `Op::CallFn`
/// closure hits an UNANALYZABLE callee — an unknown/cross-file callee (not in
/// `program` and not `is_known_free`) or one with an ELIDED call (`is_elided`)
/// whose effects are absent from its MIR. A `None` function cannot be capability-
/// verified (its reachable set is incomplete, so a hidden effect could exceed any
/// declared bound). A `Some(set)` function's effects are FULLY known: the gate
/// then emits `<declared>|<set>` and the proven `check_caps_cert` verifies
/// `set ⊆ declared` — so an EFFECTFUL function is verified against its OWN declared
/// capability bound, not merely excluded for touching a capability. This is the
/// set-valued counterpart of [`reaches_capability_or_unknown`].
pub fn reachable_caps_or_tainted(
    name: &str,
    program: &BTreeMap<String, MirFunction>,
    is_known_free: &dyn Fn(&str) -> bool,
    is_elided: &dyn Fn(&str) -> bool,
    visited: &mut std::collections::BTreeSet<String>,
) -> Option<Vec<Capability>> {
    if !visited.insert(name.to_string()) {
        return Some(Vec::new());
    }
    let func = match program.get(name) {
        Some(f) => f,
        None => {
            return if is_known_free(name) {
                Some(Vec::new())
            } else {
                None
            }
        }
    };
    if is_elided(name) {
        return None;
    }
    let mut caps = cap_witness(func).used;
    for op in &func.ops {
        if let Op::CallFn { name: callee, .. } = op {
            caps.extend(reachable_caps_or_tainted(callee, program, is_known_free, is_elided, visited)?);
        }
        if let Op::FuncRef { name: callee, .. } = op {
            caps.extend(reachable_caps_or_tainted(callee, program, is_known_free, is_elided, visited)?);
        }
    }
    Some(caps)
}

#[derive(Default)]
struct BranchFrame {
    then_ev: BTreeMap<ValueId, String>,
    else_ev: BTreeMap<ValueId, String>,
    order: Vec<ValueId>,
    in_else: bool,
}

include!("certificate_b.rs");
include!("certificate_c.rs");
include!("certificate_native_calls.rs");
