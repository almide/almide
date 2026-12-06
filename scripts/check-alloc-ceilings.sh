#!/usr/bin/env bash

set -euo pipefail
REPO="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

python3 - "$REPO" <<'PY'
import re, sys, pathlib

repo = pathlib.Path(sys.argv[1])
LIMIT = 1 << 31
fail = []

def ev(expr):
    """Evaluate a Rust integer-literal expression like `(1 << 31) / 8`."""
    if not re.fullmatch(r"[\d_()<>/*+\- ]+", expr):
        return None
    try:
        return eval(expr.replace("_", ""), {"__builtins__": {}}, {})
    except Exception:
        return None

NATIVE = [
    ("runtime/rs/src/string.rs", "ALMIDE_REPEAT_MAX_BYTES",      1),
    ("runtime/rs/src/bytes.rs",  "ALMIDE_BYTES_REPEAT_MAX_BYTES", 1),
    ("runtime/rs/src/list.rs",   "ALMIDE_LIST_REPEAT_MAX_ELEMS", 8),
    ("runtime/rs/src/matrix.rs", "ALMIDE_MATRIX_MAX_ELEMS",      8),
]
declared = set()
for rel, name, width in NATIVE:
    p = repo / rel
    if not p.exists():
        fail.append(f"{rel}: missing — the ceiling roster names it")
        continue
    m = re.search(rf"const\s+{name}\s*:\s*i64\s*=\s*([^;]+);", p.read_text())
    if not m:
        fail.append(f"{rel}: `{name}` not found (renamed? then update this roster)")
        continue
    v = ev(m.group(1).strip())
    if v is None:
        fail.append(f"{rel}: `{name}` is not a literal expression this gate can evaluate")
        continue
    declared.add(v)
    if v * width != LIMIT:
        fail.append(f"{rel}: {name} = {m.group(1).strip()} = {v} x {width}B = {v*width} bytes, "
                    f"but the shared ceiling is {LIMIT} bytes")

seen_selfhost = 0
for p in sorted((repo / "stdlib").glob("*.almd")):
    for i, line in enumerate(p.read_text().splitlines(), 1):
        if "prim.die" not in line:
            continue
        for lit in re.findall(r"[<>]=?\s*(\d{6,})", line):
            seen_selfhost += 1
            v = int(lit)
            if v not in declared:
                fail.append(
                    f"{p.relative_to(repo)}:{i}: abort guard compares against {v}, which is not a "
                    f"declared ceiling {sorted(declared)} — name it in the roster or use the shared value")

for rel, _, _ in NATIVE:
    src = (repo / rel).read_text().splitlines()
    for i, line in enumerate(src, 1):
        if "process::exit" not in line and "almide_abort(" not in line:
            continue
        for back in src[max(0, i - 6):i]:
            for lit in re.findall(r"[<>]=?\s*(\d{6,})\b", back):
                fail.append(f"{rel}:{i}: abort guarded by the bare literal {lit} — "
                            f"give it a name so this gate can check it")

PAIRS = [
    ("runtime/rs/src/io.rs", "ALMIDE_IO_READ_CHUNK_BYTES",
     "stdlib/io_read_n_bytes.almd", r"remaining > (\d{6,})"),
]
for rs_rel, name, almd_rel, almd_pat in PAIRS:
    rs_p, almd_p = repo / rs_rel, repo / almd_rel
    if not rs_p.exists() or not almd_p.exists():
        fail.append(f"{rs_rel} / {almd_rel}: one half of a declared pair is missing")
        continue
    m = re.search(rf"const\s+{name}\s*:\s*i64\s*=\s*([^;]+);", rs_p.read_text())
    if not m:
        fail.append(f"{rs_rel}: `{name}` not found (renamed? then update the PAIRS roster)")
        continue
    native = ev(m.group(1).strip())
    lits = {int(x) for x in re.findall(almd_pat, almd_p.read_text())}
    if native is None:
        fail.append(f"{rs_rel}: `{name}` is not a literal expression this gate can evaluate")
    elif not lits:
        fail.append(f"{almd_rel}: no clamp literal matched — the self-host half of `{name}` is gone or respelled")
    elif lits != {native}:
        fail.append(f"{name} = {native} but {almd_rel} clamps to {sorted(lits)} — the two legs "
                    f"would read different amounts for the same call")

if fail:
    print(f"::error::alloc-ceiling gate FAILED ({len(fail)} problem(s)):")
    for f in fail:
        print(f"    {f}")
    sys.exit(1)

print(f"alloc-ceilings: OK — {len(NATIVE)} named constants and {seen_selfhost} self-host "
      f"abort guard(s) all denote {LIMIT} bytes (2 GiB, below the wasm address space); "
      f"{len(PAIRS)} cross-leg pair(s) agree.")
PY
