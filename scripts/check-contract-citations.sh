#!/usr/bin/env bash
set -uo pipefail
export LC_ALL=C
cd "$(dirname "$0")/.." || { echo "::error::cannot cd to repo root"; exit 2; }

ROOT="${CONTRACT_CITATION_ROOT:-$PWD}"
LEDGER="$ROOT/docs/contracts/contracts.toml"
[ -f "$LEDGER" ] || { echo "::error::$LEDGER not found"; exit 2; }

python3 - "$ROOT" "$LEDGER" <<'PY'
import os
import re
import sys

root, ledger = sys.argv[1], sys.argv[2]

ledger_ids = set(re.findall(r'^id\s*=\s*"(C-\d+)"', open(ledger, encoding="utf-8").read(), re.M))
if not ledger_ids:
    print(f"::error::{ledger} carries no `id = \"C-NNN\"` row — the scanner is blind, refusing to pass")
    sys.exit(2)

TOKEN = re.compile(r'(?<![A-Za-z0-9_-])C-(\d+)(?![A-Za-z0-9_])')
SHAPE = re.compile(r'^\d{3}$')

EXTS = {".md", ".toml", ".almd", ".rs", ".sh", ".yml", ".yaml", ".txt", ".py", ".json", ".lean"}
PRUNE_NAMES = {"target", "node_modules", ".git"}
PRUNE_PATHS = {".claude", "grammar", "research/benchmark/lang-bench/upstream"}
ALLOWLIST = {
    "tools/almide-gates/src/contract_audit.almd",
    "tools/almide-gates/src/ledger_schema.almd",
    "scripts/check-als-pin.sh",
    "scripts/check-als-pin-negative.sh",
}
FIXTURE_DIR = "spec/wasm_cross/"
HEADER = re.compile(r'^\s*//\s*@contract:')

malformed = []
dangling = []
n_files = n_cites = 0
allowlisted = 0

for dirpath, dirnames, filenames in os.walk(root):
    reldir = os.path.relpath(dirpath, root)
    reldir = "" if reldir == "." else reldir
    dirnames[:] = sorted(
        d for d in dirnames
        if d not in PRUNE_NAMES and os.path.join(reldir, d) not in PRUNE_PATHS
    )
    for fn in sorted(filenames):
        if os.path.splitext(fn)[1] not in EXTS:
            continue
        full = os.path.join(dirpath, fn)
        rel = os.path.relpath(full, root)
        try:
            text = open(full, encoding="utf-8", errors="replace").read()
        except OSError:
            continue
        if "C-" not in text:
            continue
        n_files += 1
        in_fixture = rel.startswith(FIXTURE_DIR)
        for lineno, line in enumerate(text.split("\n"), 1):
            if in_fixture and HEADER.match(line):
                continue
            for m in TOKEN.finditer(line):
                cid = "C-" + m.group(1)
                if rel in ALLOWLIST:
                    allowlisted += 1
                    continue
                n_cites += 1
                if not SHAPE.match(m.group(1)):
                    malformed.append((rel, lineno, cid))
                elif cid not in ledger_ids:
                    dangling.append((rel, lineno, cid))

fail = False
for rel, lineno, cid in malformed:
    fail = True
    digits = len(cid) - 2
    hint = ("a four-or-more-digit id is a line number wearing a contract's clothes (#2403)"
            if digits > 3 else "a contract id is C- plus exactly three digits")
    print(f"::error::{rel}:{lineno}: `{cid}` is not a contract id — {hint}")
for rel, lineno, cid in dangling:
    fail = True
    print(f"::error::{rel}:{lineno}: `{cid}` names no contract — the ledger "
          f"docs/contracts/contracts.toml has no `id = \"{cid}\"` (a citation that resolves "
          f"nowhere: fix the id, or say what identifier space it belongs to without the C- prefix)")
if fail:
    print(f"::error::contract-citation gate FAILED — {len(malformed)} malformed, "
          f"{len(dangling)} dangling citation(s) (ledger has {len(ledger_ids)} ids)")
    sys.exit(1)
print(f"contract-citations: OK — {n_cites} citations in {n_files} files, every one a "
      f"three-digit id among the ledger's {len(ledger_ids)}; {allowlisted} self-test "
      f"vector(s) allowlisted in {len(ALLOWLIST)} file(s).")
PY
