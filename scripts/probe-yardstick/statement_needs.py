#!/usr/bin/env python3
"""Do the statements require a file nobody compiled?

  statement_needs.py <proofs dir> <statements dir> ...

A statement begins by requiring files of the development (`From AlmideTrust Require [Import]
A B C.`). When one of them was not compiled, the statement does not compile, and every
statement of its kind is answered "did not compile": a whole rule's answers were lost that way
in the yardstick's runs (the acquire and release statements), with nothing printed but a count.

For each directory, and each kind of statement in it (the file name up to its first `_`), this
reads the first statement and prints the files it requires that have no compiled form
(`<name>.vo`) in the proofs directory. Exit code 1 when anything is missing.
"""
import glob
import os
import re
import sys

REQUIRE = re.compile(r"From\s+AlmideTrust\s+Require\s+(?:Import\s+|Export\s+)?([^.]*)\.", re.S)


def main():
    proofs, missing = sys.argv[1], 0
    for d in sys.argv[2:]:
        first = {}
        for p in sorted(glob.glob(f"{d}/*.v")):
            first.setdefault(os.path.basename(p).split("_")[0], p)
        for kind, p in sorted(first.items()):
            text = open(p, encoding="utf-8", errors="replace").read(200000)
            need = sorted({name for block in REQUIRE.findall(text) for name in block.split()})
            lack = [n for n in need if not os.path.exists(f"{proofs}/{n}.vo")]
            if lack:
                missing += 1
                print(f"   !! the {kind}_ statements under {os.path.basename(d)}/ require file(s) that were not compiled: "
                      f"{' '.join(lack)} (each of them will be answered 'did not compile')")
    if not missing:
        print("   every kind of statement requires only files that were compiled")
    return 1 if missing else 0


if __name__ == "__main__":
    sys.exit(main())
