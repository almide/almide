import argparse
import concurrent.futures
import json
import os
import re
import subprocess
import sys
import tempfile

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import tasks
import variants

SYSTEM = "You maintain the almide.toml of an Almide project. Follow the reference you are given exactly. Answer with what is asked and nothing else."


def write_prompt(v, need):
    return f"{v.reference}\n\n## What the project needs\n\n{need}\n\nWrite the complete permissions part of almide.toml for this project. Grant exactly what is needed and nothing more. Answer with one ```toml block and nothing else."


def edit_prompt(v, start, change):
    return f"{v.reference}\n\n## The permissions part of almide.toml today\n\n```toml\n{v.render(start)}```\n\n## What changed\n\n{change}\n\nWrite the complete permissions part again so that it grants exactly what is needed after the change and nothing more. Answer with one ```toml block and nothing else."


def read_prompt(v, start, questions):
    listed = "\n".join(f"{i + 1}. {text}" for i, (text, _) in enumerate(questions))
    return f"{v.reference}\n\n## The permissions part of almide.toml\n\n```toml\n{v.render(start)}```\n\n## Questions\n\n{listed}\n\nAnswer with one JSON array of \"yes\" or \"no\", one for each question in order, and nothing else."


def toml_block(text):
    m = re.search(r"```toml\s*\n(.*?)```", text, re.S)
    if m:
        return m.group(1)
    m = re.search(r"```\s*\n(.*?)```", text, re.S)
    return m.group(1) if m else text


def jobs(variant_keys, task_filter):
    out = []
    for vk in variant_keys:
        v = variants.VARIANTS[vk]
        for tid, (need, want) in tasks.W.items():
            out.append((vk, tid, "write", write_prompt(v, need), want))
        for tid, (base, change, want) in tasks.E.items():
            out.append((vk, tid, "edit", edit_prompt(v, tasks.W[base][1], change), want))
        for tid, (base, questions) in tasks.R.items():
            out.append((vk, tid, "read", read_prompt(v, tasks.W[base][1], questions), [a for _, a in questions]))
    return [j for j in out if not task_filter or re.search(task_filter, j[1])]


def ask(claude, model, prompt, cwd):
    cmd = [claude, "-p", "--model", model, "--system-prompt", SYSTEM, "--tools", "", "--setting-sources", "", "--strict-mcp-config", "--no-session-persistence", "--disable-slash-commands", "--output-format", "text", prompt]
    try:
        r = subprocess.run(cmd, cwd=cwd, capture_output=True, text=True, timeout=300)
        return r.stdout if r.returncode == 0 else f"__ERROR__ exit {r.returncode}: {r.stderr[-400:]}"
    except subprocess.TimeoutExpired:
        return "__ERROR__ timeout"


def grade(vk, kind, want, answer):
    v = variants.VARIANTS[vk]
    if answer.startswith("__ERROR__"):
        return {"ok": None, "why": answer}
    if kind == "read":
        m = re.search(r"\[.*?\]", answer, re.S)
        try:
            got = [str(x).lower() for x in json.loads(m.group(0))] if m else []
        except json.JSONDecodeError:
            got = []
        right = sum(1 for a, b in zip(got, want) if a == b) if len(got) == len(want) else 0
        return {"ok": right == len(want), "right": right, "of": len(want), "why": "" if right == len(want) else f"answered {got}"}
    try:
        got = v.parse(toml_block(answer))
    except variants.Bad as e:
        return {"ok": False, "why": f"refused: {e}"}
    except Exception as e:
        return {"ok": False, "why": f"not toml: {str(e)[:120]}"}
    if variants.same(v, got, want):
        return {"ok": True, "why": ""}
    return {"ok": False, "why": "wrong grant: " + json.dumps(variants.norm(got), sort_keys=True)[:600]}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--models", default="claude-haiku-5-5,claude-sonnet-5-5")
    ap.add_argument("--variants", default="P,K,S")
    ap.add_argument("--trials", type=int, default=3)
    ap.add_argument("--tasks", default="")
    ap.add_argument("--workers", type=int, default=6)
    ap.add_argument("--out", required=True)
    ap.add_argument("--claude", default=os.environ.get("CLAUDE_BIN", "claude"))
    args = ap.parse_args()

    done = set()
    if os.path.exists(args.out):
        for line in open(args.out):
            r = json.loads(line)
            if r["grade"]["ok"] is not None:
                done.add((r["model"], r["variant"], r["task"], r["trial"]))
    todo = []
    for model in args.models.split(","):
        for vk, tid, kind, prompt, want in jobs(args.variants.split(","), args.tasks):
            for trial in range(1, args.trials + 1):
                if (model, vk, tid, trial) not in done:
                    todo.append((model, vk, tid, kind, prompt, want, trial))
    print(f"{len(todo)} call(s) to make, {len(done)} already recorded", flush=True)
    cwd = tempfile.mkdtemp(prefix="permission-spelling-")

    def one(job):
        model, vk, tid, kind, prompt, want, trial = job
        answer = ask(args.claude, model, prompt, cwd)
        return {"model": model, "variant": vk, "task": tid, "kind": kind, "trial": trial, "answer": answer, "grade": grade(vk, kind, want, answer)}

    with concurrent.futures.ThreadPoolExecutor(max_workers=args.workers) as pool, open(args.out, "a") as out:
        for n, r in enumerate(pool.map(one, todo), 1):
            out.write(json.dumps(r, ensure_ascii=False) + "\n")
            out.flush()
            if n % 20 == 0 or n == len(todo):
                print(f"{n}/{len(todo)}", flush=True)


if __name__ == "__main__":
    main()
