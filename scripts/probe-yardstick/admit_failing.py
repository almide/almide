#!/usr/bin/env python3
"""A probe's helper, never a gate's: compile a proof file and, each time a proof fails, print the
kernel's message, put `Admitted.` in place of that proof in a COPY, and go on -- so that one run
shows the first error of every failing proof and not only the first of the file.

  admit_failing.py <file.v> <work dir> [coqc arguments ...]

The copy is <work dir>/<file.v>; the file itself is never changed. Exit 0 when the file compiled
as it is; 1 when a proof had to be given up (the names are printed) or when an error stands
outside a proof (a definition or a statement: nothing to give up there)."""
import os
import re
import subprocess
import sys


def main():
    src, work, args = sys.argv[1], sys.argv[2], sys.argv[3:]
    os.makedirs(work, exist_ok=True)
    name = os.path.basename(src)
    path = os.path.join(work, name)
    lines = open(src, encoding="utf-8").read().split("\n")
    given_up = []
    for _ in range(200):
        open(path, "w", encoding="utf-8").write("\n".join(lines))
        r = subprocess.run(["coqc"] + args + [name], cwd=work, capture_output=True, text=True)
        if r.returncode == 0:
            sys.stdout.write(r.stdout)
            break
        err = r.stderr + r.stdout
        m = re.search(r'File "[^"]*", line (\d+), characters (\d+)-(\d+)', err)
        if not m:
            print("coqc failed and named no line:\n" + err[-3000:])
            return 1
        at = int(m.group(1)) - 1
        start = max((i for i in range(at + 1) if lines[i].startswith("Proof")), default=None)
        stmt = max((i for i in range(at + 1) if re.match(r"(Lemma|Theorem|Example|Corollary) ", lines[i])), default=None)
        end = next((i for i in range(at, len(lines)) if lines[i].strip() in ("Qed.", "Defined.")), None)
        if start is not None and lines[start].rstrip().endswith(("Qed.", "Defined.")):
            end = start if start == at else None          # a proof written on one line
        inside = start is not None and stmt is not None and end is not None and stmt <= start <= at \
            and not any(lines[i].strip() in ("Qed.", "Defined.", "Admitted.") for i in range(start, at))
        what = re.match(r"\w+ (\w+)", lines[stmt]).group(1) if stmt is not None else "?"
        print(f"== line {at + 1}" + (f", in the proof of `{what}`" if inside else " (not inside a proof)") + ":")
        print("   | " + lines[at].strip()[:300])
        print("\n".join("   " + x for x in err.strip().split("\n")[-40:]))
        if not inside:
            print("== an error outside a proof: nothing to give up, the file does not compile")
            return 1
        given_up.append(what)
        # the same number of lines, so that the next message's line is the file's own
        lines[start:end + 1] = ["Admitted."] + [""] * (end - start)
    if given_up:
        print(f"== {len(given_up)} proof(s) did not go through and were given up IN THE COPY to read the others: "
              + ", ".join(given_up))
        return 1
    print("== the file compiles as it is")
    return 0


if __name__ == "__main__":
    sys.exit(main())
