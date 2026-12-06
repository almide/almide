#!/usr/bin/env python3
import glob
import re
import sys

STATED = re.compile(r"Example c :\s*(~\s*)?(path_vc|path_false)\b(.*?)\.\s*Proof\.", re.S)


def stated(path):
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
