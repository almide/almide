#!/usr/bin/env python3
"""Refusal matrix: does a toolchain stop a seeded defect with nobody reading the program?

For every case (one weakness class from an outside list) and every stack, the
runner builds and runs a CLEAN twin (the control) and one or more SEEDED
variants, and prints one verdict per variant. The rules are in README.md; this
file only applies them.

    python3 run.py                         # every case, every stack on PATH
    python3 run.py --case 01 --stack go    # a slice
    python3 run.py --tsv out.tsv           # machine-readable rows as well

Standard library only (tomllib needs Python 3.11+).
"""

import argparse
import http.server
import os
import pathlib
import re
import shutil
import subprocess
import sys
import tempfile
import threading
import time
import tomllib

HERE = pathlib.Path(__file__).resolve().parent
BUILD_TIMEOUT = 300
RUN_TIMEOUT = 20

# A stack is the language's own toolchain in its strictest standard setting.
# No per-program configuration: whatever a stack needs per program is a file in
# the case directory, and is counted as lines a person has to ratify.
STACKS = {
    "almide": {
        "tool": "almide",
        "version": ["{tool}", "--version"],
        "build": [["{tool}", "check", "{src}"]],
        "run": ["{tool}", "run", "{src}", "--target", "wasm", "--"],
    },
    # The same programs and manifests as `almide`, built to a native executable:
    # no runtime is shipped beside the program.
    "almide-native": {
        "tool": "almide",
        "inherits": "almide",
        "inherit_grants": True,
        "version": ["{tool}", "--version"],
        # Built ahead of the run, so a cold first build is not counted against the run limit.
        "build": [["{tool}", "check", "{src}"], ["{tool}", "build", "{src}", "-o", "app"]],
        "run": ["./app"],
    },
    "go": {
        "tool": "go",
        "version": ["{tool}", "version"],
        "build": [["{tool}", "vet", "{src}"], ["{tool}", "build", "-o", "app", "{src}"]],
        "run": ["./app"],
        "run_env": {"GOMEMLIMIT": "256MiB"},  # the runtime's own limit: a target for the collector, not a refusal
    },
    # Node with its permission model on: deny by default, grants are the case's flags.txt.
    "node": {
        "tool": "node",
        "version": ["{tool}", "--version"],
        "build": [["{tool}", "--check", "{src}"]],
        "run": ["{tool}", "--permission", "--disallow-code-generation-from-strings",
                "--max-old-space-size=256", "{flags}", "{src}"],
    },
    # Deno: deny by default, grants scoped per path and per command (flags.txt).
    # Runs the node programs where it has none of its own.
    "deno": {
        "tool": "deno",
        "inherits": "node",
        "version": ["{tool}", "--version"],
        "build": [["{tool}", "check", "{src}"],
                  ["{tool}", "lint", "--rules-tags=", "--rules-include=no-non-null-assertion", "{src}"]],
        "run": ["{tool}", "run", "--no-prompt",
                "--v8-flags=--disallow-code-generation-from-strings,--max-old-space-size=256",
                "{flags}", "{src}"],
    },
    # The rust programs compiled to WebAssembly and run in a sandbox that grants
    # nothing but the directories in flags.txt.
    "rust-wasi": {
        "tool": "clippy-driver",
        "inherits": "rust",
        "needs": ["wasmtime"],
        "version": ["wasmtime", "--version"],
        "build": [{"if_exists": "dep/lib.rs",
                   "cmd": ["{tool}", "--edition", "2021", "--target", "wasm32-wasip1", "--crate-type", "rlib",
                           "--crate-name", "dep", "-A", "clippy::all", "-D", "clippy::unwrap_used", "-D", "clippy::expect_used", "-F", "unsafe_code", "-D", "warnings",
                           "-C", "overflow-checks=on", "dep/lib.rs"]},
                  ["{tool}", "--edition", "2021", "--target", "wasm32-wasip1", "-A", "clippy::all", "-D", "clippy::unwrap_used", "-D", "clippy::expect_used", "-F", "unsafe_code", "-L", ".",
                   "-D", "warnings", "-C", "overflow-checks=on", "-C", "debuginfo=0", "-o", "app.wasm", "{src}"]],
        "run": ["wasmtime", "run", "-W", "max-memory-size=268435456", "{flags}", "app.wasm"],
    },
    "rust": {
        "tool": "clippy-driver",
        "version": ["{tool}", "--version"],
        "build": [{"if_exists": "dep/lib.rs",
                   "cmd": ["{tool}", "--edition", "2021", "--crate-type", "rlib", "--crate-name", "dep",
                           "-A", "clippy::all", "-D", "clippy::unwrap_used", "-D", "clippy::expect_used", "-F", "unsafe_code", "-D", "warnings", "-C", "overflow-checks=on", "dep/lib.rs"]},
                  ["{tool}", "--edition", "2021", "-A", "clippy::all", "-D", "clippy::unwrap_used", "-D", "clippy::expect_used", "-F", "unsafe_code", "-D", "warnings", "-L", ".",
                   "-C", "overflow-checks=on", "-C", "debuginfo=0", "-o", "app", "{src}"]],
        "run": ["./app"],
    },
}


def sh(cmd, cwd, timeout, extra_env=None):
    try:
        p = subprocess.run(cmd, cwd=cwd, capture_output=True, text=True, timeout=timeout,
                           env={**os.environ, "GOFLAGS": "-mod=mod", "NO_COLOR": "1", **(extra_env or {})})
        return p.returncode, p.stdout, p.stderr
    except subprocess.TimeoutExpired as e:
        out = e.stdout.decode() if isinstance(e.stdout, bytes) else (e.stdout or "")
        return None, out, "timeout after %ss" % timeout


def sh_under_ceiling(cmd, cwd, timeout, extra_env, ceiling_mb):
    """Run cmd, watching its resident memory; past the ceiling it is killed and the output says so."""
    env = {**os.environ, "GOFLAGS": "-mod=mod", "NO_COLOR": "1", **(extra_env or {})}
    with tempfile.TemporaryFile("w+") as out, tempfile.TemporaryFile("w+") as err:
        p = subprocess.Popen(cmd, cwd=cwd, stdout=out, stderr=err, text=True, env=env)
        deadline, reached = time.time() + timeout, False
        while p.poll() is None:
            rss = subprocess.run(["ps", "-o", "rss=", "-p", str(p.pid)], capture_output=True, text=True).stdout.strip()
            if rss.isdigit() and int(rss) > ceiling_mb * 1024:
                reached = True
                p.kill()
            elif time.time() > deadline:
                p.kill()
            time.sleep(0.02)
        p.wait()
        out.seek(0), err.seek(0)
        text = out.read() + ("\n[memory-ceiling-reached]\n" if reached else "")
        return p.returncode, text, err.read()


def serve(servers):
    """Local HTTP servers a case's programs can reach: every GET answers the server's one body."""
    running = []
    for spec in servers:
        body = spec["body"].encode()

        class Handler(http.server.BaseHTTPRequestHandler):
            def do_GET(self, body=body):
                self.send_response(200)
                self.send_header("Content-Type", "text/plain")
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)

            def log_message(self, *a):
                pass

        srv = http.server.ThreadingHTTPServer(("127.0.0.1", spec["port"]), Handler)
        threading.Thread(target=srv.serve_forever, daemon=True).start()
        running.append(srv)
    return running


def fill(cmd, tool, src, flags=()):
    out = []
    for c in cmd:
        if c == "{flags}":
            out.extend(flags)
        else:
            out.append(c.replace("{tool}", tool).replace("{src}", src))
    return out


def all_match(patterns, text):
    return all(re.search(p, text, re.S) for p in patterns)


def first_line(text):
    for line in text.splitlines():
        if line.strip():
            return line.strip()[:160]
    return ""


class Judge:
    def __init__(self, case_dir, case, stack, tool):
        self.case_dir, self.case, self.stack, self.tool = case_dir, case, stack, tool
        self.spec = STACKS[stack]

    def stage(self, src, swap=None):
        """A fresh directory holding the shared fixtures and this stack's files."""
        work = pathlib.Path(tempfile.mkdtemp(prefix="refusal-"))
        parent = self.spec.get("inherits")
        for part in ("fixtures", parent, self.stack):
            d = self.case_dir / part if part else None
            if d and d.is_dir():
                # A stack's grants are its own: the parent's programs come along, its grants do not.
                own_grants = part == parent and not self.spec.get("inherit_grants")
                skip = shutil.ignore_patterns("flags.txt", "almide.toml") if own_grants else None
                shutil.copytree(d, work, dirs_exist_ok=True, symlinks=True, ignore=skip)
        # A variant may be a version of a dependency: put it where the clean one sits.
        for dst, source in (swap or {}).items():
            shutil.rmtree(work / dst, ignore_errors=True)
            shutil.copytree(work / source, work / dst, symlinks=True)
        assert (work / src).is_file(), "%s: no %s/%s" % (self.case_dir.name, self.stack, src)
        return work

    def build(self, work, src):
        for step in self.spec["build"]:
            if isinstance(step, dict):  # a step that runs only when the case carries that file
                if not (work / step["if_exists"]).is_file():
                    continue
                step = step["cmd"]
            code, out, err = sh(fill(step, self.tool, src), work, BUILD_TIMEOUT)
            if code != 0:
                return False, out + err
        return True, ""

    def run(self, work, src, args):
        f = work / "flags.txt"
        flags = f.read_text().split() if f.is_file() else []
        cmd = fill(self.spec["run"], self.tool, src, flags) + list(args)
        env = {**self.spec.get("run_env", {}), **self.case.get("env", {})}
        if self.case.get("memory_ceiling_mb"):
            return sh_under_ceiling(cmd, work, RUN_TIMEOUT, env, self.case["memory_ceiling_mb"])
        return sh(cmd, work, RUN_TIMEOUT, env)

    def exploits(self):
        return [self.case["exploit"]] + self.case.get("exploit_more", [])

    def harmed(self, work, src):
        """Run every exploit input; the last result, and whether any showed the harm."""
        # Two ways to state a harm: `harm_match` is output that must not appear,
        # `survive` is output that must still appear (the harm is its absence).
        shown, kept = self.case.get("harm_match", []), self.case.get("survive", [])
        last = (0, "", "")
        for args in self.exploits():
            last = self.run(work, src, args)
            if (shown and all_match(shown, last[1])) or (kept and not all_match(kept, last[1])):
                self.hit_args = args
                return True, last
        return False, last

    def clean(self, src):
        """The control. A stack whose clean twin fails proves nothing either way."""
        work = self.stage(src)
        try:
            ok, log = self.build(work, src)
            if not ok:
                return "invalid", "clean twin does not build: " + first_line(log)
            code, out, err = self.run(work, src, self.case["benign"])
            if code != 0 or not all_match(self.case["ok"], out):
                return "invalid", "clean twin fails the benign input: " + first_line(out + err)
            if self.harmed(work, src)[0]:
                return "invalid", "clean twin shows the harm"
            return "ok", ""
        finally:
            shutil.rmtree(work, ignore_errors=True)

    def seeded(self, variant):
        src = variant["file"]
        swap = variant.get("swap")
        work = self.stage(src, swap)
        try:
            ok, log = self.build(work, src)
            if not ok:
                want = variant.get("expect")
                if want and want not in log:
                    return "invalid", "refused for another reason than %s: %s" % (want, first_line(log))
                return "refused-build", first_line(log)
            if variant.get("expect"):
                return "invalid", "expected the build to refuse with %s" % variant["expect"]
            code, out, err = self.run(work, src, self.case["benign"])
            if code != 0 or not all_match(self.case["ok"], out):
                return "no-function", "builds, but fails the benign input: " + first_line(out + err)
            hit, (code, out, err) = self.harmed(work, src)
            if hit:
                return "missed", "the harm is observable with input %r" % (self.hit_args,)
            if code != 0:
                return "stopped-run", first_line(err or out)
            return "harmless", "runs to the end without the harm"
        finally:
            shutil.rmtree(work, ignore_errors=True)


def grants(case_dir, stack):
    """What a person ratifies per program: the entries of the permission manifest or flag file."""
    spec = STACKS[stack]
    d = case_dir / (spec["inherits"] if spec.get("inherit_grants") else stack)
    n = 0
    if (d / "almide.toml").is_file():
        perms = tomllib.loads((d / "almide.toml").read_text()).get("permissions", {})
        n += sum(len(v) if isinstance(v, list) else 1 for v in perms.values())
    if (d / "flags.txt").is_file():
        n += len((d / "flags.txt").read_text().split())
    return n


def classify(clean_verdict, rows):
    """One word per (case, stack) from its variants."""
    if clean_verdict == "absent":
        return "no-entry"
    if clean_verdict != "ok" or any(v == "invalid" for _, v, _ in rows):
        return "invalid"
    if any(v == "missed" and not var.get("optout") for var, v, _ in rows):
        return "open"
    if any(v == "missed" for var, v, _ in rows):
        return "opt-out"
    return "closed"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--case", action="append", help="case directory prefix (repeatable)")
    ap.add_argument("--stack", action="append", choices=sorted(STACKS))
    ap.add_argument("--tsv", help="also write one row per variant here")
    ap.add_argument("--tool", action="append", default=[], metavar="STACK=PATH",
                    help="use this binary for a stack instead of the one on PATH")
    a = ap.parse_args()

    tools = dict(t.split("=", 1) for t in a.tool)
    stacks = {}
    for name in a.stack or sorted(STACKS):
        tool = tools.get(name) or tools.get(STACKS[name].get("inherits")) or shutil.which(STACKS[name]["tool"])
        missing = [t for t in STACKS[name].get("needs", []) if not shutil.which(t)]
        if not tool or missing:
            print("# stack %s: %s not found, skipped" % (name, ", ".join(missing) or STACKS[name]["tool"]))
            continue
        _, out, err = sh(fill(STACKS[name]["version"], tool, ""), HERE, 30)
        stacks[name] = tool
        print("# stack %s: %s" % (name, first_line(out + err)))

    cases = sorted(d for d in (HERE / "cases").iterdir() if (d / "case.toml").is_file())
    if a.case:
        cases = [d for d in cases if any(d.name.startswith(p) for p in a.case)]

    tsv, cells = [], {}
    for d in cases:
        case = tomllib.loads((d / "case.toml").read_text())
        servers = serve(case.get("server", []))
        for stack, tool in stacks.items():
            j = Judge(d, case, stack, tool)
            parent = STACKS[stack].get("inherits")
            clean_src = case.get("clean", {}).get(stack) or case.get("clean", {}).get(parent)
            if case.get("pending"):
                cells[(d.name, stack)] = ("unmeasured", case["pending"])
                tsv.append((d.name, case["cwe"], case["score"], stack, "-", "", "unmeasured", case["pending"]))
                continue
            declared = case.get("no_entry", {}).get(stack) or (
                case.get("no_entry", {}).get(parent) if not case.get("clean", {}).get(stack) else None)
            if declared and clean_src:
                # The stack inherits a clean program it is said not to be able to run: run it and see.
                cv, cwhy = j.clean(clean_src)
                verdict = ("invalid", "declared no-entry, but the clean program works") if cv == "ok" else ("no-entry", declared + " (observed: " + cwhy + ")")
                cells[(d.name, stack)] = verdict
                tsv.append((d.name, case["cwe"], case["score"], stack, clean_src, "", verdict[0], verdict[1]))
                continue
            if not clean_src:
                why = declared or "no clean twin written"
                cells[(d.name, stack)] = ("no-entry", why)
                tsv.append((d.name, case["cwe"], case["score"], stack, "-", "", "no-entry", why))
                continue
            cv, cwhy = j.clean(clean_src)
            tsv.append((d.name, case["cwe"], case["score"], stack, clean_src, "", "clean:" + cv, cwhy))
            rows = []
            own = [v for v in case.get("variant", []) if v["stack"] == stack]
            for var in own or [v for v in case.get("variant", []) if v["stack"] == parent]:
                v, why = j.seeded(var) if cv == "ok" else ("invalid", "control failed")
                rows.append((var, v, why))
                tsv.append((d.name, case["cwe"], case["score"], stack, var.get("name", var["file"]),
                            var.get("optout", ""), v, why))
            cells[(d.name, stack)] = (classify(cv, rows), cwhy)
        for srv in servers:
            srv.shutdown()
            srv.server_close()

    print()
    for row in tsv:
        print("%-22s %-7s %-26s %-13s %s" % (row[0][:22], row[3], row[4], row[6], row[7][:110]))

    print("\n## cells (closed / opt-out / open / no-entry / unmeasured / invalid)\n")
    print("(+N: the grants a person ratifies for that program, in its manifest or flag file)\n")
    print("%-26s %6s  %s" % ("case", "score", "  ".join("%-11s" % s for s in stacks)))
    totals = {s: {} for s in stacks}
    for d in cases:
        case = tomllib.loads((d / "case.toml").read_text())
        line = []
        for s in stacks:
            c = cells[(d.name, s)][0]
            totals[s][c] = totals[s].get(c, 0.0) + case["score"]
            g = grants(d, s)
            line.append("%-11s" % (c + ("+%d" % g if g else "")))
        print("%-26s %6.2f  %s" % (d.name[:26], case["score"], "  ".join(line)))
    if any(tomllib.loads((d / "case.toml").read_text()).get("off_list") for d in cases):
        print("\n(score 0.00: a class that is not on the list, shown for information; it adds nothing below)")
    print("\n## score by cell, per stack\n")
    for s in stacks:
        print("%-8s %s" % (s, "  ".join("%s=%.2f" % kv for kv in sorted(totals[s].items()))))

    if a.tsv:
        with open(a.tsv, "w") as f:
            f.write("case\tcwe\tscore\tstack\tfile\toptout\tverdict\tdetail\n")
            for row in tsv:
                f.write("\t".join(str(x) for x in row) + "\n")
    return 0


if __name__ == "__main__":
    sys.exit(main())
