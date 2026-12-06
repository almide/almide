"""usage: python3 places.py <package-dir>...

For every call that takes a place (a path, a variable's name, a command, a
url) in the non-test sources under each <package-dir>/src, say how the place
is written at the call: a string literal, a string with an interpolation, or
anything else (a name, a call, a field).
"""
import os
import re
import sys

KINDS = {
    "file": r"\bfs\.(read_text|read_bytes|read_lines|write_text|write_bytes|append_text|list_dir|mkdir_p|remove|remove_all|exists|copy|rename)\(",
    "environment": r"\benv\.(get|set)\(",
    "command": r"\bprocess\.(exec|exec_status|start|exec_in)\(",
    "network": r"\bhttp\.(get|post|put|delete|patch|head|request|new_request|post_json|get_json)\(",
}


# the place is the first argument, except where the method comes first
PLACE_IS_SECOND = {"request", "new_request"}


def arg_at(text, start, index):
    """the text of argument `index` of the call whose `(` is at start-1"""
    for _ in range(index):
        skipped = first_arg(text, start)
        start = text.index(skipped, start) + len(skipped)
        if start >= len(text) or text[start] != ",":
            return ""
        start += 1
    return first_arg(text, start)


def first_arg(text, start):
    """the text of the argument that begins at start"""
    depth, i, in_str = 0, start, False
    while i < len(text):
        c = text[i]
        if in_str:
            if c == "\\":
                i += 2
                continue
            if c == '"':
                in_str = False
        elif c == '"':
            in_str = True
        elif c in "([{":
            depth += 1
        elif c in ")]}":
            if depth == 0:
                break
            depth -= 1
        elif c == "," and depth == 0:
            break
        i += 1
    return text[start:i].strip()


def classify(arg):
    if re.fullmatch(r'"(?:[^"\\]|\\.)*"', arg, re.S):
        return "interpolated" if "${" in arg else "literal"
    return "other"


def main(dirs):
    total = {k: {"literal": 0, "interpolated": 0, "other": 0} for k in KINDS}
    for d in dirs:
        for root, _, files in os.walk(os.path.join(d, "src")):
            for f in files:
                if not f.endswith(".almd") or f.endswith("_test.almd"):
                    continue
                text = open(os.path.join(root, f), encoding="utf-8", errors="replace").read()
                text = re.sub(r"//[^\n]*", "", text)
                for kind, pat in KINDS.items():
                    for m in re.finditer(pat, text):
                        index = 1 if m.group(1) in PLACE_IS_SECOND else 0
                        total[kind][classify(arg_at(text, m.end(), index))] += 1
    print("%-12s %8s %13s %6s" % ("kind", "literal", "interpolated", "other"))
    for kind, c in total.items():
        print("%-12s %8d %13d %6d" % (kind, c["literal"], c["interpolated"], c["other"]))


if __name__ == "__main__":
    main(sys.argv[1:])
