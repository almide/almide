#!/usr/bin/env python3
import os
import re
import sys
import tempfile

root = sys.argv[1]

HOLE = re.compile(r"^(?:effect\s+)?fn\s+([a-z_][a-z0-9_]*)\b.*=\s*_\s*$")
INTRINSIC = re.compile(r"^@intrinsic\(")

for line, want in [
    ("fn pid() -> Int = _", "pid"),
    ('effect fn exec(cmd: String, args: List[String]) -> Result[String, String] = _', "exec"),
    ("effect  fn exit(code: Int) -> Never = _", "exit"),
    ("fn len(s: String) -> Int = s.len()", None),
    ("effect fn run() -> Unit = _ignored()", None),
    ("// effect fn exec(..) = _", None),
]:
    m = HOLE.match(line)
    got = m.group(1) if m else None
    if got != want:
        sys.exit(f"impl-count-enumerate: HOLE pattern self-check failed on {line!r}: got {got!r}, want {want!r}")
LOWER_FN = re.compile(r"^\s*(?:pub(?:\(crate\))?\s+)?fn\s+lower_([a-z0-9_]+)\s*[<(]")
REG_CALL = re.compile(r'\(\s*"[a-z0-9_]+"\s*,\s*"([a-z0-9]+)\.([a-z0-9_]+)"\s*\)')

BUNDLED_ARM = re.compile(r'"([a-z0-9_]+)"\s*=>\s*Some\(\s*crate::embedded::SRC_([A-Z0-9_]+)\s*\)')
EMBEDDED_SRC = re.compile(r"crate::embedded::SRC_([A-Z0-9_]+)")


def module_map(modules_text, registry_text):
    owners = {}
    for m in BUNDLED_ARM.finditer(modules_text):
        owners.setdefault(m.group(2).lower(), set()).add(m.group(1))
    spans = list(EMBEDDED_SRC.finditer(registry_text))
    for k, m in enumerate(spans):
        end = spans[k + 1].start() if k + 1 < len(spans) else len(registry_text)
        mods = {c.group(1) for c in REG_CALL.finditer(registry_text[m.end():end])}
        if mods:
            owners.setdefault(m.group(1).lower(), set()).update(mods)
    return owners


def enumerate_holes(stdlib_dir, owners):
    out = []
    for fname in sorted(os.listdir(stdlib_dir)):
        if not fname.endswith(".almd"):
            continue
        stem = fname[:-5]
        with open(os.path.join(stdlib_dir, fname), encoding="utf-8") as f:
            lines = f.read().split("\n")
        found = []
        for i, line in enumerate(lines):
            m = HOLE.match(line)
            if not m:
                continue
            j = i
            while j > 0 and (lines[j - 1].startswith("@") or lines[j - 1].startswith("//")):
                j -= 1
            window = lines[j:i]
            native = 1 if any(INTRINSIC.match(w) for w in window) else 0
            found.append((m.group(1), native))
        if not found:
            continue
        mods = owners.get(stem, set())
        if len(mods) != 1:
            sys.exit(f"impl-count-enumerate: stdlib/{fname} declares {len(found)} hole(s) but its owning module "
                     f"is {sorted(mods) or 'unknown'} — wire it in bundled_source() or self_host_registry.rs")
        module = next(iter(mods))
        out.extend((module, name, native) for name, native in found)
    return out


with tempfile.TemporaryDirectory() as tmp:
    with open(os.path.join(tmp, "demo.almd"), "w", encoding="utf-8") as f:
        f.write("fn top() -> Int = _\n")
    with open(os.path.join(tmp, "demo_sub.almd"), "w", encoding="utf-8") as f:
        f.write("@intrinsic(\"x\")\neffect fn __sub_leaf(a: String) -> Result[String, String] = _\n")
    demo_owners = module_map(
        '"demo" => Some(crate::embedded::SRC_DEMO),',
        '(crate::embedded::SRC_DEMO_SUB, &[("demo_sub_impl", "demo.sub")]),',
    )
    got = enumerate_holes(tmp, demo_owners)
    want = [("demo", "top", 0), ("demo", "__sub_leaf", 1)]
    if got != want:
        sys.exit(f"impl-count-enumerate: sub-file self-check failed: got {got!r}, want {want!r}")

with open(os.path.join(root, "crates", "almide-types", "src", "generated", "modules.rs"), encoding="utf-8") as f:
    _modules = f.read()
with open(os.path.join(root, "crates", "almide-types", "src", "self_host_registry.rs"), encoding="utf-8") as f:
    _registry = f.read()
with open(os.path.join(root, "crates", "almide-types", "src", "generated", "implements.rs"), encoding="utf-8") as f:
    _registry += f.read()
holes = enumerate_holes(os.path.join(root, "stdlib"), module_map(_modules, _registry))

lower_names = []
wasm_src = os.path.join(root, "crates", "almide-wasm", "src")
for fname in sorted(os.listdir(wasm_src)):
    if not fname.endswith(".rs"):
        continue
    with open(os.path.join(wasm_src, fname), encoding="utf-8") as f:
        for line in f:
            m = LOWER_FN.match(line)
            if m:
                lower_names.append(m.group(1))

reg_calls = [(m.group(1), m.group(2)) for m in REG_CALL.finditer(_registry)]


def owner(names, candidate):
    while candidate not in names:
        candidate, _, shape = candidate.rpartition("_")
        if not shape and not candidate:
            return None
    return candidate


for names, candidate, want in [
    ({"drop", "drop_end"}, "drop", "drop"),
    ({"drop", "drop_end"}, "drop_str", "drop"),
    ({"drop", "drop_end"}, "drop_end", "drop_end"),
    ({"drop", "drop_end"}, "drop_end_str", "drop_end"),
    ({"drop", "drop_end"}, "dropped", None),
    ({"__call_start", "__call_start_to"}, "__call_start_to", "__call_start_to"),
    ({"__call_start"}, "__call_start_json", "__call_start"),
]:
    got = owner(names, candidate)
    if got != want:
        sys.exit(f"impl-count-enumerate: owner self-check failed on {candidate!r} among {sorted(names)}: got {got!r}, want {want!r}")

holes_of = {}
for module, name, _ in holes:
    holes_of.setdefault(module, set()).add(name)


def count_emitter(module, name):
    prefix = module + "_"
    return sum(1 for n in lower_names if n.startswith(prefix) and owner(holes_of[module], n[len(prefix):]) == name)


def count_selfhost(module, name):
    return sum(1 for (m, c) in reg_calls if m == module and owner(holes_of[module], c) == name)


rows = []
for module, name, native in holes:
    e = count_emitter(module, name)
    s = count_selfhost(module, name)
    rows.append((module, name, native, e, s, native + e + s))

for module, name, native, e, s, t in rows:
    print(f"{module}\t{name}\t{native}\t{e}\t{s}\t{t}")
