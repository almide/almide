#!/usr/bin/env bash
# STDLIB PURITY DRIFT GATE — the non-recurring gate for brick #47 (sound stdlib
# Module-call lowering). almide-mir lowers a `<module>.<func>` stdlib call into
# the value-semantics subset ONLY when the callee is provably PURE (reaches no
# host capability), because the proven capability checker derives `used` caps
# only from `Op::Call`'s typed RtFn — an effectful stdlib call lowered as a bare
# `Op::CallFn` would silently omit its capability = accept-but-unsafe. The set of
# pure modules is what `crates/almide-mir/src/purity.rs::is_pure_module` admits:
# the public modules whose `// @module` line says `effects = "pure"` (#5148;
# generated/modules.rs's `PURE_MODULES` in crates/almide-types) and the module
# parts of purity.rs's own `PURE_MODULES`. Below, PURE_MODULES is the two together.
#
# This gate makes the DANGEROUS DRIFT structurally impossible to ship:
#
#   (1) PURITY: every module in PURE_MODULES declares ZERO `effect fn` in its
#       stdlib/<module>.almd source. If a currently-pure module ever GAINS an
#       `effect fn`, this fails — so a pure→effectful transition cannot silently
#       keep the module on the admit-list (the exact accept-but-unsafe hazard).
#   (2) EXISTENCE: every PURE_MODULES entry names a real stdlib/<module>.almd
#       (no typo / stale entry that would wall nothing or, worse, admit a name
#       the frontend resolves elsewhere).
#   (3) COMPLETENESS: every stdlib/*.almd module is CLASSIFIED — PURE (in the
#       registry), EFFECTFUL (declares `effect fn`), or IMPURE-PLAIN (listed here
#       with a justification: reaches the host WITHOUT the keyword, which
#       under-approximates). A new, unclassified module FAILS — forcing an
#       explicit pure-or-walled decision rather than a silent default-to-pure.
#
# Mirrors the spirit of scripts/check-rt-oracle-registry.sh and the #34 claim-
# drift gate: a soundness-relevant registry is mechanically re-derived from its
# single source (the `effect` keyword) and any divergence is a hard failure.
set -euo pipefail

# Byte-order collation, pinned: `sort`'s last-resort comparison follows the ambient
# locale, so an unpinned sort produces different output on differently-configured
# machines. #1031 caught docs/roadmap/README.md changing row order with no content change.
export LC_ALL=C
cd "$(dirname "$0")"
ROOT="$(cd .. && pwd)"
# F6-2: identity of the evidence — stamp + verify the toolchain (see proofs/lib/stamp.sh).
source "$ROOT/proofs/lib/stamp.sh"
stamp_toolchain "$ROOT" || exit 1

PURITY_RS="$ROOT/crates/almide-mir/src/purity.rs"
MODULES_RS="$ROOT/crates/almide-types/src/generated/modules.rs"
STDLIB="$ROOT/stdlib"

fail=0
note() { echo "  $*"; }
err() { echo "FAIL: $*" >&2; fail=1; }

# IMPURE-PLAIN: modules with ZERO `effect fn` that nonetheless reach the host (the
# `effect` keyword under-approximates). Walled wholesale in purity.rs by simple
# absence from PURE_MODULES; enumerated HERE only so the completeness check can
# tell "intentionally walled, justified" from "unclassified new module".
declare -A IMPURE_PLAIN=(
  [testing]="assert_* print failures / abort the process — Stdout + process effect"
  [datetime]="now()/monotonic_ns() read the wall clock — a nondeterministic host source"
  [prim]="the v1 primitive floor — raw memory load/store + the fd_write host call (unsafe, reaches Stdout). v1 intercepts prim.* to Op::Prim BEFORE the purity gate, and Op::Prim{FdWrite} carries Capability::Stdout in cap_witness, so caps stay counted; this entry just keeps the registry complete (prim is never admitted as pure)."
  [print_str]="the self-hosted println implementation (v1 runtime) — writes to stdout via prim.fd_write, so it reaches Stdout. Not a user-facing module; auto-linked when a program prints."
  [eprintln]="the self-hosted bare eprintln implementation (v1 runtime) — print_str's STDERR twin: writes the string + newline to fd 2 via prim.fd_write, so it reaches the stderr output capability. Rides under every non-test assert desugar (ALS-T18) and user eprintln. Not a user-facing module; auto-linked when a program writes stderr."
  [io_print]="the self-hosted io.print implementation (v1 runtime) — writes a string's bytes to stdout via prim.fd_write (no trailing newline, unlike print_str), so it reaches Capability::Stdout (the SAME cap as println, NOT a new one). A PLAIN fn (not 'effect fn', like print_str) so its bare Unit return is not effect-monad/Result wrapped. v1 intercepts io.print to this linked impl whose Op::Prim{FdWrite} carries Stdout in cap_witness (counted transitively), so a caller is caps-verified only if it declares Stdout (an effect fn). Not a user-facing module; auto-linked when a program calls io.print."
  [random_choice]="the self-hosted random.choice implementation (v1 runtime) — its __rc_rand helper reads host entropy via prim.random_get (Capability::Entropy, counted transitively through the linked impl), so a caller is caps-verified only if it declares Entropy (an effect fn). Not a pure module; auto-linked when a program calls random.choice."
  [random_shuffle]="the self-hosted random.shuffle implementation (v1 runtime) — its __rs_rand helper reads host entropy via prim.random_get (Capability::Entropy, counted transitively through the linked impl), so a caller is caps-verified only if it declares Entropy (an effect fn). Not a pure module; auto-linked when a program calls random.shuffle."
  [random_int]="the self-hosted random.int implementation (v1 runtime) — reads host entropy via prim.random_get, so it reaches Capability::Entropy. v1 intercepts random.int to this linked impl whose Op::Prim{RandomGet} carries Entropy in cap_witness (counted transitively), so a caller is caps-verified only if it declares Entropy (an effect fn). Not a pure module; auto-linked when a program calls random.int."
  [clock_now]="the self-hosted datetime.now + datetime.monotonic_ns implementations (v1 runtime) — read the host wall clock via prim.clock_time_get, so they reach Capability::Clock. PLAIN fns (not 'effect fn') so the bare i64 scalar returns are not effect-monad/Result wrapped (including the 8-aligned scratch window wasmtime's clock_time_get requires). Not a pure module; auto-linked when a program calls datetime.now / datetime.monotonic_ns."
  [random_float]="the self-hosted random.float implementation (v1 runtime) — reads host entropy via prim.random_get, so it reaches Capability::Entropy (the same floor as random_int; 53-bit / 2^53 uniform [0,1) construction). A PLAIN fn so the bare f64 scalar return is not Result wrapped. Not a pure module; auto-linked when a program calls random.float."
  [random_bytes]="the self-hosted random.bytes implementation (v1 runtime, C-394) — reads host entropy via prim.random_get (Capability::Entropy, the floor random_int reads) into a fresh n-byte Bytes. A PLAIN fn like random_int. Not a pure module; auto-linked when a program calls random.bytes."
  [io_write]="the self-hosted byte writers under io.write(io.stdout(), b) and io.write(io.stderr(), b) (the io.__write_stdout / io.__write_stderr leaves, v1 runtime) — write a payload's bytes to fd 1 / fd 2 via prim.fd_write, so they reach Capability::Stdout (the SAME cap as io.print and eprintln). Not a user-facing module; auto-linked when a program writes bytes."
  [uuid_wasm]="the wasm uuid.v7 stamp (the uuid.__v7_stamp leaf, #4307) — keeps the last stamp in a module-level var, the guest's one cell per instance, and returns a value that depends on every earlier call: process state, not a pure data transform. A PLAIN fn because the leaf answers a bare Int at its call site; the caller uuid.v7 is an effect fn (Time, Rand), so the capability is counted there."
  [io_read_n_bytes]="the self-hosted stdin read under io.read(io.stdin(), n) (the io.__read_stdin_bytes leaf, v1 runtime) — reads up to n bytes of standard input via prim.read_n_bytes, so it reaches Capability::Stdin (the SAME cap as io.read_line, NOT a new one), and packs them into Bytes. Not a user-facing module; auto-linked when a program reads stdin bytes."
)

# (A) Extract the admit-set from the two Rust consts. `prim`, the floor, declares
# itself pure (it charges nothing) and is_pure_module leaves it out.
names_of() { awk "/pub const $1:/{f=1} f{print} f&&/\\];/{exit}" "$2" | grep -oE '"[a-z0-9_]+"' | tr -d '"' | sort -u; }
declared_pure=$(names_of PURE_MODULES "$MODULES_RS" | grep -vx prim)
pure_parts=$(names_of PURE_MODULES "$PURITY_RS")
pure_modules=$(printf '%s\n' "$declared_pure" "$pure_parts" | sort -u)
if [ -z "$declared_pure" ] || [ -z "$pure_parts" ]; then
  err "could not extract PURE_MODULES from $MODULES_RS and PURE_MODULES from $PURITY_RS"
  echo; echo "STDLIB PURITY GATE: FAILED (registry unreadable)"; exit 1
fi
n_pure=$(echo "$pure_modules" | wc -l | tr -d ' ')
note "PURE_MODULES: $n_pure modules and module parts extracted"

has_effect_fn() { grep -qE '^[[:space:]]*effect[[:space:]]+fn[[:space:]]' "$1"; }

# The floor's host ops, read off their declarations (#4827): every `prim` fn
# marked `@prim_op(host)` in stdlib/prim.almd. A plain fn reaches the host
# without the `effect` keyword when its body calls one, so the keyword test
# above under-approximates; this one is read from the floor, not from names.
host_ops=$(awk '/^@prim_op\(host\)/{h=1; next} h && /^fn /{sub(/^fn /, ""); sub(/[[(].*/, ""); print; h=0}' "$STDLIB/prim.almd" | sort -u)
if [ -z "$host_ops" ]; then
  err "could not read any @prim_op(host) declaration from $STDLIB/prim.almd"
  echo; echo "STDLIB PURITY GATE: FAILED (floor unreadable)"; exit 1
fi
host_re="prim\\.($(paste -sd'|' - <<<"$host_ops"))[[:space:]]*\\("
reaches_host_op() { grep -nE "$host_re" "$1"; }
note "host ops declared by the floor: $(wc -l <<<"$host_ops" | tr -d ' ')"

# Fixture + control for the check above: a plain fn added to a pure module
# that writes a file through the floor is caught; the module itself is not.
fixture=$(mktemp)
{ cat "$STDLIB/string.almd"; echo 'fn sneaky(p: String) -> Int = prim.write_text_file(p, p)'; } > "$fixture"
reaches_host_op "$fixture" >/dev/null || err "self-test: a pure fn calling prim.write_text_file was not caught"
reaches_host_op "$STDLIB/string.almd" >/dev/null && err "self-test control: string.almd reads as reaching a host op"
rm -f "$fixture"

# (1)+(2) Every PURE module exists, declares zero `effect fn`, and calls no
# host op the floor declares.
for m in $pure_modules; do
  src="$STDLIB/$m.almd"
  if [ ! -f "$src" ]; then
    err "PURE_MODULES lists '$m' but $src does not exist (stale/typo)"
    continue
  fi
  if has_effect_fn "$src"; then
    n=$(grep -cE '^[[:space:]]*effect[[:space:]]+fn[[:space:]]' "$src")
    err "PURE module '$m' declares $n 'effect fn' — it reaches a host capability and must NOT be admitted (change its @module effects, or drop it from PURE_MODULES, or wall the effectful fns)"
  fi
  if hits=$(reaches_host_op "$src"); then
    err "PURE module '$m' calls a host op the floor declares (@prim_op(host)) — it reaches the host and must NOT be admitted: $(head -3 <<<"$hits" | tr '\n' ' ')"
  fi
  # A module cannot be both pure AND on the impure-plain wall list.
  if [ -n "${IMPURE_PLAIN[$m]+x}" ]; then
    err "module '$m' is in BOTH PURE_MODULES and IMPURE_PLAIN — contradictory classification"
  fi
done

# (3) Completeness: every stdlib module is PURE, EFFECTFUL, or justified IMPURE-PLAIN.
n_effectful=0
n_unclassified=0
for src in "$STDLIB"/*.almd; do
  m=$(basename "$src" .almd)
  if grep -qxF "$m" <<<"$pure_modules"; then
    continue # PURE (checked above)
  elif has_effect_fn "$src"; then
    n_effectful=$((n_effectful + 1)) # EFFECTFUL (walled by the keyword)
  elif [ -n "${IMPURE_PLAIN[$m]+x}" ]; then
    : # IMPURE-PLAIN (walled, justified)
  else
    err "stdlib module '$m' is UNCLASSIFIED — add it to PURE_MODULES, or write its @module line (if every fn is a pure data transform) or to IMPURE_PLAIN with a justification (it reaches the host without the 'effect' keyword)"
    n_unclassified=$((n_unclassified + 1))
  fi
done
note "EFFECTFUL (keyword) modules walled: $n_effectful"
note "IMPURE-PLAIN modules walled (justified): ${#IMPURE_PLAIN[@]}"

# Every justified IMPURE-PLAIN entry must still exist (no stale rows).
for m in "${!IMPURE_PLAIN[@]}"; do
  [ -f "$STDLIB/$m.almd" ] || err "IMPURE_PLAIN lists '$m' but $STDLIB/$m.almd no longer exists (stale)"
done

echo
if [ "$fail" -eq 0 ]; then
  echo "STDLIB PURITY GATE OK: every PURE_MODULES entry is keyword-pure and real;"
  echo "every stdlib module is classified (pure / effectful / justified impure-plain)."
else
  echo "STDLIB PURITY GATE: FAILED — a pure module reaches the host or a module is"
  echo "unclassified. Admitting it would emit an under-counted capability witness"
  echo "(accept-but-unsafe). Fix purity.rs / IMPURE_PLAIN above."
  exit 1
fi
