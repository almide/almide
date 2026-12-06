import collections
import json
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import run
import tasks
import variants


def kind_of_miss(r):
    g = r["grade"]
    if g["ok"]:
        return "ok"
    why = g.get("why", "")
    if why.startswith("refused") or why.startswith("not toml"):
        return "spelling"
    return "answer" if r["kind"] == "read" else "content"


def differences(r):
    want = tasks.W[r["task"]][1] if r["task"] in tasks.W else tasks.E[r["task"]][2]
    v = variants.VARIANTS[r["variant"]]
    try:
        got = variants.norm(v.parse(run.toml_block(r["answer"])))
    except Exception:
        return []
    want = variants.norm(want)
    out = []
    for part in ("program", "tests"):
        for k in sorted(set(got[part]["kinds"]) | set(want[part]["kinds"])):
            a, b = got[part]["kinds"].get(k, "absent"), want[part]["kinds"].get(k, "absent")
            if a != b:
                out.append(describe(part, k, a, b))
        if got[part]["native"] != want[part]["native"]:
            out.append(f"{part}: native list differs")
    for p in sorted(set(got["packages"]) | set(want["packages"])):
        a, b = got["packages"].get(p), want["packages"].get(p)
        if a is None:
            out.append("a package's table is missing")
        elif b is None:
            out.append("a table for a package that needs none")
        elif a != b:
            if a["native"] != b["native"]:
                out.append("package: native list differs")
            for k in sorted(set(a["kinds"]) | set(b["kinds"])):
                x, y = a["kinds"].get(k, "absent"), b["kinds"].get(k, "absent")
                if x != y:
                    out.append(describe("package", k, x, y))
    return sorted(set(out))


def describe(part, kind, got, want):
    if got == "absent":
        return f"{part}: a kind that is needed is not granted"
    if want == "absent":
        return f"{part}: a kind that is not needed is granted"
    if got == ["*"]:
        return f"{part}: every place granted where named places were asked"
    return f"{part}: the places differ"


def main():
    rows = [json.loads(line) for path in sys.argv[1:] for line in open(path)]
    rows = [r for r in rows if r["grade"]["ok"] is not None]
    models = sorted({r["model"] for r in rows})
    print(f"{len(rows)} graded answers\n")
    print("| model | spelling | task | answers | right | wrong spelling | wrong content |")
    print("|---|---|---|---|---|---|---|")
    for m in models:
        for vk in variants.VARIANTS:
            for kind in ("write", "edit", "read"):
                sel = [r for r in rows if r["model"] == m and r["variant"] == vk and r["kind"] == kind]
                c = collections.Counter(kind_of_miss(r) for r in sel)
                print(f"| {m} | {vk} | {kind} | {len(sel)} | {c['ok']} | {c['spelling']} | {c['content'] + c['answer']} |")
    print("\n| spelling | answers | right | wrong spelling | wrong content |")
    print("|---|---|---|---|---|")
    for vk in variants.VARIANTS:
        sel = [r for r in rows if r["variant"] == vk]
        c = collections.Counter(kind_of_miss(r) for r in sel)
        print(f"| {vk} ({variants.VARIANTS[vk].name}) | {len(sel)} | {c['ok']} | {c['spelling']} | {c['content'] + c['answer']} |")
    print("\nright answers by trial, each spelling (the spread of one run):")
    for vk in variants.VARIANTS:
        per = []
        for m in models:
            for t in sorted({r["trial"] for r in rows}):
                sel = [r for r in rows if r["variant"] == vk and r["model"] == m and r["trial"] == t]
                per.append(f"{sum(1 for r in sel if r['grade']['ok'])}/{len(sel)}")
        print(f"  {vk}: " + " ".join(per))
    print("\nwrong answers by task (write and edit), P / K / S:")
    for tid in list(tasks.W) + list(tasks.E):
        cells = []
        for vk in variants.VARIANTS:
            sel = [r for r in rows if r["task"] == tid and r["variant"] == vk]
            cells.append(f"{sum(1 for r in sel if not r['grade']['ok'])}/{len(sel)}")
        if any(not c.startswith("0/") for c in cells):
            print(f"  {tid}: " + " ".join(cells))
    print("\nwhat was wrong, counted once per answer and spelling:")
    seen = collections.Counter()
    for r in rows:
        if r["kind"] == "read" or r["grade"]["ok"]:
            continue
        if kind_of_miss(r) == "spelling":
            seen[(r["variant"], "the manifest is refused: " + r["grade"]["why"][:80])] += 1
            continue
        for d in differences(r):
            seen[(r["variant"], d)] += 1
    for (vk, d), n in sorted(seen.items(), key=lambda x: (x[0][1], x[0][0])):
        print(f"  {n:3d}  {vk}  {d}")


if __name__ == "__main__":
    main()
