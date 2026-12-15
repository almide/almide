#!/usr/bin/env python3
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


def names(doc):
    for job_id, job in doc["jobs"].items():
        yield job.get("name", job_id)
        for step in job.get("steps", []):
            if "name" in step:
                yield step["name"]


def unheard_jobs(doc, own_text, path):
    def writes(step):
        run = step.get("run") or ""
        return bool(WRITES_ISSUE.search(run)) or path in run and bool(WRITES_ISSUE.search(own_text))

    jobs = doc["jobs"]
    heard = set()
    for job_id, job in jobs.items():
        always = re.search(r"always\(\)|!cancelled\(\)", str(job.get("if", "")))
        for step in filter(writes, job.get("steps", [])):
            when = str(step.get("if", ""))
            if re.search(r"(?<!!)(failure|always)\(\)", when):
                heard.add(job_id)
            elif always and not when:
                todo = [job_id]
                while todo:
                    j = todo.pop()
                    heard.add(j)
                    needs = jobs[j].get("needs") or []
                    todo += [needs] if isinstance(needs, str) else needs
    return sorted(set(jobs) - heard)


def problems(texts, routes, read):
    docs = {f: yaml.safe_load(t) for f, t in texts.items()}
    errs, rows = [], {}
    for r in routes:
        wf = r.get("workflow", "")
        if wf in rows:
            errs.append(f"{wf}: two rows")
        rows[wf] = r
        if wf not in docs:
            errs.append(f"{wf}: stale row, no such workflow")
        if "means" not in r and "own" not in r:
            errs.append(f"{wf}: a row needs `means`, `own`, or both")
        if "means" in r and not r["means"].strip():
            errs.append(f"{wf}: `means` is empty; say what red means and what to do")
        if ("delivered" in r) != ("means" in r and "own" in r):
            errs.append(f"{wf}: `delivered` goes with both `means` and `own`, and only then")
        for pattern in r.get("delivered", []) if wf in docs else []:
            if not any(re.search(pattern, n) for n in names(docs[wf])):
                errs.append(f"{wf}: `delivered` names {pattern!r}, which no job or step matches")
        if "own" in r:
            path = r["own"]
            text = read(path)
            if text is None or not WRITES_ISSUE.search(text):
                errs.append(f"{wf}: `own` names {path}, which writes no issue")
            elif path != f".github/workflows/{wf}" and path not in texts.get(wf, ""):
                errs.append(f"{wf}: `own` names {path}, which the workflow never runs")
            elif "means" not in r and wf in docs:
                errs += [f"{wf}: job {j!r} can fail with no step of its own route running; "
                         "add `means` and `delivered`" for j in unheard_jobs(docs[wf], text, path)]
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

    def without(wf, *keys):
        return [{k: v for k, v in x.items() if x["workflow"] != wf or k not in keys} for x in routes]

    for wf, job in [("fuzz-nightly.yml", "build"), ("ledger-counts.yml", "drift"),
                    ("readme-freshness.yml", "freshness")]:
        refused(f"{wf} delivering only its findings", f"job '{job}' can fail with no step",
                r=without(wf, "means", "delivered"))
    refused("both routes and no boundary between them", "`delivered` goes with both",
            r=without("fuzz-nightly.yml", "delivered"))
    refused("a delivered step that was renamed", "which no job or step matches",
            t={**texts, "readme-freshness.yml": texts["readme-freshness.yml"].replace("Fail the run when", "Red when")})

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
    def job(name, conclusion, *failed):
        return {"name": name, "conclusion": conclusion,
                "steps": [{"name": s, "conclusion": "failure"} for s in failed]}

    own = next(x["delivered"] for x in routes if x["workflow"] == "fuzz-nightly.yml")
    shard = "Generative differential fuzz (shard 1, x86_64)"
    found = job("Night verdict", "failure", "Fail the night on correctness findings")
    blind = job("Night verdict", "failure", "Fail the night when no shard reported")
    for label, args, expected in [
        ("a night with findings", ("failure", [job(shard, "success"), found]), ("success", [])),
        ("findings and a reclaimed shard", ("failure", [job(shard, "failure", "Fuzz"), found]), ("success", [])),
        ("a red coverage gate", ("failure", [job("MC/DC (#566)", "failure", "x")]), ("success", [])),
        ("no shard reported", ("failure", [blind]), ("failure", ["Night verdict"])),
        ("the build broke beside findings", ("failure", [job("Build", "failure", "x"), found]), ("failure", ["Build"])),
        ("the issue could not be written", ("failure", [job("Night verdict", "failure", "Open / update tracking issue")]),
         ("failure", ["Night verdict"])),
        ("no job started", ("startup_failure", []), ("startup_failure", [])),
        ("a job died before any step", ("failure", [job("Build", "failure")]), ("failure", ["Build"])),
    ]:
        conclusion, states = rt.undelivered(*args, own)
        want(label, (conclusion, sorted(n for n, c in states.items() if c in rt.RED)), expected)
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
    print("red-routes self-test OK: 12 forged trees refused, 28 routing decisions held")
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
