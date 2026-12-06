"""usage: python3 own.py <almide> <project-dir>...

What each project's OWN code reaches. For every project the manifest is given
`[permissions] allow = []` (the directory is changed in place: run it on a
copy), every non-test source file under src/ is checked as an entry, and the
kinds named in the violations of the project's own functions are collected.
A violation in a function of a dependency (its first segment is a name under
[dependencies]) is left out. `Abort` and `IO.stderr` reached only through
`panic` are left out as well (ADR-0041 D8).
"""
import os
import re
import subprocess
import sys


def set_empty_allow(manifest):
    text = open(manifest, encoding="utf-8").read()
    had_table = re.search(r"^\[permissions\]", text, re.M) is not None
    if had_table:
        if re.search(r"^allow\s*=", text, re.M):
            text = re.sub(r"^allow\s*=.*$", "allow = []", text, flags=re.M)
        else:
            text = re.sub(r"^\[permissions\]\s*$", "[permissions]\nallow = []", text, flags=re.M)
    else:
        text = text.rstrip("\n") + "\n\n[permissions]\nallow = []\n"
    # a table this release refuses, unrelated to the question
    text = re.sub(r"^\[targets\][^\[]*", "", text, flags=re.M)
    open(manifest, "w", encoding="utf-8").write(text)
    return had_table


def dependency_names(manifest):
    text = open(manifest, encoding="utf-8").read()
    m = re.search(r"^\[dependencies\]\s*$(.*?)(?=^\[|\Z)", text, re.M | re.S)
    names = set(re.findall(r"^([A-Za-z0-9_\-]+)\s*=", m.group(1), re.M)) if m else set()
    names |= set(re.findall(r"^\[dependencies\.([A-Za-z0-9_\-]+)\]", text, re.M))
    return names


def sweep(almide, project):
    manifest = os.path.join(project, "almide.toml")
    had_table = set_empty_allow(manifest)
    deps = dependency_names(manifest)
    files = []
    for root, _, names in os.walk(os.path.join(project, "src")):
        files += [os.path.join(root, n) for n in names if n.endswith(".almd") and not n.endswith("_test.almd")]
    kinds, other_errors, checked = set(), 0, 0
    for f in sorted(files):
        try:
            out = subprocess.run([almide, "check", os.path.relpath(f, project)], cwd=project, stdin=subprocess.DEVNULL,
                                 capture_output=True, text=True, timeout=120)
        except subprocess.TimeoutExpired:
            other_errors += 1
            continue
        checked += 1
        text = out.stdout + out.stderr
        if re.search(r"^error\[E\d+\]", text, re.M) or "Failed to fetch" in text:
            other_errors += 1
        fn, own = None, False
        lines = text.splitlines()
        for i, line in enumerate(lines):
            m = re.match(r"error: capability violation in `([^`]+)`", line)
            if m:
                fn = m.group(1)
                own = fn.split(".")[0] not in deps
                continue
            m = re.match(r"\s+([A-Za-z.]+) is not in \[permissions\]", line)
            if m and own:
                kind = m.group(1)
                path = lines[i + 1] if i + 1 < len(lines) else ""
                if kind in ("Abort", "IO.stderr") and re.search(r"→ panic \(", path):
                    continue
                kinds.add(kind)
    return had_table, len(files), other_errors, sorted(kinds)


def main(almide, projects):
    rows = []
    for p in projects:
        if not os.path.isfile(os.path.join(p, "almide.toml")):
            continue
        had_table, files, errs, kinds = sweep(almide, p)
        rows.append((os.path.basename(p.rstrip("/")), had_table, files, errs, kinds))
    for name, had_table, files, errs, kinds in sorted(rows, key=lambda r: (len(r[4]), r[0])):
        print("%-22s table=%-3s files=%-4d files-with-other-errors=%-3d kinds=%s" % (
            name, "yes" if had_table else "no", files, errs, ", ".join(kinds) or "(none)"))
    none = [r for r in rows if not r[4]]
    print("projects: %d   own code reaches nothing: %d   own code reaches a kind: %d" % (
        len(rows), len(none), len(rows) - len(none)))


if __name__ == "__main__":
    main(os.path.abspath(sys.argv[1]), sys.argv[2:])
