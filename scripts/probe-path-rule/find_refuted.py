#!/usr/bin/env python3
"""Find, for a statement the kernel did not accept, a refutation on file: a file of
<refuted dir> that proves the negation of the very same statement.

  find_refuted.py <statement.v> <refuted dir>

The statement holds `Example c : path_vc <alloc> [bytes] [rest] <true|false> (<block>).`; a
refutation holds `~ path_vc` or `path_false` of the same arguments, number for number. Prints
the refutation's path, or nothing.
"""
import glob
import re
import sys

STATED = re.compile(r"Example c :\s*(~\s*)?(path_vc|path_false)\b(.*?)\.\s*Proof\.", re.S)


def stated(path):
    """(is it a refutation, the statement's arguments): `~ path_vc ...` and `path_false ...`
    (GuardPathFalse.v: the bytes are a path, and one state with a memory of bytes leaves the
    range outside) both refute `path_vc` of the same arguments."""
    m = STATED.search(open(path, encoding="utf-8").read())
    if not m:
        return None, None
    return bool(m.group(1)) or m.group(2) == "path_false", " ".join(m.group(3).split())


def main():
    neg, want = stated(sys.argv[1])
    if want is None or neg:
        return
    for p in sorted(glob.glob(f"{sys.argv[2]}/*.v")):
        n, have = stated(p)
        if n and have == want:
            print(p)
            return


if __name__ == "__main__":
    main()
