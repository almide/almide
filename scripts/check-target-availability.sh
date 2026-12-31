#!/usr/bin/env bash
set -euo pipefail
export LC_ALL=C
cd "$(dirname "$0")/.."
ALMIDE="${ALMIDE:-$PWD/target/release/almide}"
if ! "$ALMIDE" --version >/dev/null 2>&1; then
  if [ "${CI:-}" = "true" ]; then
    echo "::error::check-target-availability: almide binary not found"
    exit 1
  fi
  echo "check-target-availability: almide not built — SKIP"
  exit 0
fi
command -v python3 >/dev/null 2>&1 || { echo "python3 missing"; exit 1; }
if [ -n "${AVAIL_TSV_DIR:-}" ]; then
  tmp="$AVAIL_TSV_DIR"; mkdir -p "$tmp"
else
  tmp="$(mktemp -d)"; trap 'rm -rf "$tmp"' EXIT
fi

if [ "${AVAIL_EMBEDDED:-}" = "1" ] || [ "${CI:-}" = "true" ] && [ "${AVAIL_EMBEDDED:-}" != "0" ]; then
  LEGS="structural stock-p1 p3-component embedded"
else
  LEGS="structural stock-p1 p3-component"
fi
for leg in $LEGS; do
  if [ -n "${AVAIL_TSV_DIR:-}" ] && [ -s "$tmp/$leg.tsv" ]; then
    echo "check-target-availability: reusing $tmp/$leg.tsv"
    continue
  fi
  ALMIDE="$ALMIDE" python3 tools/target_availability_probe.py --leg "$leg" > "$tmp/$leg.tsv" || true
done

python3 - "$tmp" proofs/target-availability.toml $LEGS <<'PY'
import re
import sys

tmp, toml_path, legs = sys.argv[1], sys.argv[2], sys.argv[3:]
toml = open(toml_path).read()
ceiling = int(re.search(r"^pending_self_host_ceiling = (\d+)$", toml, re.M).group(1))
port_ceiling = int(re.search(r"^pending_port_ceiling = (\d+)$", toml, re.M).group(1))
CLASSES = ("pending-self-host", "pending-port", "native-only-forever", "host-capability")


def unprobed_ceiling(leg):
    key = "unprobed_ceiling_" + leg.replace("-", "_")
    m = re.search(rf"^{key} = (\d+)$", toml, re.M)
    if not m:
        print(f"::error::proofs/target-availability.toml has no `{key}` — every swept leg carries its unprobed ceiling")
        return None
    return int(m.group(1))


declared = {leg: set() for leg in legs}
reasons = {}
classes = {}
row_count = 0
fail = 0
for block in re.findall(r"\[\[unavailable\]\]\n(?:[a-z0-9_-]+ = .*\n)+", toml):
    fn = re.search(r'fn = "([^"]+)"', block).group(1)
    row_count += 1
    cls = re.search(r'^class = "([^"]*)"$', block, re.M)
    cls = cls.group(1) if cls else ""
    if cls not in CLASSES:
        print(f"::error::row {fn}: class {cls!r} is not one of {'/'.join(CLASSES)} — every row names its closure class (schema 3)")
        fail = 1
    classes[fn] = cls
    tagged_pending = re.search(r'^reason(?:-[a-z0-9-]+)? = "pending-self-host"$', block, re.M) is not None
    if tagged_pending and cls != "pending-self-host":
        print(f"::error::row {fn}: reason says pending-self-host but class is {cls!r} — the tag and the class cannot disagree")
        fail = 1
    if cls in ("native-only-forever", "host-capability"):
        j = re.search(r'^justification = "([^"]*)"$', block, re.M)
        if not j or len(j.group(1).split()) < 8:
            print(f"::error::row {fn}: {cls} without a justification sentence (why the fn cannot exist on that leg as specified)")
            fail = 1
    elif cls.startswith("pending-") and not re.search(r'^issue = "#\d+"$', block, re.M):
        print(f"::error::row {fn}: {cls} without an `issue` — a pending row names where it closes")
        fail = 1
    row_legs = re.findall(r'"([a-z0-9-]+)"', re.search(r"legs = \[(.*)\]", block).group(1))
    for leg_name, leg_cls in re.findall(r'^class-([a-z0-9-]+) = "([^"]*)"$', block, re.M):
        if leg_cls not in CLASSES:
            print(f"::error::row {fn}: class-{leg_name} {leg_cls!r} is not one of {'/'.join(CLASSES)}")
            fail = 1
        if leg_name not in row_legs:
            print(f"::error::row {fn}: class-{leg_name} names a leg the row does not declare")
            fail = 1
    shared =re.search(r'^reason = "([^"]*)"$', block, re.M)
    for leg in row_legs:
        per = re.search(rf'^reason-{leg} = "([^"]*)"$', block, re.M)
        reasons[(fn, leg)] = (per or shared).group(1) if (per or shared) else ""
        if leg in declared:
            declared[leg].add(fn)

probed = {}
for leg in legs:
    walls, oks, unprobed, errors = set(), set(), {}, {}
    for line in open(f"{tmp}/{leg}.tsv"):
        status, fn, detail = line.rstrip("\n").split("\t", 2)
        if status == "wall":
            walls.add(fn)
        elif status == "ok":
            oks.add(fn)
        elif status == "unprobed":
            unprobed[fn] = detail
        elif status == "error":
            errors[fn] = detail
    probed[leg] = len(walls) + len(oks) + len(unprobed) + len(errors)
    for fn in sorted(errors):
        print(f"::error::[{leg}] NOT PROBED — the synthesizer has no probe program for {fn}: {errors[fn]} (fix tools/target_availability_probe.py; a public fn is never skipped)")
        fail = 1
    for fn in sorted(walls - declared[leg]):
        print(f"::error::[{leg}] measured wall but UNDECLARED: {fn} — add \"{leg}\" to its row (with a reason) in proofs/target-availability.toml")
        fail = 1
    for fn in sorted(declared[leg] & oks):
        print(f"::error::[{leg}] declared unavailable but it SERVES now: {fn} — remove the leg from its row (the shrink direction)")
        fail = 1
    for fn in sorted(declared[leg] & set(unprobed)):
        print(f"::error::[{leg}] declared unavailable but UNPROBED now: {fn} — {unprobed[fn]}; the row claims what the probe cannot measure, remove the leg or fix the probe")
        fail = 1
    for fn in sorted(declared[leg]):
        if not reasons.get((fn, leg)):
            print(f"::error::[{leg}] reasonless declaration: {fn}")
            fail = 1
    for fn in sorted(unprobed):
        print(f"::notice::[{leg}] unprobed {fn}: {unprobed[fn]}")
    cap = unprobed_ceiling(leg)
    if cap is None:
        fail = 1
    elif len(unprobed) > cap:
        print(f"::error::[{leg}] unprobed grew: {len(unprobed)} > unprobed_ceiling {cap} — a fn the probe cannot reach must be reached (extend the synthesizer) or the ceiling raised consciously with a dated comment")
        fail = 1
    elif len(unprobed) < cap:
        print(f"::error::[{leg}] unprobed shrank to {len(unprobed)} — lower unprobed_ceiling_{leg.replace('-', '_')} to match (ratchet bookkeeping)")
        fail = 1

pending = sum(1 for c in classes.values() if c == "pending-self-host")
if pending > ceiling:
    print(f"::error::pending-self-host grew: {pending} > ceiling {ceiling} (the ratchet only shrinks)")
    fail = 1
if pending < ceiling:
    print(f"::error::pending-self-host shrank to {pending} — lower pending_self_host_ceiling to match (ratchet bookkeeping)")
    fail = 1
pending_port = sum(1 for c in classes.values() if c == "pending-port")
if pending_port > port_ceiling:
    print(f"::error::pending-port grew: {pending_port} > ceiling {port_ceiling} (the ratchet only shrinks)")
    fail = 1
if pending_port < port_ceiling:
    print(f"::error::pending-port shrank to {pending_port} — lower pending_port_ceiling to match (ratchet bookkeeping)")
    fail = 1
forever = sum(1 for c in classes.values() if c == "native-only-forever")
host_cap = sum(1 for c in classes.values() if c == "host-capability")

if not fail:
    per = ", ".join(f"{leg}={len(declared[leg])}" for leg in legs)
    swept = ", ".join(f"{leg}={probed[leg]}" for leg in legs)
    print(f"target-availability OK ({row_count} rows; fns swept per leg: {swept}; declared walls per leg: {per}; "
          f"classes: pending-self-host {pending}/{ceiling}, pending-port {pending_port}/{port_ceiling}, "
          f"native-only-forever {forever}, host-capability {host_cap}; two directions agree per swept leg).")
sys.exit(fail)
PY
