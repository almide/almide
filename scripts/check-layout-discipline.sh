#!/usr/bin/env bash
set -euo pipefail
export LC_ALL=C
ROOT="$(cd "$(dirname "$0")/.." && pwd)"

python3 - "$ROOT" <<'EOF'
import fnmatch
import importlib.util
import os
import re
import sys
import tomllib

root = sys.argv[1]
ledger_path = os.path.join(root, "proofs/layout-ledger.toml")

spec = importlib.util.spec_from_file_location(
    "layout_enum", os.path.join(root, "scripts/lib/layout-enumerate.py"))
mod = importlib.util.module_from_spec(spec)
spec.loader.exec_module(mod)
types = mod.enumerate_types(root)

with open(ledger_path, "rb") as f:
    ledger = tomllib.load(f)

ceiling = None
for line in open(ledger_path, encoding="utf-8"):
    m = re.match(r'#\s*deviation_ceiling\s*=\s*"(\d+)"', line.strip())
    if m:
        ceiling = int(m.group(1))

VOCAB = {"FLAT", "DEVIATION"}
errs = []

if len(types) < 100:
    errs.append(f"the source scan found only {len(types)} type declaration(s) — "
                f"the enumerator is broken or the tree moved; refusing to pass")
if ceiling is None:
    errs.append('ledger header is missing `# deviation_ceiling = "N"`')

frozen_rows = ledger.get("frozen", [])
frozen_paths = {r["path"] for r in frozen_rows}
globs = ledger.get("scope", {}).get("globs", [])
if not globs:
    errs.append("[scope] globs is empty — the tripwire for predictable module "
                "names (cache, clif) must name at least one pattern")

measured_serde = {}
for (rel, name), info in types.items():
    if info["serde"]:
        measured_serde[rel] = measured_serde.get(rel, 0) + 1

for r in frozen_rows:
    p = r["path"]
    if not os.path.exists(os.path.join(root, p)):
        errs.append(f"{p}: [[frozen]] row points at a file that no longer exists")
        continue
    want, got = r.get("serde_types"), measured_serde.get(p, 0)
    if got != want:
        errs.append(
            f"{p}: FROZEN DRIFT — {got} serde-deriving type(s), ledger says {want}. "
            f"If the new type is an AST/IR node under the #1316 pre-existing "
            f"exemption, bump the count here in the SAME commit. If it is a new "
            f"long-lived artifact (a cache, an index, a CLIF structure), it does "
            f"not belong in a frozen file — give it its own module, where the "
            f"layout discipline applies.")

registered = {}
for r in ledger.get("type", []):
    key = (r["path"], r["name"])
    if key in registered:
        errs.append(f"{r['path']} :: {r['name']}: duplicate ledger row")
    registered[key] = r

in_scope = set(registered)
for (rel, name), info in types.items():
    if any(fnmatch.fnmatch(rel, g) for g in globs):
        in_scope.add((rel, name))
    elif info["serde"] and rel not in frozen_paths:
        in_scope.add((rel, name))

for key in sorted(in_scope):
    rel, name = key
    info = types.get(key)
    row = registered.get(key)
    if info is None:
        errs.append(f"{rel} :: {name}: STALE ledger row — no such type declaration")
        continue
    if row is None:
        why_scope = ("is declared in a file matching a [scope] glob"
                     if any(fnmatch.fnmatch(rel, g) for g in globs)
                     else "derives Serialize/Deserialize outside a [[frozen]] file, "
                          "so it crosses a process boundary")
        errs.append(
            f"{rel}:{info['line']} :: {name}: UNREGISTERED long-lived type — it "
            f"{why_scope}. Add a [[type]] row to proofs/layout-ledger.toml: "
            f"class = \"FLAT\" if it is flat arrays + u32 ids + interned atoms, "
            f"or class = \"DEVIATION\" with a `why` paragraph saying what it "
            f"costs and what would remove it (and raise deviation_ceiling).")
        continue
    cls = row.get("class", "")
    banned = info["banned"]
    if cls not in VOCAB:
        errs.append(f"{rel} :: {name}: unknown class {cls!r} (expected one of {sorted(VOCAB)})")
        continue
    if cls == "FLAT" and banned:
        detail = "; ".join(f"`{f}: {t}` — {w}" for f, t, w in banned)
        errs.append(f"{rel}:{info['line']} :: {name}: row says FLAT but the type "
                    f"holds {detail}. Either flatten the field or move the row to "
                    f"DEVIATION with a `why` paragraph and raise deviation_ceiling.")
    if cls == "DEVIATION":
        if not banned:
            errs.append(f"{rel} :: {name}: row says DEVIATION but every field is now "
                        f"flat — reclassify as FLAT and ratchet deviation_ceiling DOWN.")
        why = (row.get("why") or "").strip()
        if len(why) < 120:
            errs.append(f"{rel} :: {name}: DEVIATION needs the one-paragraph note "
                        f"#1316 requires (what deviates, what it costs — measured — "
                        f"and what would remove it); got {len(why)} char(s).")

deviations = sum(1 for r in registered.values() if r.get("class") == "DEVIATION")
if ceiling is not None:
    if deviations > ceiling:
        errs.append(f"DEVIATION count {deviations} exceeds deviation_ceiling {ceiling} — "
                    f"a new deviation lands with its note AND a deliberate raise here")
    elif deviations < ceiling:
        errs.append(f"DEVIATION count {deviations} is BELOW deviation_ceiling {ceiling} — "
                    f"ratchet the header down (the debt may only shrink, and the "
                    f"ledger must say so)")

if errs:
    for e in errs:
        print(f"::error::layout-discipline: {e}")
    print(f"layout discipline FAILED — {len(errs)} problem(s).", file=sys.stderr)
    sys.exit(1)

flat = sum(1 for r in registered.values() if r.get("class") == "FLAT")
print(f"layout discipline OK — {len(types)} type declaration(s) scanned, "
      f"{len(frozen_rows)} file(s) frozen at their measured serde count, "
      f"{len(registered)} registered ({flat} FLAT / {deviations} DEVIATION, "
      f"ceiling {ceiling}).")
EOF
