#!/usr/bin/env bash
set -euo pipefail
export LC_ALL=C
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
LEDGER="$ROOT/proofs/gate-verification.toml"

python3 - "$ROOT" "$LEDGER" <<'EOF'
import os
import re
import subprocess
import sys
import tomllib

root, ledger_path = sys.argv[1], sys.argv[2]
enumerated = set(
    subprocess.run(
        ["bash", "-c",
         "cd \"$1\" && { ls scripts/check-*.sh; ls scripts/release-seal.sh "
         "scripts/fuzz-night-verdict.sh; ls proofs/*.sh | grep -v '^proofs/lib/'; } | sort -u",
         "_", root],
        capture_output=True, text=True, check=True).stdout.split())

GATES_MAIN = "tools/almide-gates/src/main.almd"
main_src = open(f"{root}/{GATES_MAIN}", encoding="utf-8").read()
body = main_src[main_src.index("let body = match cmd {"):]
subcommands = sorted(set(re.findall(r'^\s{4}"([a-z0-9-]+)" =>', body, re.M)))
if len(subcommands) < 5:
    print(f"GATE VERIFICATION LEDGER FAIL — only {len(subcommands)} almide-gates subcommand(s) "
          f"found in {GATES_MAIN}; the dispatch shape changed and the enumeration went blind",
          file=sys.stderr)
    sys.exit(1)
enumerated |= {f"tools/almide-gates:{c}" for c in subcommands}

CONSUMERS = sorted(
    os.path.join(".github/workflows", f)
    for f in os.listdir(os.path.join(root, ".github/workflows")) if f.endswith(".yml")
) + ["lefthook.yml"]
NOT_INVOCATION = re.compile(r'^\s*(?:-\s*)?(?:glob|key|restore-keys|paths|paths-ignore)\s*:')
SCRIPT_REF = re.compile(r'(?<![\w/.-])(?:[\w.-]+/)?((?:scripts|proofs|tools)/[\w./-]+\.(?:sh|py))')
invoked = {}
for c in CONSUMERS:
    for line in open(os.path.join(root, c), encoding="utf-8"):
        if line.lstrip().startswith("#") or NOT_INVOCATION.match(line):
            continue
        for m in SCRIPT_REF.finditer(line):
            invoked.setdefault(m.group(1), set()).add(c)

VOCAB = {"KERNEL_PROVEN", "MUTATION_TESTED", "NEGATIVE_TESTED", "EXERCISED", "UNVERIFIED"}
READS = {"structured", "scalar", "UNCLASSIFIED"}

UNWIRED = "UNWIRED"

def names_gate(consumer_text, gate_path):
    if gate_path.startswith("tools/almide-gates:"):
        cmd = gate_path.split(":", 1)[1]
        return re.search(r"almide-gates\S*\s+(?:--\s+)?" + re.escape(cmd) + r"\b", consumer_text) is not None \
            or ("almide-gates/src/main.almd" in consumer_text
                and re.search(r'\btwin(?:_env)?\(&\["' + re.escape(cmd) + '"', consumer_text) is not None)
    return os.path.basename(gate_path) in consumer_text

RATCHET_RE = re.compile(r'-baseline\.txt|\bMAX_[A-Z_]+=[0-9]|_ceiling\b')

def is_ratchet(gate_path):
    fp = os.path.join(root, gate_path)
    if not gate_path.endswith(".sh") or not os.path.isfile(fp):
        return False
    return bool(RATCHET_RE.search(open(fp, encoding="utf-8", errors="replace").read()))

ceiling = None
unclassified_ceiling = None
unwired_ceiling = None
unvaried_ceiling = None
unmapped_ceiling = None
uncompensated_ceiling = None
def load_rows(text):
    """(gate rows, not_a_gate rows), or ValueError naming why the text is refused."""
    try:
        doc = tomllib.loads(text)
    except tomllib.TOMLDecodeError as e:
        raise ValueError(f"not valid TOML: {e}") from None
    extra = sorted(set(doc) - {"gate", "not_a_gate"})
    if extra:
        raise ValueError(f"top-level key(s) {extra}; only [[gate]] and [[not_a_gate]] tables belong in it")
    for kind in ("gate", "not_a_gate"):
        for r in doc.get(kind, []):
            bad = sorted(k for k, v in r.items() if not isinstance(v, str))
            if bad:
                raise ValueError(f"[[{kind}]] {r.get('path')!r} has non-string field(s) {bad}")
    return doc.get("gate", []), doc.get("not_a_gate", [])

_forged = '[[gate]]\npath = "x"\nevidence = "a"\nevidence = "b"\n'
try:
    load_rows(_forged)
    print("GATE VERIFICATION LEDGER FAIL — loader self-check: a [[gate]] row with a repeated "
          "`evidence` key was accepted; the ledger reader is no longer strict", file=sys.stderr)
    sys.exit(1)
except ValueError:
    pass
if load_rows('[[gate]]\npath = "x"\nevidence = "a"\n') != ([{"path": "x", "evidence": "a"}], []):
    print("GATE VERIFICATION LEDGER FAIL — loader self-check: a well-formed row did not load",
          file=sys.stderr)
    sys.exit(1)

ledger_text = open(ledger_path, encoding="utf-8").read()
try:
    rows, not_gates = load_rows(ledger_text)
except ValueError as e:
    print(f"GATE VERIFICATION LEDGER FAIL — {ledger_path}: {e}", file=sys.stderr)
    sys.exit(1)
for raw in ledger_text.split("\n"):
    line = raw.strip()
    m = re.match(r'#\s*unverified_ceiling\s*=\s*"(\d+)"', line)
    if m:
        ceiling = int(m.group(1))
    m = re.match(r'#\s*unclassified_reads_ceiling\s*=\s*"(\d+)"', line)
    if m:
        unclassified_ceiling = int(m.group(1))
    m = re.match(r'#\s*unwired_ceiling\s*=\s*"(\d+)"', line)
    if m:
        unwired_ceiling = int(m.group(1))
    m = re.match(r'#\s*unvaried_ceiling\s*=\s*"(\d+)"', line)
    if m:
        unvaried_ceiling = int(m.group(1))
    m = re.match(r'#\s*unmapped_blind_ceiling\s*=\s*"(\d+)"', line)
    if m:
        unmapped_ceiling = int(m.group(1))
    m = re.match(r'#\s*uncompensated_blind_ceiling\s*=\s*"(\d+)"', line)
    if m:
        uncompensated_ceiling = int(m.group(1))

UNMAPPED = "UNMAPPED"
UNCOMPENSATED = "UNCOMPENSATED"

def blind_entries(p, text, errs):
    if text.startswith("NONE:"):
        if not text[5:].strip():
            errs.append(f"{p}: `blind = \"NONE:\"` needs its reason — a gate that sees everything is a claim")
        return []
    out = []
    for e in [x.strip() for x in text.split(";") if x.strip()]:
        if "->" not in e:
            errs.append(f"{p}: blind entry {e!r} has no `->` — route each defect class to the gate "
                        f"that covers it, or to {UNCOMPENSATED}")
            continue
        what, comp = (s.strip() for s in e.split("->", 1))
        if not what or not comp:
            errs.append(f"{p}: blind entry {e!r} is missing its defect class or its compensator")
            continue
        if not comp.startswith(UNCOMPENSATED):
            target = comp.split()[0]
            if not os.path.exists(os.path.join(root, target.split(":", 1)[0])):
                errs.append(f"{p}: blind entry routes {what!r} to {target!r}, which does not exist")
        out.append((what, comp))
    return out

errs = []
if ceiling is None:
    errs.append("ledger header is missing `# unverified_ceiling = \"N\"`")
if unclassified_ceiling is None:
    errs.append("ledger header is missing `# unclassified_reads_ceiling = \"N\"`")
if unwired_ceiling is None:
    errs.append("ledger header is missing `# unwired_ceiling = \"N\"`")
if unvaried_ceiling is None:
    errs.append("ledger header is missing `# unvaried_ceiling = \"N\"`")
if unmapped_ceiling is None:
    errs.append("ledger header is missing `# unmapped_blind_ceiling = \"N\"`")
if uncompensated_ceiling is None:
    errs.append("ledger header is missing `# uncompensated_blind_ceiling = \"N\"`")

declared_not = set()
for r in not_gates:
    p = r.get("path", "")
    if not r.get("reason", "").strip():
        errs.append(f"{p}: [[not_a_gate]] without a `reason` — say why its exit code decides nothing")
    if p not in invoked:
        errs.append(f"{p}: STALE [[not_a_gate]] — no workflow or lefthook invokes it any more")
    if p in declared_not:
        errs.append(f"{p}: duplicate [[not_a_gate]]")
    declared_not.add(p)
enumerated |= set(invoked) - declared_not

seen = set()
unverified = 0
unclassified = 0
unwired = 0
unvaried = 0
ratchets = 0
unmapped = 0
mapped = 0
uncompensated = []
for r in rows:
    p = r.get("path")
    if not p:
        errs.append(f"row without a path: {r}")
        continue
    if p in seen:
        errs.append(f"{p}: duplicate row")
    if p in declared_not:
        errs.append(f"{p}: both a [[gate]] and a [[not_a_gate]] — it is one or the other")
    seen.add(p)

    blind = r.get("blind", "")
    if not blind.strip():
        errs.append(f"{p}: no `blind` — name the defect classes this gate cannot see and what "
                    f"covers each, or declare {UNMAPPED} under the ceiling (#3032)")
    elif blind == UNMAPPED:
        unmapped += 1
    else:
        mapped += 1
        uncompensated += [(p, w) for w, c in blind_entries(p, blind, errs) if c.startswith(UNCOMPENSATED)]
    if p not in enumerated:
        errs.append(f"{p}: STALE row — the script no longer exists (or left the enumerated set)")
    cls = r.get("class", "")
    if cls not in VOCAB:
        errs.append(f"{p}: unknown class {cls!r} (expected one of {sorted(VOCAB)})")
    if cls == "UNVERIFIED":
        unverified += 1
        if r.get("evidence"):
            errs.append(f"{p}: UNVERIFIED must not carry `evidence` — either it has evidence "
                        f"(then classify it) or it does not (then the row is bare)")
    elif not r.get("evidence"):
        errs.append(f"{p}: {cls} needs a durable `evidence` pointer — an unevidenced "
                    f"classification is exactly the drift this ledger exists to prevent")
    reads = r.get("reads", "")
    if reads not in READS:
        errs.append(f"{p}: unknown reads {reads!r} (expected one of {sorted(READS)}) — "
                    f"a new gate must declare what it reads")
    elif reads == "UNCLASSIFIED":
        unclassified += 1
    elif reads == "structured" and p.endswith(".sh"):
        errs.append(f"{p}: declares `reads = \"structured\"` and is a .sh — a gate that reads "
                    f"TOML / markdown / a ledger / generated output belongs in Almide, where the "
                    f"typed readers already exist. Port it, or say what it actually reads.")
    wired = r.get("wired_by", "")
    if not wired:
        errs.append(f"{p}: no `wired_by` — name the workflow / hook / Makefile / script / test "
                    f"that runs this gate, or declare it UNWIRED under the ceiling. A gate "
                    f"nobody invokes cannot fail anyone (#2207)")
    elif wired == UNWIRED:
        unwired += 1
    else:
        for c in [x.strip() for x in wired.split(",") if x.strip()]:
            cp = os.path.join(root, c)
            if not os.path.isfile(cp):
                errs.append(f"{p}: wired_by names {c!r}, which does not exist — the consumer "
                            f"moved or was deleted; the gate runs nowhere now")
            elif not names_gate(open(cp, encoding="utf-8", errors="replace").read(), p):
                errs.append(f"{p}: wired_by names {c!r}, but that file never invokes the gate "
                            f"(no {os.path.basename(p)!r} in it) — a consumer in name only")

    if "measures" not in r:
        errs.append(f"{p}: no `measures` — say what quantity this gate reads and from which "
                    f"artifact; a gate whose measurand nobody can name may be measuring a constant")
    elif not r["measures"].strip():
        errs.append(f"{p}: `measures` is empty — name the quantity and the artifact it is read from")
    if "varies" not in r:
        errs.append(f"{p}: no `varies` field — record where the measured quantity was observed to "
                    f"take two values, or leave it empty under the unvaried ceiling")
    elif not r["varies"].strip():
        if is_ratchet(p):
            errs.append(f"{p}: a RATCHET (compares against a committed baseline or ceiling) with "
                        f"empty `varies` — the ablation/* rows measured a constant for three months "
                        f"this way (#2234); record the commit, PR or run where the quantity moved")
        else:
            unvaried += 1
    if is_ratchet(p):
        ratchets += 1

for p in sorted(enumerated - seen):
    errs.append(f"{p}: UNCLASSIFIED — a verdict-bearing gate with no row. How would we "
                f"know if this gate can no longer fail?")

if unclassified_ceiling is not None:
    if unclassified > unclassified_ceiling:
        errs.append(f"UNCLASSIFIED reads count {unclassified} exceeds the ceiling "
                    f"{unclassified_ceiling} — a new gate must declare what it reads")
    elif unclassified < unclassified_ceiling:
        errs.append(f"UNCLASSIFIED reads count {unclassified} is BELOW the ceiling "
                    f"{unclassified_ceiling} — ratchet it down in the ledger header (the debt "
                    f"may only shrink, and the ledger must say so)")

if unwired_ceiling is not None:
    if unwired > unwired_ceiling:
        errs.append(f"UNWIRED count {unwired} exceeds the ceiling {unwired_ceiling} — a new gate "
                    f"lands wired into the job that runs it (#2207)")
    elif unwired < unwired_ceiling:
        errs.append(f"UNWIRED count {unwired} is BELOW the ceiling {unwired_ceiling} — ratchet it "
                    f"down in the ledger header (the debt may only shrink, and the ledger must "
                    f"say so)")

if unvaried_ceiling is not None:
    if unvaried > unvaried_ceiling:
        errs.append(f"unvaried count {unvaried} exceeds the ceiling {unvaried_ceiling} — a new gate "
                    f"lands with the observation that its measurand varies (#2234)")
    elif unvaried < unvaried_ceiling:
        errs.append(f"unvaried count {unvaried} is BELOW the ceiling {unvaried_ceiling} — ratchet it "
                    f"down in the ledger header (the debt may only shrink, and the ledger must "
                    f"say so)")

if unmapped_ceiling is not None:
    if unmapped > unmapped_ceiling:
        errs.append(f"UNMAPPED blind count {unmapped} exceeds the ceiling {unmapped_ceiling} — a new "
                    f"gate lands saying what it cannot see (#3032)")
    elif unmapped < unmapped_ceiling:
        errs.append(f"UNMAPPED blind count {unmapped} is BELOW the ceiling {unmapped_ceiling} — ratchet "
                    f"it down in the ledger header (the debt may only shrink, and the ledger must "
                    f"say so)")

if uncompensated_ceiling is not None and len(uncompensated) != uncompensated_ceiling:
    errs.append(f"UNCOMPENSATED blind entries {len(uncompensated)} != the declared "
                f"{uncompensated_ceiling} — update `# uncompensated_blind_ceiling` in the header: "
                f"up when a mapping names a new blind spot, down when a gate comes to cover one")

if ceiling is not None:
    if unverified > ceiling:
        errs.append(f"UNVERIFIED count {unverified} exceeds the ceiling {ceiling} — new gates "
                    f"must land with their self-verification evidence")
    elif unverified < ceiling:
        errs.append(f"UNVERIFIED count {unverified} is BELOW the ceiling {ceiling} — ratchet "
                    f"it down in the ledger header (the debt may only shrink, and the "
                    f"ledger must say so)")

if errs:
    print("GATE VERIFICATION LEDGER FAIL —", file=sys.stderr)
    for e in errs:
        print(f"  {e}", file=sys.stderr)
    sys.exit(1)

by = {}
for r in rows:
    by[r["class"]] = by.get(r["class"], 0) + 1
reads_by = {}
for r in rows:
    reads_by[r.get("reads", "?")] = reads_by.get(r.get("reads", "?"), 0) + 1
print("gate-verification OK: " + str(len(rows)) + " gate(s) — "
      + " / ".join(f"{k} {v}" for k, v in sorted(by.items()))
      + f" (unverified ceiling {ceiling})")
print("  reads: " + " / ".join(f"{k} {v}" for k, v in sorted(reads_by.items()))
      + f" (unclassified ceiling {unclassified_ceiling})")
print(f"  measures: {len(rows)} named / ratchets {ratchets}, every one with `varies` / "
      f"unvaried {unvaried} (ceiling {unvaried_ceiling})")
print(f"  wired: {len(rows) - unwired} consumer-verified / UNWIRED {unwired} (ceiling {unwired_ceiling})")
print(f"  blind: {mapped} mapped / UNMAPPED {unmapped} (ceiling {unmapped_ceiling}) / "
      f"{len(uncompensated)} uncompensated blind spot(s)")
print(f"  enumeration: {len(invoked)} invoked script(s) — {len(set(invoked) & seen)} gate row(s), "
      f"{len(declared_not)} declared not-a-gate")
EOF
