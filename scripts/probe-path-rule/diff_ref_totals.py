#!/usr/bin/env python3
"""Add up what the parts of a sharded scripts/probe-diff-ref.sh run printed.

  diff_ref_totals.py <out.txt> [<out.txt> ...]

Each file is one part's output. Lines that are the same but for their whole numbers are one
line here, with the numbers added place by place (a percentage is left out: it is not a sum).
An engine's version is taken out of the line first and printed once. A SETTING a line prints
(states a test, the fuel) is added up like a count: divide it by the number of parts. A line
that lists one disagreement is not added.
"""
import collections
import re
import sys

NODE = re.compile(r"node v[0-9.]+ \(V8 [0-9a-z.\-]+\)")
WASMTIME = re.compile(r"wasmtime [0-9.]+ \([^)]*\)")
ROCQ = re.compile(r"The Rocq Prover, version [0-9.]+")
PCT = re.compile(r" ?\(?[0-9]+\.[0-9]+%\)?")
NUM = re.compile(r"(?<![A-Za-z0-9_.])[0-9]+(?![A-Za-z0-9_.])")


def main():
    order, sums, versions = [], {}, collections.OrderedDict()
    parts = 0
    for path in sys.argv[1:]:
        parts += 1
        for line in open(path, encoding="utf-8", errors="replace"):
            line = line.rstrip("\n")
            for rx, name in ((NODE, "node"), (WASMTIME, "wasmtime"), (ROCQ, "Rocq")):
                for v in rx.findall(line):
                    versions[v] = versions.get(v, 0) + 1
                line = rx.sub(name, line)
            if not line.strip() or line.lstrip().startswith(("!!", "X_", "C_", "part ")) or "\t" in line:
                continue
            line = PCT.sub("", line)
            key = NUM.sub("#", line)
            nums = [int(v) for v in NUM.findall(line)]
            if key not in sums:
                sums[key] = [0] * len(nums)
                order.append(key)
            sums[key] = [a + b for a, b in zip(sums[key], nums)]
    print(f"== {parts} part(s) added up; versions seen: " + "; ".join(f"{v} ({n} line(s))" for v, n in versions.items()))
    for key in order:
        it = iter(sums[key])
        print(re.sub("#", lambda _m: str(next(it)), key))


if __name__ == "__main__":
    main()
