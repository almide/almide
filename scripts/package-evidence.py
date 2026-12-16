#!/usr/bin/env python3
"""Measure a package version, re-check its evidence record, attach PMU provenance
(ADR-0046 D4, D5).

    package-evidence.py measure PKG --out RECORD --entry PROGRAM [--entry ...]
                        --limit-allocs N --limit-bytes N [--almide BIN]
        write the evidence record of the package at PKG
    package-evidence.py recheck RECORD --package PKG [--almide BIN]
        measure again and exit 1 unless every count is the record's
    package-evidence.py pmu RECORD --package PKG --entry PROGRAM [--almide BIN]
        run PROGRAM natively under `perf stat` and append a [[pmu]] row
    package-evidence.py --self-test

A record is bound to the package version by `subject`, the `h1:` tree hash
almide takes of the package (Go's dirhash Hash1 over its regular files, links
not followed). `almide check --profile critical` looks it up as
evidence/<hex of that hash>.toml in the root project when [trust] says
`evidence = "require"`.

The counts are deterministic: the structural wasm leg's allocation counters,
`ALMIDE_WASM_ALLOC_COUNT=1 almide run PROGRAM --target wasm`, the counters
almide's own allocation ledger is kept in. They are the same on every machine
for one almide, so the record names the almide that measured it, and a check
by another almide refuses it. Pass or fail is decided on them alone: each
count against its limit.

A PMU run is provenance. Its row names the machine, this script by hash, the
one-line command that re-runs it anywhere `perf` runs, and the output file by
hash; nothing decides on it.

Each program runs in a copy of the package, so the package itself is never
written. Order of work: measure, pmu (optional), recheck, then sign with
scripts/sign-review-record.py, which signs an evidence record for `measured`.
"""
import base64
import hashlib
import os
import platform
import re
import shutil
import subprocess
import sys
import tempfile
import tomllib

COUNTER = "wasm-alloc"
SWITCH = "ALMIDE_WASM_ALLOC_COUNT"
LINE = re.compile(r"__ALMD_WASM_ALLOC allocs=(\d+) reused=\d+ bytes=(\d+)")
SELF = os.path.relpath(os.path.abspath(__file__), os.path.dirname(os.path.dirname(os.path.abspath(__file__))))


def subject_of(root):
    lines = []
    for dirpath, dirnames, filenames in os.walk(root, followlinks=False):
        dirnames[:] = [d for d in dirnames if not os.path.islink(os.path.join(dirpath, d))]
        for name in filenames:
            path = os.path.join(dirpath, name)
            if os.path.islink(path) or not os.path.isfile(path):
                continue
            rel = os.path.relpath(path, root).replace(os.sep, "/")
            with open(path, "rb") as f:
                lines.append((rel.encode("utf-8"), hashlib.sha256(f.read()).hexdigest()))
    lines.sort()
    text = "".join(f"{h}  {rel.decode('utf-8')}\n" for rel, h in lines)
    return "h1:" + base64.b64encode(hashlib.sha256(text.encode("utf-8")).digest()).decode()


def hex_of(subject):
    return base64.b64decode(subject[3:]).hex()


def almide_version(almide):
    out = subprocess.run([almide, "--version"], capture_output=True, text=True, check=True).stdout.split()
    if len(out) < 2:
        raise SystemExit(f"`{almide} --version` printed no version")
    return out[1]


def counted(almide, package, entry):
    with tempfile.TemporaryDirectory() as scratch:
        copy = os.path.join(scratch, "package")
        shutil.copytree(package, copy, symlinks=True, ignore=shutil.ignore_patterns(".git", "target"))
        env = dict(os.environ, **{SWITCH: "1"})
        run = subprocess.run(
            [almide, "--allow-switch", SWITCH, "run", entry, "--target", "wasm"],
            cwd=copy, env=env, capture_output=True, text=True,
        )
    found = LINE.findall(run.stderr)
    if run.returncode != 0 or not found:
        raise SystemExit(f"`{entry}` did not run to a count (exit {run.returncode}):\n{run.stderr[-2000:]}")
    allocs, size = found[-1]
    return int(allocs), int(size)


def quoted(s):
    return '"' + s.replace("\\", "\\\\").replace('"', '\\"') + '"'


def option(argv, name, many=False):
    vals = [argv[i + 1] for i, a in enumerate(argv[:-1]) if a == name]
    if many:
        return vals
    return vals[-1] if vals else None


def required(argv, name):
    v = option(argv, name)
    if v is None:
        raise SystemExit(f"{name} is required\n{__doc__}")
    return v


def measure(argv):
    package = argv[0]
    out = required(argv, "--out")
    entries = option(argv, "--entry", many=True)
    if not entries:
        raise SystemExit(f"name at least one --entry\n{__doc__}")
    limit_allocs, limit_bytes = int(required(argv, "--limit-allocs")), int(required(argv, "--limit-bytes"))
    almide = option(argv, "--almide") or "almide"
    with open(os.path.join(package, "almide.toml"), "rb") as f:
        manifest = tomllib.load(f).get("package", {})
    subject = subject_of(package)
    text = (
        'unit = "evidence"\n'
        f"package = {quoted(manifest.get('name', ''))}\n"
        f"version = {quoted(manifest.get('version', ''))}\n"
        f"subject = {quoted(subject)}\n"
        f"almide = {quoted(almide_version(almide))}\n"
    )
    for entry in entries:
        allocs, size = counted(almide, package, entry)
        text += (
            f"\n[[cost]]\nentry = {quoted(entry)}\ncounter = \"{COUNTER}\"\nallocs = {allocs}\nbytes = {size}\n"
            f"limit_allocs = {limit_allocs}\nlimit_bytes = {limit_bytes}\n"
        )
    expected = f"{hex_of(subject)}.toml"
    if os.path.basename(out) != expected:
        print(f"note: almide looks the record up as evidence/{expected}", file=sys.stderr)
    os.makedirs(os.path.dirname(os.path.abspath(out)), exist_ok=True)
    with open(out, "w") as f:
        f.write(text)
    print(f"wrote {out} for {subject}")


def recheck(argv):
    path = argv[0]
    package = required(argv, "--package")
    almide = option(argv, "--almide") or "almide"
    with open(path, "rb") as f:
        record = tomllib.load(f)
    faults = []
    subject = subject_of(package)
    if record.get("subject") != subject:
        faults.append(f"the record is for {record.get('subject')}, and the package hashes to {subject}")
    version = almide_version(almide)
    if record.get("almide") != version:
        faults.append(f"the record was measured by almide {record.get('almide')}, and this is almide {version}")
    for row in record.get("cost", []):
        allocs, size = counted(almide, package, row["entry"])
        if (allocs, size) != (row["allocs"], row["bytes"]):
            faults.append(f"`{row['entry']}` counts allocs={allocs} bytes={size}; the record says allocs={row['allocs']} bytes={row['bytes']}")
        if allocs > row["limit_allocs"] or size > row["limit_bytes"]:
            faults.append(f"`{row['entry']}` is over its limits ({row['limit_allocs']} allocs, {row['limit_bytes']} bytes)")
    if not record.get("cost"):
        faults.append("the record measures no program")
    if faults:
        raise SystemExit("recheck failed:\n  " + "\n  ".join(faults))
    print(f"recheck: {path} matches the package and this almide; sign it for `measured` if you vouch for it")


def machine():
    model = platform.processor() or platform.machine()
    try:
        with open("/proc/cpuinfo") as f:
            for line in f:
                if line.startswith("model name"):
                    model = line.split(":", 1)[1].strip()
                    break
    except OSError:
        pass
    return f"{platform.system()} {platform.machine()}, {model}, {os.cpu_count()} cpus"


def pmu(argv):
    path = argv[0]
    package = required(argv, "--package")
    entry = required(argv, "--entry")
    almide = option(argv, "--almide") or "almide"
    if shutil.which("perf") is None:
        raise SystemExit("perf is not on PATH: a PMU run needs Linux perf (linux-tools)")
    with tempfile.TemporaryDirectory() as scratch:
        copy = os.path.join(scratch, "package")
        shutil.copytree(package, copy, symlinks=True, ignore=shutil.ignore_patterns(".git", "target"))
        binary = os.path.join(scratch, "program")
        subprocess.run([almide, "build", entry, "-o", binary, "--release"], cwd=copy, check=True)
        stat = subprocess.run(
            ["perf", "stat", "-x", ",", "-e", "instructions:u,cycles:u", "-r", "5", binary],
            cwd=copy, capture_output=True, text=True, check=True,
        )
    slug = re.sub(r"[^A-Za-z0-9]+", "-", entry).strip("-")
    out = os.path.join(os.path.dirname(os.path.abspath(path)), "pmu", f"{os.path.splitext(os.path.basename(path))[0]}-{slug}.txt")
    os.makedirs(os.path.dirname(out), exist_ok=True)
    with open(out, "w") as f:
        f.write(f"# {machine()}\n# almide {almide_version(almide)}\n{stat.stderr}")
    with open(out, "rb") as f:
        out_digest = hashlib.sha256(f.read()).hexdigest()
    with open(os.path.abspath(__file__), "rb") as f:
        script_digest = hashlib.sha256(f.read()).hexdigest()
    rel = os.path.relpath(out, os.path.dirname(os.path.dirname(os.path.abspath(path))))
    rerun = f"python3 {SELF} pmu {path} --package {package} --entry {entry}"
    row = (
        f"\n[[pmu]]\nmachine = {quoted(machine())}\nscript = {quoted(SELF)}\nscript_sha256 = \"sha256:{script_digest}\"\n"
        f"rerun = {quoted(rerun)}\noutput = {quoted(rel)}\noutput_sha256 = \"sha256:{out_digest}\"\n"
    )
    with open(path, "a") as f:
        f.write(row)
    print(f"appended a [[pmu]] row to {path}; its output is {out}")


def self_test():
    with tempfile.TemporaryDirectory() as d:
        os.makedirs(os.path.join(d, "a"))
        with open(os.path.join(d, "b"), "w") as f:
            f.write("x")
        with open(os.path.join(d, "a", "c"), "w") as f:
            f.write("xx")
        os.symlink(os.path.join(d, "b"), os.path.join(d, "link"))
        got = subject_of(d)
    want = "h1:bg5lhNR5s6sTkHoIvrf/yiWBqXkufslMcTC6knQAqZ4="
    if got != want:
        raise SystemExit(f"package-evidence self-test: the subject differs from almide's package_evidence test vector\n got {got}\nwant {want}")
    if hex_of(want) != base64.b64decode(want[3:]).hex() or len(hex_of(want)) != 64:
        raise SystemExit("package-evidence self-test: the store name is not 64 hex digits")
    if LINE.search("__ALMD_WASM_ALLOC allocs=3 reused=1 bytes=48 frees=2 reclaimed=0 live=1 heap_end=9") is None:
        raise SystemExit("package-evidence self-test: the counter line no longer reads")
    print("package-evidence self-test: the subject matches almide's test vector and the counter line reads")


def main(argv):
    if argv[1:] == ["--self-test"]:
        return self_test()
    if len(argv) < 3 or argv[1] not in ("measure", "recheck", "pmu"):
        raise SystemExit(__doc__)
    {"measure": measure, "recheck": recheck, "pmu": pmu}[argv[1]](argv[2:])


if __name__ == "__main__":
    main(sys.argv)
