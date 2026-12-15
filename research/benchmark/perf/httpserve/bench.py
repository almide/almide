#!/usr/bin/env python3
"""Almide's http server against hyper's HTTP/1.1 server, on one echo (#5139).

Builds httpserve.almd (native, --release), hyper-ref/ (cargo) and load/load.rs
(rustc), then runs every server under every mode and connection count for
--runs interleaved rounds. Reports requests a second and the p50 / p99 of one
request as the median of the rounds with the least and the most of them.

  bench.py [--runs 5] [--seconds 2] [--conns 1,8,32] [--body 300]
           [--modes keep,close] [--requests N] [--out FILE.json]
           [--server NAME=BINARY ...]   more servers, for an A/B of two builds

Mode keep is persistent connections: Almide serves with http.serve_keep_alive
and the run fails if a server closes one. Mode close asks every server for one
request a connection, Almide serving with http.serve_with_limits.
Each of those leaves an entry in the kernel's tables for a minute or two;
--requests ends a round early, so that a machine with small tables (a CI
runner) does not start dropping connections.
"""
import argparse, json, os, platform, socket, statistics, subprocess, sys, tempfile, time

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.abspath(os.path.join(HERE, "../../../.."))
ALMIDE = os.environ.get("ALMIDE_BIN", os.path.join(ROOT, "target/release/almide"))


def build(work):
    """The three binaries: {"almide": …, "hyper": …} and the client."""
    run = lambda cmd, **kw: subprocess.run(cmd, check=True, stdout=subprocess.DEVNULL, **kw)
    almide, client = os.path.join(work, "httpserve"), os.path.join(work, "load")
    run([ALMIDE, "build", os.path.join(HERE, "httpserve.almd"), "--release", "-o", almide])
    target = os.environ.get("CARGO_TARGET_DIR", os.path.join(ROOT, "target"))
    run(["cargo", "build", "--release", "--locked", "--quiet", "--manifest-path", os.path.join(HERE, "hyper-ref/Cargo.toml")],
        env={**os.environ, "CARGO_TARGET_DIR": target})
    run(["rustc", "--edition", "2021", "-C", "opt-level=3", "-o", client, os.path.join(HERE, "load/load.rs")])
    return {"almide": almide, "hyper": os.path.join(target, "release/httpserve-hyper-ref")}, client


def free_port():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def measure(binary, client, conns, seconds, body, mode, requests):
    """One server process under one load; its tally as the client printed it."""
    port = free_port()
    # The idle time of a kept connection; the hyper reference keeps them anyway.
    keep = ["10000"] if mode == "keep" else []
    server = subprocess.Popen([binary, str(port), *keep], stdout=subprocess.DEVNULL)
    try:
        for _ in range(200):
            try:
                socket.create_connection(("127.0.0.1", port), timeout=1).close()
                break
            except OSError:
                time.sleep(0.02)
        else:
            sys.exit(f"{binary} never listened")
        out = subprocess.run([client, str(port), str(conns), str(seconds), str(body), mode, str(requests)], check=True, stdout=subprocess.PIPE).stdout
    finally:
        server.terminate()
        server.wait()
    tally = json.loads(out)
    if tally["requests"] == 0:
        sys.exit(f"{binary}: no request was answered in a round ({mode}, {conns} connections, {tally['errors']} errors): "
                 "the machine is refusing connections, so this run measures nothing")
    # The warm-up opens them, so a connect after it is one that was closed.
    if mode == "keep" and tally["connects"] > 0:
        sys.exit(f"{binary}: {tally['connects']} connections were opened again in mode keep: it does not keep them")
    return tally


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--runs", type=int, default=5)
    p.add_argument("--seconds", type=float, default=2)
    p.add_argument("--conns", default="1,8,32")
    p.add_argument("--body", type=int, default=300)
    p.add_argument("--modes", default="keep,close")
    p.add_argument("--requests", type=int, default=0, help="measured requests a round, at most (0: no bound)")
    p.add_argument("--out")
    p.add_argument("--server", action="append", default=[], metavar="NAME=BINARY")
    a = p.parse_args()
    results = []
    with tempfile.TemporaryDirectory(prefix="httpserve-") as work:
        servers, client = build(work)
        servers.update(s.split("=", 1) for s in a.server)
        for mode in a.modes.split(","):
            for conns in map(int, a.conns.split(",")):
                rounds = {name: [] for name in servers}
                for _ in range(a.runs):
                    for name, binary in servers.items():
                        rounds[name].append(measure(binary, client, conns, a.seconds, a.body, mode, a.requests))
                for name, runs in rounds.items():
                    row = {"mode": mode, "conns": conns, "server": name, "errors": sum(r["errors"] for r in runs), "runs": runs}
                    for k in ("rps", "p50_us", "p99_us"):
                        vals = [r[k] for r in runs]
                        row[k] = {"median": statistics.median(vals), "min": min(vals), "max": max(vals)}
                    results.append(row)
                    cell = lambda k: "{median:>9,.0f} ({min:,.0f}-{max:,.0f})".format(**row[k])
                    print(f"{mode:5} c={conns:<3} {name:12} rps {cell('rps')}  p50 us {cell('p50_us')}  p99 us {cell('p99_us')}  errors {row['errors']}", flush=True)
    if a.out:
        with open(a.out, "w") as f:
            json.dump({"host": platform.platform(), "cpus": os.cpu_count(), "seconds": a.seconds, "body": a.body, "requests": a.requests, "results": results}, f, indent=1)


if __name__ == "__main__":
    main()
