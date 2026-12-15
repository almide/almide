#!/usr/bin/env python3
"""Deliver one completed workflow run to its `gate-red` issue (#3033).

    route-red-run.py <run id> [--dry-run]

Red: open the workflow's one issue, or comment on it when the red changed or the
last word is a day old. Green: close it, but only when every job that was red
passed in this run; a docs-only run that skips those jobs is not a recovery.
Decisions are pure functions; scripts/check-red-routes.py --self-test drives them.
"""
import datetime as dt
import json
import os
import re
import subprocess
import sys
import time
import tomllib

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
REPO = os.environ.get("GITHUB_REPOSITORY", "almide/almide")
LABEL = "gate-red"
RED = {"failure", "timed_out", "startup_failure"}
REPEAT_HOURS = 20
ESCALATE_DAYS = 3
STATE = re.compile(r"<!-- red-route (\{.*?\}) -->")


def speaks_for_develop(event, branch, landed):
    if event == "merge_group":
        return landed
    return event in {"schedule", "push", "workflow_dispatch"} and branch == "develop"


def decide(conclusion, run_number, jobs, last, hours_since):
    if last and run_number < last["run"]:
        return "ignore"
    if conclusion in RED:
        red = sorted(n for n, c in jobs.items() if c in RED)
        if last is None:
            return "open"
        if red == last["red"] and hours_since < REPEAT_HOURS:
            return "quiet"
        return "comment"
    if conclusion == "success" and last is not None:
        return "close" if all(jobs.get(n) == "success" for n in last["red"]) else "ignore"
    return "ignore"


def undelivered(conclusion, jobs, delivered):
    def own(j):
        failed = [s["name"] for s in j.get("steps") or [] if s["conclusion"] in RED]
        return any(re.search(d, j["name"]) for d in delivered) or bool(failed) and all(
            any(re.search(d, n) for d in delivered) for n in failed)

    states = {j["name"]: "success" if j["conclusion"] in RED and own(j) else j["conclusion"] for j in jobs}
    if conclusion in RED and any(j["conclusion"] in RED for j in jobs) and not RED & set(states.values()):
        conclusion = "success"
    return conclusion, states


def has_landed(status_of, wait=time.sleep, tries=12):
    for _ in range(tries):
        status = status_of()
        if status in {"behind", "identical"}:
            return True
        if status != "ahead":
            return False
        wait(30)
    return False


def marker(workflow):
    return f"<!-- red-route-for:{workflow} -->"


def state_line(run_number, red):
    body = json.dumps({"run": run_number, "red": red}).replace("-", "\\u002d")
    return f"<!-- red-route {body} -->"


def last_state(texts):
    found = [json.loads(m) for t in texts for m in STATE.findall(t)]
    return max(found, key=lambda s: s["run"]) if found else None


def api(path, *args):
    out = subprocess.run(["gh", "api", *args, path], capture_output=True, text=True)
    if out.returncode != 0:
        raise SystemExit(f"::error::route-red-run: gh api {path}: {out.stderr.strip()}")
    return json.loads(out.stdout)


def pages(path):
    return [x for page in api(path, "--paginate", "--slurp") for x in page]


def verdict_lines(job_id):
    notes = api(f"repos/{REPO}/check-runs/{job_id}/annotations?per_page=20")
    lines = [n["message"].splitlines()[0] for n in notes
             if n["annotation_level"] == "failure" and n["message"].strip()
             and not n["message"].startswith("Process completed with exit code")]
    return [x.replace("`", "'")[:300] for x in lines[:5]]


def main(run_id, dry):
    run = api(f"repos/{REPO}/actions/runs/{run_id}")
    workflow = os.path.basename(run["path"].split("@")[0])
    rows = tomllib.load(open(f"{ROOT}/.github/red-routes.toml", "rb"))["route"]
    row = next((r for r in rows if r["workflow"] == workflow and "means" in r), None)
    if row is None:
        raise SystemExit(f"::error::route-red-run: {workflow} has no `means` row in .github/red-routes.toml")
    means = row["means"]

    landed = False
    if run["event"] == "merge_group":
        landed = has_landed(lambda: api(f"repos/{REPO}/compare/develop...{run['head_sha']}")["status"])
    if not speaks_for_develop(run["event"], run["head_branch"], landed):
        print(f"route-red-run: {workflow} #{run['run_number']} ({run['event']}) does not speak for develop")
        return

    pages_of_jobs = api(f"repos/{REPO}/actions/runs/{run_id}/jobs?per_page=100", "--paginate", "--slurp")
    jobs = [j for page in pages_of_jobs for j in page["jobs"]]
    issue = next((i for i in pages(f"repos/{REPO}/issues?state=open&labels={LABEL}&per_page=100")
                  if marker(workflow) in (i["body"] or "")), None)
    last, hours = None, 0.0
    if issue:
        comments = pages(f"repos/{REPO}/issues/{issue['number']}/comments?per_page=100")
        routed = [c for c in comments if STATE.search(c["body"] or "")]
        last = last_state([issue["body"]] + [c["body"] for c in routed])
        spoke = max([issue["created_at"]] + [c["created_at"] for c in routed])
        now = dt.datetime.now(dt.timezone.utc)
        hours = (now - dt.datetime.fromisoformat(spoke.replace("Z", "+00:00"))).total_seconds() / 3600
        age_days = (now - dt.datetime.fromisoformat(issue["created_at"].replace("Z", "+00:00"))).days

    conclusion, states = undelivered(run["conclusion"], jobs, row.get("delivered", []))
    action = decide(conclusion, run["run_number"], states, last, hours)
    where = f"#{issue['number']}" if issue else "no open issue"
    print(f"route-red-run: {workflow} #{run['run_number']} {run['conclusion']} (undelivered: {conclusion}) -> {action} ({where})")

    def gh(*args):
        if dry:
            print("DRY RUN: gh " + " ".join(args))
            return
        subprocess.run(["gh", *args, "--repo", REPO], check=True)

    stale_red = issue and conclusion in RED and age_days >= ESCALATE_DAYS
    if stale_red and "P-high" not in [x["name"] for x in issue["labels"]]:
        gh("issue", "edit", str(issue["number"]), "--add-label", "P-high")
    if action in {"ignore", "quiet"}:
        return
    sha = run["head_sha"][:9]
    if action == "close":
        gh("issue", "close", str(issue["number"]), "--comment",
           f"Green again at `{sha}`: {run['html_url']}. Every job that was red passed.")
        return

    red = [j for j in jobs if states[j["name"]] in RED]
    body = [f"`{workflow}` was **{run['conclusion']}** at `{sha}` ({run['event']}): {run['html_url']}", ""]
    for j in red:
        steps = [s["name"] for s in j.get("steps", []) if s["conclusion"] in RED]
        body.append(f"- [{j['name']}]({j['html_url']})" + (f": {'; '.join(steps)}" if steps else ""))
        body += [f"  - `{x}`" for x in verdict_lines(j["id"])]
    if not red:
        body.append("- the run has no failed job: it did not start, so read the workflow file first")
    body += ["", f"**What red means here.** {means}", ""]
    if action == "open":
        body += ["This issue closes itself when the jobs above pass on develop.", marker(workflow)]
    body.append(state_line(run["run_number"], sorted(j["name"] for j in red)))
    text = "\n".join(body)
    if dry:
        print(text)
    if action == "open":
        if not dry:
            subprocess.run(["gh", "label", "create", LABEL, "--color", "B60205", "--repo", REPO, "--description",
                            "Opened by a scheduled workflow: its verdict needs someone to act"], capture_output=True)
        gh("issue", "create", "--title", f"Red on develop: {run['name']}",
           "--label", LABEL, "--label", "A-ci", "--body", text)
    else:
        gh("issue", "comment", str(issue["number"]), "--body", text)


if __name__ == "__main__":
    args = [a for a in sys.argv[1:] if a != "--dry-run"]
    if len(args) != 1 or not args[0].isdigit():
        raise SystemExit(__doc__)
    main(args[0], "--dry-run" in sys.argv)
