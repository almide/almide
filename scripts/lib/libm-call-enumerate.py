#!/usr/bin/env python3
import glob
import re
import sys

CALL = re.compile(
    r"\.(exp|exp2|expm1|ln|log|log2|log10|log1p|sin|cos|tan|asin|acos|atan|"
    r"atan2|sinh|cosh|tanh|powf|powi|cbrt|hypot|sin_cos|exp_m1|ln_1p)\s*\("
)
FN = re.compile(
    r"\s*(?:#\[[^\]]*\]\s*)?(?:pub(?:\(crate\))?\s+)?(?:unsafe\s+)?fn\s+([A-Za-z_0-9]+)"
)


def scanned_files(root: str):
    out = []
    for pat in ("runtime/rs/src/*.rs", "crates/almide-kernel/src/*.rs"):
        for p in sorted(glob.glob(f"{root}/{pat}")):
            if p.split("/")[-1].startswith("libm"):
                continue
            out.append(p)
    return out


def enumerate_units(root: str):
    units = {}
    for path in scanned_files(root):
        rel = path[len(root) + 1 :]
        fn = None
        for line in open(path, encoding="utf-8"):
            m = FN.match(line)
            if m:
                fn = m.group(1)
            if line.lstrip().startswith("//"):
                continue
            if CALL.search(line):
                key = (rel, fn or "?")
                units[key] = units.get(key, 0) + 1
    return units


if __name__ == "__main__":
    root = sys.argv[1] if len(sys.argv) > 1 else "."
    for (f, fn), n in sorted(enumerate_units(root).items()):
        print(f"{f} :: {fn} :: {n}")
