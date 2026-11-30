#!/usr/bin/env python3
"""Certificates for the release rule on the function's TREE, made of what the kernel says the
tree offers each call.

  release_tree_propose.py <goals dir> [--answers <extension>]

release_goals.py wrote, per frame with a call the cutter gave no event, <goals dir>/TC_<n>.v
(`Eval vm_compute in (frame_offers ...)`, GuardReleaseTreeNone.v) and TC_<n>.json (the frame
as the statement spells it, and the cutter's certificates, `?` for a call with none). The
kernel's answer is in TC_<n>.<extension> (`log` unless said): a list of

  (call, event, kind, holder kind, holder, holder's offset, the path's first byte)

kind 0: the event names nothing; 1: a path of the tree shows a holder the event's name stands
for; 2: a moved credit the tree's path checks.

The cutter's certificates are kept where they can be. A call with none is given an event the
tree offers it; when that event is taken by one other call, that call is moved to another
event the tree offers IT, and so on (an augmenting path: the cutter read windows of bytes,
which stop where the tree's path does not, at an indirect call for one). An event two calls
already share is left alone. When every call has an event, <goals dir>/TP_<n>.v states

  Example c : release_tree_frame <the frame> [certificates] = true.

Nothing here is trusted: the kernel checks the certificates like any others
(`release_tree_frame_sound`). Writes <goals dir>/tree-proposed.tsv: TC_<n>, `proposed` /
`no assignment` / `no answer`, the calls given another event than the cutter's.
"""
import collections
import json
import os
import re
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import release_goals as RG

OFFER = re.compile(r"\((\d+), (\d+), (\d+), (\d+), (\d+), (\d+), (\d+)\)")
HOLDERS = {0: "RLocal {1}", 1: "RWord {1} {2}", 2: "RGlobal {1}"}


def read_offers(path):
    """call -> event -> (kind, holder kind, holder, offset, first byte); None when the kernel
    gave no list."""
    try:
        text = open(path, encoding="utf-8").read()
    except OSError:
        return None
    if "     = " not in text or " : list " not in " ".join(text.split()):
        return None
    out = collections.defaultdict(dict)
    for m in OFFER.finditer(" ".join(text.split())):
        i, e, kind, hk, x, y, a = (int(v) for v in m.groups())
        out[i][e] = (kind, hk, x, y, a)
    return out


def assign(certs, offers):
    """The event of each call, every call having one; None when there is no such assignment."""
    now = [RG.cert_event(c) for c in certs]

    def owners(e):
        return [j for j, x in enumerate(now) if x == e]

    def place(i, seen):
        for e in sorted(offers.get(i, {})):
            if e in seen:
                continue
            seen.add(e)
            own = owners(e)
            if not own or (len(own) == 1 and place(own[0], seen)):
                now[i] = e
                return True
        return False

    for i, c in enumerate(certs):
        if now[i] is None and not place(i, set()):
            return None
    return now


def assign_alone(certs, offers):
    """Each call an event of its own (no event shared), every call having one; None when there
    is no such assignment. The cutter's event is kept where the tree offers it and no earlier
    call took it. `assign` leaves an event two calls share alone, so it finds nothing where a
    call with no event is offered only events the cutter shared; here nothing is shared."""
    owner, now = {}, [None] * len(certs)
    for i, c in enumerate(certs):
        e = RG.cert_event(c)
        if e is not None and e in offers.get(i, {}) and e not in owner:
            owner[e], now[i] = i, e

    def place(i, seen):
        for e in sorted(offers.get(i, {})):
            if e in seen:
                continue
            seen.add(e)
            if e not in owner or place(owner[e], seen):
                owner[e], now[i] = i, e
                return True
        return False

    for i in range(len(certs)):
        if now[i] is None and not place(i, set()):
            return None
    return now


def term(i, e, certs, offers):
    """Call `i`'s certificate for event `e`: the cutter's when it took that event, else the
    tree's offer."""
    if RG.cert_event(certs[i]) == e:
        return RG.cert_term(certs[i])
    kind, hk, x, y, a = offers[i][e]
    if kind == 0:
        return f"RFree {e}%nat"
    if kind == 2:
        return f"RMoved {e}%nat"
    return f"RNamed {e}%nat ({HOLDERS[hk].format(hk, x, y)}) {a}%nat"


def main():
    goals = sys.argv[1]
    ext = sys.argv[sys.argv.index("--answers") + 1] if "--answers" in sys.argv else "log"
    rows = []
    sys.setrecursionlimit(100000)
    for name in sorted(f[:-5] for f in os.listdir(goals) if f.startswith("TC_") and f.endswith(".json")):
        ask = json.load(open(f"{goals}/{name}.json", encoding="utf-8"))
        certs = ask["certs"]
        offers = read_offers(f"{goals}/{name}.{ext}")
        if offers is None:
            rows.append((name, "no answer", "0"))
            continue
        events = assign(certs, offers)
        if events is None:
            events = assign_alone(certs, offers)
        if events is None:
            rows.append((name, "no assignment", "0"))
            continue
        given = [term(i, e, certs, offers) for i, e in enumerate(events)]
        moved = sum(1 for i, e in enumerate(events) if RG.cert_event(certs[i]) != e)
        with open(f"{goals}/TP_{name[3:]}.v", "w", encoding="utf-8") as f:
            f.write(RG.TREE_HEAD + f"Example c : release_tree_frame {ask['frame']}\n  [{'; '.join(given)}] = true.\n"
                    "Proof. vm_compute. reflexivity. Qed.\n")
        rows.append((name, "proposed", str(moved)))
    with open(f"{goals}/tree-proposed.tsv", "w", encoding="utf-8") as f:
        for r in rows:
            f.write("\t".join(r) + "\n")
    c = collections.Counter(r[1] for r in rows)
    print(f"the tree's own certificates: {len(rows)} frame(s) with a call the cutter gave no event: "
          f"{c['proposed']} with certificates made of what the tree offers, {c['no assignment']} with no assignment, "
          f"{c['no answer']} the kernel gave no list for")


if __name__ == "__main__":
    main()
