#!/usr/bin/env python3
"""Mechanical defects in a SHIPPED module, and what the ownership rules say of each.

The rules were designed while looking at twelve historical bugs, and the re-injection drills
were written by hand. Here the defects are made by a program, in the module's own bytes, one
instruction at a time, and each is judged with no healthy twin to compare with: a mutant is
REFUSED when the frame it changed is no longer accepted by a rule that accepts every recorded
frame of the unchanged module.

A mutant changes one instruction of one recorded function and keeps every byte's place (the
record's positions still mean what they meant):

  inc-dropped       a live call of the rc_inc routine becomes `drop` (the share is not taken)
  inc-other-local   the `local.get` that hands rc_inc its operand reads another i32 local
  rel-other-local   the `local.get` that hands a release routine its operand reads another one
  rel-dropped       a live call of a release routine becomes `drop` (a leak: no rule here is
                    about leaks; kept apart, to show what is NOT claimed)
  inc-same-value,   an `-other-local` change where the other local holds the very same value
  rel-same-value    at the call (by the cutter's own run over the longest window before it):
                    nothing was broken. These are the CONTROL: a change with no harm, which a
                    rule must still accept. (The label is the experiment's, not the kernel's.)
  rel-other-value   the release call is handed the SAME local as before, and the value in it is
                    another one: the nearest assignment of that local before the call copies a
                    local (`local.get z ; local.set x`), and the copy now reads a third local.
                    The release rule matches by the local's name, so it is not expected to see
                    this; counted apart, in no total of the other kinds (when the third local
                    holds the same value at the call, the mutant is a `rel-same-value` control).
  inc-record-dropped  an `inc-dropped` mutant made AGAIN IN ANOTHER FORM: the same call becomes
                    `drop`, and the named acquire(s) the record's certificates gave that call are
                    taken out of the RECORD too (the module is judged with that record). Every
                    other kind above breaks an instruction and KEEPS the record: a code that
                    disagrees with its record. This one is the code and the record agreeing on
                    the defect -- what a compiler that forgot the share would emit. Made only of
                    the `inc-dropped` mutants whose call the unchanged frame's certificates gave a
                    named acquire (of the others there is nothing of the record to drop), each
                    paired with that mutant; counted apart, in no total of the other kinds. A
                    frame left with no named acquire is NOT ASKED by the acquire rule at all.

MUTANT_KINDS (a comma-separated list; default: every kind) makes only those kinds. The sites of
`inc-dropped` are then the sites a run of every kind makes with the same seed (it is the first
kind shuffled and draws nothing else); the sites of the kinds after it are not.

  mutants.py make <module.wasm> <anchors> <work dir> <label> <per kind> <seed>
      writes <work>/<label>.m<n>.wasm, <work>/sites.tsv (mutant, kind, position, instruction,
      what was changed), cuts the changed frame of each mutant and of the unchanged module
      (<work>/acq/*.cut, <work>/rel/*.cut), and writes the statements (<work>/acqgoals,
      <work>/relgoals) with acquire_goals.py and release_goals.py.
  mutants.py verdict <work dir> [--timeout-code N]
      reads the kernel's answers (<goal>.rc beside each statement) and prints one line a
      mutant (`MUTANT <name> <kind> <outcome> ...`) and the totals by kind.

Outcomes, per mutant:
  refused, kernel         a rule's statement about the changed frame was put to the kernel and
                          not accepted; or the kernel's own count of rc_inc calls is below the
                          record's named acquires; or the kernel tried every window of the
                          release rule itself and found that no certificates exist
                          (GuardReleaseNone.v's `release_refused`)
  refused, not proposed   the proposer could give no certificate for the changed frame, and the
                          kernel gave no answer of its own (a gate that wants every recorded
                          frame accepted refuses it; nobody showed that no certificate exists)
  accepted                every rule still accepts the changed frame: the defect is not seen
  not in a rule's reach   the unchanged frame was not accepted by that rule to begin with, or
                          the frame has no event the rule is about
  out of time

Beside the outcome, each line says what the cutter's certificates gave the CHANGED CALL before
and after (`was ... now ...`): for a release call, the certificate of that call (an event that
names a holder, an event that names nothing, a moved credit, none); for an rc_inc call,
whether a named acquire of the record was given that call. `sum` totals these for the mutants
a rule accepted, for the false alarms and for those out of time: what the rules do not see,
said in the rules' own terms. The certificates are the cutter's proposal (the kernel accepted
the frame they are of); the description is this script's reading of them.

The last field of a line: where a rule accepted the unchanged frame and the kernel found no
certificate for the changed one, whether the rule that reads the function's tree alone
(GuardAcquireTree.v, GuardReleaseTreeNone.v; the goal writers' `TA_`/`TD_` and `TN_`
statements) gave the same two answers (`<rule>: unchanged same, changed same`), else `-`.
"""
import collections
import os
import random
import re
import shutil
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import wasm_read as W
import cut_paths as CP
import cut_acquires as CA
import cut_releases as CR
import diff_windows as DW

I32 = 0x7F
RECORD = "inc-record-dropped"
KINDS = ("inc-dropped", "inc-other-local", "rel-other-local", "rel-dropped", "inc-same-value", "rel-same-value",
         "rel-other-value", RECORD)
HARM = ("inc-dropped", "inc-other-local", "rel-other-local")
SAME = ("inc-same-value", "rel-same-value")
# Kept out of HARM, and so out of the headline: the release rule matches a call to an event by the
# NAME of the local the call is handed, and this mutant leaves the name as it was.
VALUE = "rel-other-value"


def handed_term(ins, j, alloc, arity):
    """What the call at instruction j is handed, as the cutter's run over the longest window
    before it leaves it (None when there is no such window)."""
    sh = CP.Shape(ins)
    best = CA.start_of(CP.units(ins, sh, j, alloc, 200, arity))
    if best is None:
        return None
    run = CP.Run(ins, sh, best, j, alloc, arity=arity)
    return run.stk[-1] if run.stk else None


def frames_of(anchors):
    inc, alloc, frames = CA.read_anchors(anchors)
    rel = []
    for line in open(anchors, encoding="utf-8"):
        t = line.rstrip("\n").split(" ", 1)
        if t[0] == "rcfns" and len(t) > 1:
            rel = [int(x) for x in t[1].split()[1:] if x.isdigit()]
    return inc, rel, frames


def sites(m, anchors):
    """Every place a mutant can be made: (kind, position, instruction index, new local or None)."""
    inc, rel, frames = frames_of(anchors)
    out = []
    for pos in sorted(frames):
        if pos >= len(m.bodies):
            continue
        try:
            ins = W.instructions(m, pos)
        except W.Unread:
            continue
        live = CR.liveness(ins)
        types = None
        used = sorted({x.imm for x in ins if x.op in (0x20, 0x21, 0x22)})
        for j, x in enumerate(ins):
            if x.op != 0x10 or not live[j]:
                continue
            what = "inc" if x.imm == inc else "rel" if x.imm in rel else None
            if what is None:
                continue
            out.append((f"{what}-dropped", pos, j, None))
            p = ins[j - 1] if j else None
            if p is not None and p.op == 0x20 and p.end - p.at == 2:
                if types is None:
                    types = DW.local_types(m, pos)
                others = [y for y in used if y != p.imm and y < 128 and y < len(types) and types[y] == I32]
                if others:
                    out.append((f"{what}-other-local", pos, j, others))
                if what == "rel":
                    # the nearest assignment of the handed local before the call, when what it
                    # assigns is a copy of another local: that `local.get` reads a third local
                    for i in range(j - 2, 0, -1):
                        s = ins[i]
                        if s.op in (0x21, 0x22) and s.imm == p.imm:
                            g = ins[i - 1]
                            if g.op == 0x20 and g.end - g.at == 2 and g.imm != p.imm:
                                third = [y for y in used if y not in (g.imm, p.imm) and y < 128
                                         and y < len(types) and types[y] == I32]
                                if third:
                                    out.append((VALUE, pos, j, third, i - 1))
                            break
    return out


def record_without(anchors, pos, drop, path):
    """Write to `path` the record `anchors` with the named acquires numbered `drop` (their places
    among the frame's named acquires, in the record's order: the order of the cutter's
    certificates) taken out of the frame at `pos`; every other line, every other frame and every
    other event as they were. Returns how many named acquires the frame is left with."""
    left, lines = 0, []
    for line in open(anchors, encoding="utf-8"):
        t = line.rstrip("\n").split(" ", 1)
        if t[0] == "rc" and len(t) > 1:
            parts = []
            for part in t[1].split(";"):
                head = part.split("|", 1)[0].strip()
                if "|" in part and head.isdigit() and int(head) == pos:
                    kept, k = [], 0
                    for tok in part.split("|", 1)[1].split():
                        # as cut_acquires.py's `acquires_in` reads a named acquire
                        if not tok.startswith(("(", "|")) and tok != ")" and tok[0] == "a" and len(tok) > 1 \
                                and tok[1:].split("@")[0].isdigit():
                            k += 1
                            if k - 1 in drop:
                                continue
                            left += 1
                        kept.append(tok)
                    part = part.split("|", 1)[0] + "|" + " ".join(kept) + " "
                parts.append(part)
            line = "rc " + ";".join(parts) + "\n"
        lines.append(line)
    with open(path, "w", encoding="utf-8") as f:
        f.write("".join(lines))
    return left


def run(args):
    return subprocess.run([sys.executable, "-I"] + args, capture_output=True, text=True)


def cut(tool, wasm, anchors, word, positions, path):
    """The cutter's lines for the frames at `positions` (and its SECTIONS line)."""
    r = run([f"{HERE}/{tool}", wasm, anchors])
    keep = []
    for line in r.stdout.splitlines():
        t = line.split()
        if t and (t[0] == "SECTIONS" or (t[0] == word and int(t[1]) in positions)):
            keep.append(line)
    with open(path, "w", encoding="utf-8") as f:
        f.write("\n".join(keep) + ("\n" if keep else ""))
    return r.returncode == 0 and any(k.startswith(word) for k in keep)


def nth_call(ins, j, inc, rel):
    """Which call instruction j is, as the cutters number them: `inc:<n>` among the body's calls
    of the rc_inc routine (cut_acquires.py), `rel:<n>` among its live calls of a release routine
    (cut_releases.py), or `-`."""
    x = ins[j]
    if x.op == 0x10 and x.imm == inc:
        return "inc:%d" % [k for k, y in enumerate(ins) if y.op == 0x10 and y.imm == inc].index(j)
    if x.op in (0x10, 0x12) and x.imm in rel:
        live = CR.liveness(ins)
        calls = [k for k, y in enumerate(ins) if y.op in (0x10, 0x12) and y.imm in rel and live[k]]
        if j in calls:
            return "rel:%d" % calls.index(j)
    return "-"


def frame_certs(path, word, pos):
    """The certificates the cutter printed for the frame at `pos` (None: no such line)."""
    if not os.path.exists(path):
        return None
    for line in open(path, encoding="utf-8"):
        t = line.split()
        if t and t[0] == word and t[1] == pos:
            return line.split("|")[3 if word == "RELEASE" else 2].split()
    return None


def rel_kind(c):
    if c is None:
        return "no frame"
    if c == "?":
        return "no certificate"
    if c.startswith("F"):
        return "an event that names nothing"
    if c.startswith("M"):
        return "a moved credit"
    h = c.split(":")[1][:1] if ":" in c else "?"
    return {"L": "named, what a local holds", "W": "named, a word of a local's block",
            "G": "named, what a global holds"}.get(h, "named")


def acq_call(c):
    """The rc_inc call an acquire's certificate ends in (None for `?`)."""
    if c == "?":
        return None
    t = c.split(":")
    return t[5] if c.startswith("R") else t[-1]


def changed(work, name, label, pos, nth, kind):
    """What the certificates gave the changed call, before and after. A call made a `drop` is
    gone from the mutant's calls (the ones after it are numbered anew): then only what it was."""
    what, _, n = nth.partition(":")
    gone = kind.endswith("-dropped")
    if what == "rel":
        was = frame_certs(f"{work}/rel/{label}.base.cut", "RELEASE", pos)
        now = frame_certs(f"{work}/rel/{name}.cut", "RELEASE", pos)
        k = int(n)
        if gone:
            return f"was {rel_kind(was[k] if was is not None and k < len(was) else None)} now gone"
        a = was[k] if was is not None and k < len(was) else None
        b = now[k] if now is not None and k < len(now) else None
        same = ""
        if a is not None and b is not None and a[:1] == "N" and b[:1] == "N":
            same = ", the same event" if a.split(":")[0] == b.split(":")[0] else ", another event"
        return f"was {rel_kind(a)} now {rel_kind(b)}{same}"
    if what == "inc":
        was = frame_certs(f"{work}/acq/{label}.base.cut", "FRAME", pos)
        now = frame_certs(f"{work}/acq/{name}.cut", "FRAME", pos)
        if was is None:
            return "was no frame"
        mine = [i for i, c in enumerate(was) if acq_call(c) == n]
        if not mine:
            return "was no named acquire's call"
        if now is None:
            return "was a named acquire's call now no frame"
        after = [acq_call(now[i]) if i < len(now) else None for i in mine]
        if any(c is None for c in after):
            return "was a named acquire's call now that acquire has no call"
        if gone:
            return "was a named acquire's call now that acquire is given another call"
        return "was a named acquire's call now that acquire is given " + (
            "the call at the same place" if all(c == n for c in after) else "another call")
    return "-"


def make(wasm, anchors, work, label, per, seed):
    rng = random.Random(seed)
    m = W.Module(wasm)
    inc, alloc, _ = CA.read_anchors(anchors)
    _, rel, _ = frames_of(anchors)
    alloc = CP.NONE if alloc is None else alloc

    def arity(idx):
        ps, rs = m.types[m.ftype[idx]]
        return len(ps), len(rs)

    for d in ("acq", "rel", "acqgoals", "relgoals"):
        os.makedirs(f"{work}/{d}", exist_ok=True)
    by_kind = collections.defaultdict(list)
    for s in sites(m, anchors):
        by_kind[s[0]].append(s)
    want = [k for k in os.environ.get("MUTANT_KINDS", "").split(",") if k] or list(KINDS)
    unknown = [k for k in want if k not in KINDS]
    if unknown:
        sys.exit(f"MUTANT_KINDS names no kind: {unknown}")
    if RECORD in want and "inc-dropped" not in want:
        want.append("inc-dropped")          # the other form of the same mutants: made of them
    rows, positions = [], set()
    for kind in KINDS:
        cand = by_kind[kind]
        rng.shuffle(cand)
        if kind not in want:
            continue
        for site in cand[:per]:
            kind_, pos, j, others = site[:4]
            src = site[4] if len(site) > 4 else None
            ins = W.instructions(m, pos)
            b = bytearray(m.bytes)
            x = ins[j]
            if others is None:
                b[x.at] = 0x1A
                for k in range(x.at + 1, x.end):
                    b[k] = 0x01
                text = f"call {x.imm} at instruction {j} becomes drop"
            elif src is not None:
                y = rng.choice(others)
                p = ins[src]
                b[p.at + 1] = y
                text = (f"local.get {p.imm} at instruction {src}, assigned to local {ins[j - 1].imm} that call {x.imm} "
                        f"at instruction {j} is handed, becomes local.get {y}")
            else:
                y = rng.choice(others)
                p = ins[j - 1]
                b[p.at + 1] = y
                text = f"local.get {p.imm} before call {x.imm} at instruction {j} becomes local.get {y}"
            name = f"{label}.m{len(rows)}"
            with open(f"{work}/{name}.wasm", "wb") as f:
                f.write(bytes(b))
            made = kind
            if others is not None:
                # the other local may hold the very same value there: then nothing was broken,
                # and the mutant is a CONTROL (a change with no harm that a rule must accept)
                was = handed_term(ins, j, alloc, arity)
                now = handed_term(W.instructions(W.Module(f"{work}/{name}.wasm"), pos), j, alloc, arity)
                if was is not None and was == now:
                    made = kind.split("-")[0] + "-same-value"
                    text += " (which holds the same value there)"
            rows.append((name, made, str(pos), str(j), text, nth_call(ins, j, inc, rel)))
            positions.add(pos)
    if not rows:
        open(f"{work}/sites.tsv", "w").close()
        print(f"{label}: no place for a mutant")
        return
    acq, rel = [], []
    if cut("cut_acquires.py", wasm, anchors, "FRAME", positions, f"{work}/acq/{label}.base.cut"):
        acq.append(f"{label}.base={work}/acq/{label}.base.cut")
    if cut("cut_releases.py", wasm, anchors, "RELEASE", positions, f"{work}/rel/{label}.base.cut"):
        rel.append(f"{label}.base={work}/rel/{label}.base.cut")
    # THE OTHER FORM of each `inc-dropped` mutant whose call the unchanged frame's certificates
    # gave a named acquire: the same bytes, and a record without that acquire.
    record = {}
    if RECORD in want:
        _, _, frames = CA.read_anchors(anchors)
        for name, kind, pos, j, text, nth in list(rows):
            if kind != "inc-dropped":
                continue
            was = frame_certs(f"{work}/acq/{label}.base.cut", "FRAME", pos)
            n = nth.partition(":")[2]
            mine = [i for i, c in enumerate(was or []) if acq_call(c) == n]
            if not mine:
                continue
            names = CA.acquires(frames[int(pos)])
            twin = f"{label}.m{len(rows)}"
            left = record_without(anchors, int(pos), set(mine), f"{work}/{twin}.anchors")
            if len(names) - left != len(mine) or len(was) != len(names):
                sys.exit(f"{label}: the record of frame {pos} was not rewritten as meant "
                         f"({len(names)} named acquire(s), {len(was)} certificate(s), {len(mine)} to drop, {left} left)")
            shutil.copyfile(f"{work}/{name}.wasm", f"{work}/{twin}.wasm")
            record[twin] = f"{work}/{twin}.anchors"
            rows.append((twin, RECORD, pos, j,
                         text + ", and the record's named acquire(s) " + " ".join(f"a{names[i]}" for i in mine)
                         + " given that call are dropped from the record with it", nth,
                         f"{len(names)}>{left}", name))
    for row in rows:
        name, pos = row[0], row[2]
        mine = record.get(name, anchors)
        if cut("cut_acquires.py", f"{work}/{name}.wasm", mine, "FRAME", {int(pos)}, f"{work}/acq/{name}.cut"):
            acq.append(f"{name}={work}/acq/{name}.cut")
        if cut("cut_releases.py", f"{work}/{name}.wasm", mine, "RELEASE", {int(pos)}, f"{work}/rel/{name}.cut"):
            rel.append(f"{name}={work}/rel/{name}.cut")
    with open(f"{work}/sites.tsv", "w", encoding="utf-8") as f:
        for r in rows:
            f.write("\t".join(r) + "\n")
    for tool, gdir, args in (("acquire_goals.py", "acqgoals", acq), ("release_goals.py", "relgoals", rel)):
        if not args:
            open(f"{work}/{gdir}/index.tsv", "w").close()
            continue
        r = run([f"{HERE}/{tool}", f"{work}/{gdir}"] + args)
        if r.returncode != 0:
            sys.exit(f"{label}: {tool} failed: {r.stderr[-300:] or r.stdout[-300:]}")
    print(f"{label}: {len(rows)} mutant(s): " + ", ".join(f"{k} {sum(1 for r in rows if r[1] == k)}" for k in KINDS))


def answers(work, gdir, timeout_code):
    """(label, position) -> the rule's answer for that frame."""
    out, rc = {}, {}

    def code(goal):
        if goal not in rc:
            p = f"{work}/{gdir}/{goal}.rc"
            rc[goal] = open(p, encoding="utf-8").read().split()[0] if os.path.exists(p) else "?"
        return rc[goal]

    path = f"{work}/{gdir}/index.tsv"
    if not os.path.exists(path):
        return out
    for line in open(path, encoding="utf-8"):
        c = line.rstrip("\n").split("\t")
        goal, label, pos = c[0], c[1], c[2]
        if goal == "-":
            v = "not proposed"
        else:
            k = code(goal)
            if k in (timeout_code, "97", "98", "?"):
                v = "out of time"
            elif goal.startswith("S_"):
                v = "too few calls" if k == "0" else "not proposed"
            elif goal.startswith("N_"):
                # the release rule's refusal: the kernel tried every window itself and found
                # that no certificates exist (GuardReleaseNone.v); not confirmed, nobody's verdict
                v = "no certificate" if k == "0" else "not proposed"
            elif k != "0":
                v = "refused"
            else:
                v = "accepted"
        out[(label, pos)] = v
    return out


def tree_answers(work, gdir, timeout_code):
    """(label, position) -> whether the rule that reads the function's tree alone
    (GuardReleaseTreeNone.v) gave the same answer for that frame: `same`, `not the same`,
    `out of time`, or `-` when the question was not put (no `T<goal>.rc`)."""
    out = {}
    path = f"{work}/{gdir}/index.tsv"
    if not os.path.exists(path):
        return out
    for line in open(path, encoding="utf-8"):
        c = line.rstrip("\n").split("\t")
        goal, label, pos = c[0], c[1], c[2]
        p = f"{work}/{gdir}/T{goal}.rc"
        if goal == "-" or not os.path.exists(p):
            out[(label, pos)] = "-"
            continue
        k = open(p, encoding="utf-8").read().split()[0]
        out[(label, pos)] = "same" if k == "0" else "out of time" if k in (timeout_code, "97", "98") else "not the same"
    return out


def verdict(work, timeout_code):
    acq = answers(work, "acqgoals", timeout_code)
    rel = answers(work, "relgoals", timeout_code)
    tree = tree_answers(work, "relgoals", timeout_code)
    atree = tree_answers(work, "acqgoals", timeout_code)
    totals = collections.defaultdict(collections.Counter)
    path = f"{work}/sites.tsv"
    if not os.path.exists(path):
        return
    for line in open(path, encoding="utf-8"):
        name, kind, pos, j, text, *more = line.rstrip("\n").split("\t")
        label = name.rsplit(".m", 1)[0]
        detail = changed(work, name, label, pos, more[0], kind) if more else "-"
        left = None
        if kind == RECORD and len(more) > 2:
            before, left = (int(x) for x in more[1].split(">"))
            detail = (f"the frame's named acquires {before} -> {left}: the acquire rule is "
                      + ("NOT ASKED of this frame any more" if left == 0 else "asked of the acquires left")
                      + f"; the record-kept form: {more[2]}")
        said = []
        for rule, ans in (("acquire", acq), ("release", rel)):
            base = ans.get((f"{label}.base", pos))
            now = ans.get((name, pos))
            if base != "accepted":
                continue                    # the rule did not accept this frame to begin with
            if rule == "acquire" and left == 0 and now is None:
                # the record names no acquire in this frame now: the rule has no statement about
                # it, and a gate that wants every frame WITH a named acquire accepted passes it
                said.append((rule, "not asked"))
                continue
            said.append((rule, now or "no frame"))
        if not said:
            out = "not in a rule's reach"
        elif any(v == "out of time" for _, v in said):
            out = "out of time"
        elif any(v in ("refused", "too few calls", "no certificate") for _, v in said):
            out = "refused, kernel"
        elif any(v in ("not proposed", "no frame") for _, v in said):
            out = "refused, not proposed"
        else:
            out = "accepted"
        totals[kind][out] += 1
        # The release rule's two answers about this mutant (the unchanged frame accepted, the
        # changed one with no certificate), put to the rule that reads the tree alone.
        on_tree = []
        for rule, ans, tr in (("acquire", acq, atree), ("release", rel, tree)):
            if ans.get((f"{label}.base", pos)) == "accepted" and ans.get((name, pos)) == "no certificate":
                on_tree.append(f"{rule}: unchanged {tr.get((f'{label}.base', pos), '-')}, "
                               f"changed {tr.get((name, pos), '-')}")
        print(f"MUTANT {name} {kind} | {out} | " + ", ".join(f"{r}: {v}" for r, v in said)
              + f" | position {pos}: {text} | {detail} | {'; '.join(on_tree) or '-'}")
    for kind in KINDS:
        c = totals[kind]
        n = sum(c.values())
        if n:
            print(f"TOTAL {kind}: {n} mutant(s): " + ", ".join(f"{k} {v}" for k, v in sorted(c.items())))


def total(path):
    """The totals over every program's `MUTANT` lines, and the first mutants a rule accepted."""
    t = collections.defaultdict(collections.Counter)
    why = collections.defaultdict(collections.Counter)
    how = collections.defaultdict(collections.Counter)
    kept = collections.defaultdict(list)
    on_tree = collections.defaultdict(collections.Counter)
    outs_of, twins = {}, []
    for line in open(path, encoding="utf-8"):
        if not line.startswith("MUTANT "):
            continue
        head, out, said, text, *more = [x.strip() for x in line.split("|", 5)]
        kind = head.split()[2]
        outs_of[head.split()[1]] = out
        if kind == RECORD:
            sib = re.search(r"the record-kept form: (\S+)", more[0] if more else "")
            twins.append((sib.group(1) if sib else "?", out, "acquire: not asked" in said))
        t[kind][out] += 1
        why[kind][said] += 1
        # (a pair's line names its other form: not part of what is counted here)
        how[(kind, out)][(more[0] if more else "-").split("; the record-kept form: ")[0]] += 1
        if len(more) > 1 and more[1] != "-":
            for part in more[1].split("; "):
                rule, _, what = part.partition(": ")
                on_tree[(kind, rule)][what] += 1
        if out == "accepted" and len(kept[kind]) < 5:
            kept[kind].append(f"{head.split()[1]}: {text}")
    order = ("refused, kernel", "refused, not proposed", "accepted", "not in a rule's reach", "out of time")
    print("== mutants, by kind (each judged alone, with no healthy twin: the changed frame against the rules)")
    print(f"   {'kind':<18} {'made':>6} {'in reach':>9} {'refused':>8} {'  by the kernel':>15} {'  not proposed':>15} {'accepted':>9} {'out of time':>12}")
    for kind in KINDS:
        c = t[kind]
        n = sum(c.values())
        if not n:
            continue
        reach = n - c["not in a rule's reach"]
        ref = c["refused, kernel"] + c["refused, not proposed"]
        pct = f"{100.0 * ref / reach:.1f}%" if reach else "-"
        print(f"   {kind:<18} {n:>6} {reach:>9} {ref:>8} {c['refused, kernel']:>15} {c['refused, not proposed']:>15} "
              f"{c['accepted']:>9} {c['out of time']:>12}   refused of those in reach: {pct}")
    for kind in KINDS:
        for said, n in why[kind].most_common(6):
            print(f"   {kind}: {n} with [{said}]")
    for kind in KINDS:
        for k in kept[kind]:
            print(f"   ACCEPTED {kind} {k}")
    # What the certificates gave the changed call, before and after: for the harmful mutants a
    # rule accepted or did not answer in time, and for the control's false alarms.
    print("== what the certificates gave the changed call (the cutter's proposal, read by this script)")
    for kind in KINDS:
        outs = ("accepted", "out of time") if kind in HARM else (
            "refused, kernel", "refused, not proposed") if kind in SAME else (
            "accepted", "refused, kernel", "refused, not proposed", "out of time") if kind in (VALUE, RECORD) else ()
        for out in outs:
            c = how[(kind, out)]
            if c:
                print(f"   {kind}, {out}: {sum(c.values())}: " + "; ".join(f"{n} {d}" for d, n in c.most_common()))
    # The kernel's refusals (the unchanged frame accepted, the changed one with no certificate),
    # put to the rules that read the function's tree alone (GuardAcquireTree.v,
    # GuardReleaseTreeNone.v): the unchanged frame accepted there with the same certificates,
    # and the changed frame with no certificates there either.
    if any(on_tree.values()):
        print("== the kernel's refusals, asked of the function's tree alone "
              "(unchanged frame accepted / changed frame with no certificate)")
        for kind in KINDS:
            for rule in ("acquire", "release"):
                c = on_tree[(kind, rule)]
                if c:
                    both = c["unchanged same, changed same"]
                    print(f"   {kind}, {rule} rule: {sum(c.values())} asked: {both} with both answers the same on the tree; "
                          + "; ".join(f"{n} {d}" for d, n in c.most_common() if d != "unchanged same, changed same"))
    harm = HARM
    reach = sum(sum(t[k].values()) - t[k]["not in a rule's reach"] for k in harm)
    ref = sum(t[k]["refused, kernel"] + t[k]["refused, not proposed"] for k in harm)
    ker = sum(t[k]["refused, kernel"] for k in harm)
    print(f"VERDICT mutants: of {reach} mutant(s) that break a share or a release in a frame the rules accept unchanged, "
          f"{ref} refused ({ker} by a kernel answer, {ref - ker} with no certificate proposed), "
          f"{sum(t[k]['accepted'] for k in harm)} accepted, {sum(t[k]['out of time'] for k in harm)} out of time; "
          f"rel-dropped (a leak, not claimed): {t['rel-dropped']['accepted']} of {sum(t['rel-dropped'].values())} accepted")
    sreach = sum(sum(t[k].values()) - t[k]["not in a rule's reach"] for k in SAME)
    sref = sum(t[k]["refused, kernel"] + t[k]["refused, not proposed"] for k in SAME)
    print(f"VERDICT control: of {sreach} change(s) that hand the call another local holding the same value (no harm done), "
          f"{sum(t[k]['accepted'] for k in SAME)} accepted, {sref} refused (a refusal here is a false alarm)")
    v = t[VALUE]
    if sum(v.values()):
        vreach = sum(v.values()) - v["not in a rule's reach"]
        print(f"VERDICT value: of {vreach} mutant(s) that leave the release call's local as it was and change the VALUE "
              f"put in it (the local is assigned a third local's value; in a frame the rules accept unchanged), "
              f"{v['refused, kernel'] + v['refused, not proposed']} refused, {v['accepted']} accepted, "
              f"{v['out of time']} out of time. The release rule matches a call to an event by the local's NAME: "
              "an acceptance here is the rule's stated limit, and this count is in no total above")
    two_forms(t, outs_of, twins)


def refused(out):
    return out in ("refused, kernel", "refused, not proposed")


def two_forms(t, outs_of, twins):
    """The `inc-dropped` mutants and their other form, pair by pair."""
    if not twins:
        return
    pairs = collections.Counter()
    silent = collections.Counter()
    for sib, out, not_asked in twins:
        kept = outs_of.get(sib, "its record-kept form is in no line")
        pairs[(kept, out)] += 1
        if not_asked:
            silent[(kept, out)] += 1
    made = sum(t["inc-dropped"].values())
    print("== THE SAME MUTANTS IN TWO FORMS (a share not taken: the call of the rc_inc routine made a `drop`): the "
          "record KEPT (`inc-dropped`: the code disagrees with its record) and the record's acquire DROPPED WITH THE "
          "CALL (`inc-record-dropped`: the code and the record agree on the defect), pair by pair")
    print(f"   `inc-dropped` mutants {made}; pairs {len(twins)} (the mutants whose call the unchanged frame's certificates "
          f"gave a named acquire); with no pair {made - len(twins)} (the record's certificates gave the call to no "
          f"named acquire, or the frame has none: there is nothing of the record to drop, and the two forms are one)")
    for (kept, out), n in sorted(pairs.items(), key=lambda kv: -kv[1]):
        print(f"   record kept: {kept} / record dropped: {out}: {n}"
              + (f" (in {silent[(kept, out)]} of them the frame is left with no named acquire and the acquire rule is "
                 f"NOT ASKED of it)" if silent[(kept, out)] else ""))
    reach = {ko: n for ko, n in pairs.items() if "not in a rule's reach" not in ko}
    n_reach = sum(reach.values())
    kept_ref = sum(n for (k, _o), n in reach.items() if refused(k))
    drop_ref = sum(n for (_k, o), n in reach.items() if refused(o))
    drop_acc = sum(n for (_k, o), n in reach.items() if o == "accepted")
    n_silent = sum(silent[ko] for ko in reach)
    timed = sum(n for ko, n in reach.items() if "out of time" in ko)
    pct = (lambda a: f"{100.0 * a / n_reach:.1f}%") if n_reach else (lambda a: "-")
    print(f"VERDICT two forms: of {n_reach} pair(s) in a frame the rules accept unchanged, THE RECORD KEPT: {kept_ref} "
          f"refused ({pct(kept_ref)}); THE RECORD'S ACQUIRE DROPPED WITH THE CALL: {drop_ref} refused ({pct(drop_ref)}), "
          f"{drop_acc} accepted ({pct(drop_acc)}) -- in {n_silent} of the {n_reach} the frame is left with no named "
          f"acquire and the acquire rule is not asked of it; pairs with a form out of time {timed}. Each mutant is "
          f"judged alone, with no healthy twin. In no total of the other kinds")


if __name__ == "__main__":
    if sys.argv[1] == "sum":
        total(sys.argv[2])
    elif sys.argv[1] == "make":
        make(sys.argv[2], sys.argv[3], sys.argv[4], sys.argv[5], int(sys.argv[6]), int(sys.argv[7]))
    elif sys.argv[1] == "verdict":
        tc = sys.argv[sys.argv.index("--timeout-code") + 1] if "--timeout-code" in sys.argv else "124"
        verdict(sys.argv[2], tc)
    else:
        sys.exit(__doc__)
