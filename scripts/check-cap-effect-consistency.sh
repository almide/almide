#!/usr/bin/env bash
set -uo pipefail
export LC_ALL=C
cd "$(git rev-parse --show-toplevel)"

python3 - <<'PY'
import os, re, sys

NONDET_PRIMS = {"prim.clock_time_get", "prim.random_get"}

defs = {}
calls = {}
fn_head = re.compile(r"^(effect\s+)?fn\s+([A-Za-z_][A-Za-z0-9_]*)\s*[\(\[]", re.M)
call_rx = re.compile(r"\b([a-z_][A-Za-z0-9_]*(?:\.[a-z_][A-Za-z0-9_]*)?)\s*\(")

for fname in sorted(os.listdir("stdlib")):
    if not fname.endswith(".almd"):
        continue
    src = open(os.path.join("stdlib", fname)).read()
    src = re.sub(r"//[^\n]*", "", src)
    heads = list(fn_head.finditer(src))
    for i, m in enumerate(heads):
        name = m.group(2)
        body = src[m.end():heads[i + 1].start() if i + 1 < len(heads) else len(src)]
        defs[name] = (bool(m.group(1)), fname)
        edges = set(call_rx.findall(body))
        calls.setdefault(name, set()).update(edges)

memo = {}
def reaches(fn, stack=()):
    if fn in memo:
        return memo[fn]
    if fn in stack:
        return False
    hit = False
    for c in calls.get(fn, ()):
        if c in NONDET_PRIMS:
            hit = True
            break
        base = c.split(".")[-1]
        if base in defs and reaches(base, stack + (fn,)):
            hit = True
            break
    memo[fn] = hit
    return hit

reg_src = open("crates/almide-types/src/self_host_registry.rs").read()
pairs = re.findall(r'\("([a-z_][A-Za-z0-9_]*)",\s*"([a-z_]+\.[A-Za-z0-9_.]+)"\)', reg_src)

public_effect = {}
for fname in sorted(os.listdir("stdlib")):
    if not fname.endswith(".almd"):
        continue
    module = fname[:-5]
    src = re.sub(r"//[^\n]*", "", open(os.path.join("stdlib", fname)).read())
    for m in fn_head.finditer(src):
        public_effect[f"{module}.{m.group(2)}"] = bool(m.group(1))

info = open("crates/almide-types/src/generated/modules.rs").read()
arrays = re.findall(r"pub const (?:STDLIB_MODULES|BUNDLED_MODULES): &\[&str\] = &\[(.*?)\];", info, re.S)
public_modules = set(re.findall(r'"([a-z0-9_]+)"', " ".join(arrays)))

offenders = []
seen = set()
def check(public):
    if public in seen:
        return
    seen.add(public)
    if not public_effect.get(public, False):
        offenders.append(public)

for impl, public in pairs:
    if impl in defs and reaches(impl) and public in public_effect:
        check(public)
for name, (is_eff, fname) in defs.items():
    module = fname[:-5]
    if module in public_modules and f"{module}.{name}" in public_effect and reaches(name):
        check(f"{module}.{name}")

reached = sorted(x for x in seen)

dotted_call = re.compile(r"(?<![A-Za-z0-9_.])([a-z_][A-Za-z0-9_]*\.[a-z_][A-Za-z0-9_]*)\s*\(")
isolation = []
for fname in sorted(os.listdir("stdlib")):
    if not fname.endswith(".almd"):
        continue
    src = re.sub(r"//[^\n]*", "", open(os.path.join("stdlib", fname)).read())
    heads = list(fn_head.finditer(src))
    for i, m in enumerate(heads):
        if m.group(1):
            continue
        body = src[m.end():heads[i + 1].start() if i + 1 < len(heads) else len(src)]
        for callee in sorted(set(dotted_call.findall(body))):
            if public_effect.get(callee, False):
                isolation.append(f"stdlib/{fname}: plain fn {m.group(2)} calls effect fn {callee}")

failed = False
if offenders:
    print("CAP/EFFECT CONSISTENCY FAIL — nondeterminism (Clock/Entropy) reachable "
          "from a PLAIN public fn; declare it `effect fn` (the #1515 rule):")
    for o in sorted(offenders):
        print(f"  + {o}")
    failed = True
if isolation:
    print("STDLIB EFFECT ISOLATION FAIL — a plain fn calls an effect fn (E006, "
          "the rule every user module is checked against); declare the caller `effect fn`:")
    for o in isolation:
        print(f"  + {o}")
    failed = True
if failed:
    sys.exit(1)
print(f"cap-effect-consistency OK: {len(reached)} public fn(s) reach the nondet floor "
      f"(clock_time_get / random_get), every one effect-declared; no plain stdlib fn "
      f"calls a dotted effect fn")
PY
