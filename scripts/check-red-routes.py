#!/usr/bin/env python3
"""Every workflow that can go red with nobody waiting has somewhere to say so (#3033).

    check-red-routes.py [--self-test]

Reads .github/workflows/*.yml, .github/red-routes.toml and the `workflows:` list
of red-route.yml. A workflow on a schedule, or on pushes to develop, needs one
row: `means` (the listener opens its issue, so the listener must name it) or
`own` (a file that writes an issue itself, and that the workflow runs).
"""
import glob
import importlib.util
import os
import re
import sys
import tomllib

import yaml

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LISTENER = "red-route.yml"
WRITES_ISSUE = re.compile(r"gh issue (create|comment)")


def unattended(doc):
    on = doc.get("on", doc.get(True)) or {}
    if not isinstance(on, dict):
        on = {k: None for k in ([on] if isinstance(on, str) else on)}
    if "schedule" in on:
        return True
    if "push" not in on:
        return False
    push = on["push"] or {}
    if "branches" in push:
        return "develop" in push["branches"]
    return "tags" not in push and "develop" not in push.get("branches-ignore", [])


def problems(texts, routes, read):
    """texts: {file name: yaml text}; routes: rows; read: path -> text or None."""
    docs = {f: yaml.safe_load(t) for f, t in texts.items()}
    errs, rows = [], {}
    for r in routes:
        wf = r.get("workflow", "")
        if wf in rows:
            errs.append(f"{wf}: two rows")
        rows[wf] = r
        if wf not in docs:
            errs.append(f"{wf}: stale row, no such workflow")
        if ("means" in r) == ("own" in r):
            errs.append(f"{wf}: a row has exactly one of `means` and `own`")
        elif "means" in r and not r["means"].strip():
            errs.append(f"{wf}: `means` is empty; say what red means and what to do")
        elif "own" in r:
            path = r["own"]
            text = read(path)
            if text is None or not WRITES_ISSUE.search(text):
                errs.append(f"{wf}: `own` names {path}, which writes no issue")
            elif path != f".github/workflows/{wf}" and path not in texts.get(wf, ""):
                errs.append(f"{wf}: `own` names {path}, which the workflow never runs")
    needs = {f for f, d in docs.items() if f != LISTENER and unattended(d)}
    errs += [f"{f}: runs unattended and has no row in .github/red-routes.toml; "
             "its red would reach nobody" for f in sorted(needs - set(rows))]
    if LISTENER not in docs:
        return errs + [f"{LISTENER}: missing, so nothing listens"]
    on = docs[LISTENER].get("on", docs[LISTENER].get(True))
    heard = set(on["workflow_run"]["workflows"])
    want = {docs[f]["name"]: f for f, r in rows.items() if "means" in r and f in docs}
    errs += [f"{want[n]}: {LISTENER} does not listen to {n!r}" for n in sorted(set(want) - heard)]
    errs += [f"{LISTENER}: listens to {n!r}, which no `means` row names" for n in sorted(heard - set(want))]
    return errs


def tree():
    texts = {os.path.basename(p): open(p, encoding="utf-8").read()
             for p in glob.glob(f"{ROOT}/.github/workflows/*.yml")}
    routes = tomllib.load(open(f"{ROOT}/.github/red-routes.toml", "rb"))["route"]

    def read(path):
        p = os.path.join(ROOT, path)
        return open(p, encoding="utf-8").read() if os.path.isfile(p) else None
    return texts, routes, read


def self_test():
    failures = []

    def want(label, got, expected):
        if got != expected:
            failures.append(f"{label}: expected {expected!r}, got {got!r}")

    texts, routes, read = tree()

    def refused(label, needle, t=texts, r=routes):
        errs = problems(t, r, read)
        if not any(needle in e for e in errs):
            failures.append(f"{label}: not refused with {needle!r}; got {errs}")

    want("the tree as committed", problems(texts, routes, read), [])
    refused("a schedule with no row", "would reach nobody",
            r=[x for x in routes if x["workflow"] != "shard-balance.yml"])
    refused("a new nightly nobody routed", "brand-new.yml: runs unattended",
            t={**texts, "brand-new.yml": "name: N\non:\n  schedule:\n    - cron: '0 0 * * *'\njobs: {}\n"})
    name = yaml.safe_load(texts["shard-balance.yml"])["name"]
    refused("a route the listener lost", "does not listen to",
            t={**texts, LISTENER: texts[LISTENER].replace(f'      - "{name}"\n', "")})
    refused("a renamed workflow", "which no `means` row names",
            t={**texts, "shard-balance.yml": texts["shard-balance.yml"].replace(name, "Renamed")})
    refused("a deleted workflow", "stale row", t={k: v for k, v in texts.items() if k != "shard-balance.yml"})
    refused("an `own` that writes no issue", "writes no issue",
            r=[{**x, "own": "Makefile"} if "own" in x else x for x in routes])
    refused("an empty `means`", "`means` is empty",
            r=[{**x, "means": " "} if "means" in x else x for x in routes])

    spec = importlib.util.spec_from_file_location("route_red_run", f"{ROOT}/scripts/route-red-run.py")
    rt = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(rt)
    last = {"run": 10, "red": ["perf"]}
    for label, args, expected in [
        ("first red", ("failure", 10, {"perf": "failure"}, None, 0), "open"),
        ("first green", ("success", 10, {"perf": "success"}, None, 0), "ignore"),
        ("same red an hour later", ("failure", 11, {"perf": "failure"}, last, 1), "quiet"),
        ("same red a day later", ("failure", 11, {"perf": "failure"}, last, 24), "comment"),
        ("another job went red", ("failure", 11, {"perf": "failure", "t": "timed_out"}, last, 1), "comment"),
        ("recovered", ("success", 11, {"perf": "success"}, last, 1), "close"),
        ("docs-only run skipped the red job", ("success", 11, {"perf": "skipped"}, last, 1), "ignore"),
        ("the red job is gone", ("success", 11, {"other": "success"}, last, 1), "ignore"),
        ("an older green finished late", ("success", 9, {"perf": "success"}, last, 1), "ignore"),
        ("cancelled", ("cancelled", 11, {"perf": "cancelled"}, last, 1), "ignore"),
    ]:
        want(label, rt.decide(*args), expected)
    for args, expected in [(("merge_group", "gh-readonly-queue/develop/x", True), True),
                           (("merge_group", "gh-readonly-queue/develop/x", False), False),
                           (("schedule", "develop", False), True),
                           (("push", "main", False), False),
                           (("pull_request", "develop", False), False)]:
        want(f"speaks for develop {args}", rt.speaks_for_develop(*args), expected)
    for statuses, expected in [(["behind"], True), (["ahead", "identical"], True),
                               (["ahead", "diverged"], False), (["ahead"] * 12, False)]:
        seen = iter(statuses)
        want(f"landed {statuses[:2]}", rt.has_landed(lambda: next(seen), wait=lambda _: None), expected)
    tricky = ["a --> b -- c", "shard (1/6)"]
    want("job names survive the marker", rt.last_state([rt.state_line(3, ["x"]), rt.state_line(7, tricky)]),
         {"run": 7, "red": tricky})

    if failures:
        print("RED ROUTES SELF-TEST FAIL", *failures, sep="\n  ", file=sys.stderr)
        return 1
    print("red-routes self-test OK: 7 forged trees refused, 20 routing decisions held")
    return 0


if __name__ == "__main__":
    if sys.argv[1:] == ["--self-test"]:
        sys.exit(self_test())
    found = problems(*tree())
    if found:
        print("RED ROUTES FAIL", *found, sep="\n  ", file=sys.stderr)
        sys.exit(1)
    rows = tree()[1]
    print(f"red-routes OK: {len(rows)} unattended workflow(s), "
          f"{sum('means' in r for r in rows)} routed here, {sum('own' in r for r in rows)} by their own step")
