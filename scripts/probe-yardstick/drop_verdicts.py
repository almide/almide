#!/usr/bin/env python3
"""What the kernel answered to drop_goals.py's statements.

  drop_verdicts.py <dir>

Reads <dir>/index.tsv (DR_<number>, label, function index, loads and stores in it, position), and per
module <dir>/DR_<number>.rc (the compiler's exit code) and <dir>/DR_<number>.log (what it
printed). A module counts when its file compiled to the end (exit code 0): then `dec_ok`,
`free_ok` and `v_ok` were accepted, and the printed list `[(index, true|false); ...]` is the one
`v_ok` checked. Writes <dir>/bodies.tsv, one row per function answered `true`:

  DR_<number>  <label>  <function index>  <loads and stores in it>  <its position among the defined functions>

The rows read are counted against the functions asked about: a pair this does not read is
named, not lost.

Also reads the list the file prints under the number 2001 (proofs/StructuralDropLayout.v,
`layouts_all`): per function its layout as numbers and 1 (a layout, every routine it hands a
word to of the right type by the module's sections), 2 (a layout, a callee of another type) or
0 (none). Writes <dir>/bodies-layout.tsv, the rows of bodies.tsv for the functions answered 1:
of those `release_unique_layout` says what the last reference does, call by call. And, with the
one-byte changes, the list under 2002: the layout of each changed body.

And the list under 2003 (`recorded_all`): per function, its layout against the emitter's own
record of what that routine hands on (<dir>/records.tsv, the anchor files' `droplayouts` lines):
1 the same and every routine in it of the type it must have, 4 the same and a routine of another
type, 2 another, 3 no record, 0 no layout. Writes <dir>/bodies-recorded.tsv, the rows of
bodies.tsv for the functions with a layout, callees of the right type AND the record's layout.
Under 2004, the same for the bodies with one byte changed.
"""
import collections
import glob
import os
import re
import sys

PAIR = re.compile(r"\((\d+),(true|false)\)")
LROW = re.compile(r"\((\d+),(\d),\[([\d;]*)\]\)")
RROW = re.compile(r"\((\d+),(\d)\)")


def codes(text, number):
    """{function: code} of the list of pairs printed under `number`."""
    got = re.search(r"=\(%d,\[(.*?)\]\):" % number, text)
    return {int(f): c for f, c in RROW.findall(got.group(1))} if got else {}


def layouts(text, number):
    """{function: (code, layout as a tuple of numbers)} of the list printed under `number`."""
    got = re.search(r"=\(%d,\[(.*?)\]\):" % number, text)
    if not got:
        return {}
    return {int(f): (c, tuple(int(x) for x in nums.split(";") if x)) for f, c, nums in LROW.findall(got.group(1))}


def shape(nums):
    """A layout's kind, the offsets and routines left out: `field field`, `case(2)`, `elements(4 apart, 1)`."""
    out, i = [], 0
    while i < len(nums):
        k = nums[i]
        if k == 1:
            out.append("field"); i += 3
        elif k == 2 and i + 3 < len(nums):
            out.append(f"case({nums[i + 3]})"); i += 4 + 2 * nums[i + 3]
        elif k == 3 and i + 2 < len(nums):
            out.append(f"elements({nums[i + 1]} apart, {nums[i + 2]})"); i += 3 + 2 * nums[i + 2]
        elif k == 4:
            out.append("side"); i += 3
        else:
            out.append("?"); break
    return " ".join(out) if out else "(nothing handed on)"
OUT_OF_TIME = {"124", "137", "142"}


def main():
    d = sys.argv[1]
    asked = collections.defaultdict(dict)       # goal -> function index -> accesses
    label_of, position = {}, {}
    changed = collections.defaultdict(dict)     # goal -> number asked under -> kind of change
    ctl = collections.Counter()
    for line in open(f"{d}/index.tsv", encoding="utf-8"):
        t = line.rstrip("\n").split("\t")
        if len(t) >= 4:
            label_of[t[0]] = t[1]
            if len(t) > 5 and t[5] != "-":
                changed[t[0]][int(t[2])] = t[5]      # a body with one byte changed: a control
                continue
            asked[t[0]][int(t[2])] = int(t[3])
            if len(t) > 4:
                position[(t[0], int(t[2]))] = t[4]
    tot = collections.Counter()
    unread, bad = [], []
    lay = collections.Counter()                 # of the family's bodies: by the layout's answer
    shapes = collections.Counter()
    no_layout = []
    moved = collections.Counter()               # (kind of change, same|another|none) of a changed body's layout
    recd = collections.Counter()                # of the bodies with a layout: against the emitter's record
    against = collections.Counter()             # (kind of change, code) of a changed body against the record
    recorded = collections.defaultdict(dict)    # goal -> {function the record names: the record's numbers}
    apart = collections.defaultdict(list)       # "2" | "3" | "named" -> the first few, to read
    try:
        for line in open(f"{d}/records.tsv", encoding="utf-8"):
            t = line.rstrip("\n").split("\t")
            if len(t) == 3 and t[1].isdigit():
                recorded[t[0]][int(t[1])] = t[2]
    except OSError:
        pass
    named = agreed = 0
    with open(f"{d}/bodies.tsv", "w", encoding="utf-8") as out, \
         open(f"{d}/bodies-layout.tsv", "w", encoding="utf-8") as lout, \
         open(f"{d}/bodies-recorded.tsv", "w", encoding="utf-8") as rout:
        for p in sorted(glob.glob(f"{d}/DR_*.v")):
            goal = os.path.basename(p)[:-2]
            try:
                rc = open(f"{d}/{goal}.rc", encoding="utf-8").read().split()[0]
            except (OSError, IndexError):
                rc = "98"
            tot["functions asked"] += len(asked[goal])
            tot["accesses asked"] += sum(asked[goal].values())
            if rc != "0":
                tot["out of time" if rc in OUT_OF_TIME else "no answer" if rc in ("97", "98") else "not accepted"] += 1
                bad.append((goal, rc))
                continue
            tot["accepted"] += 1
            try:
                text = "".join(open(f"{d}/{goal}.log", encoding="utf-8", errors="replace").read().split())
            except OSError:
                text = ""
            seen = set()
            pairs = [(int(i), v) for i, v in PAIR.findall(text)]
            truly = {i for i, v in pairs if v == "true" and i in asked[goal]}
            lv, wl = layouts(text, 2001), layouts(text, 2002)
            rv, wr = codes(text, 2003), codes(text, 2004)
            named += len(recorded[goal])
            for i in sorted(recorded[goal]):
                if i in truly and lv.get(i, ("?", ()))[0] == "1" and rv.get(i) == "1":
                    agreed += 1
                elif len(apart["named"]) < 12:
                    why = ("not asked about" if i not in asked[goal] else "not a body of the family" if i not in truly
                           else f"layout code {lv.get(i, ('?', ()))[0]}, against the record {rv.get(i, '?')}")
                    apart["named"].append(f"{label_of[goal]} fn {i} [{recorded[goal][i]}]: {why}")
            for i, c in wr.items():
                base = i % 1000000
                if i in changed[goal] and base in truly and rv.get(base) == "1":
                    against[(changed[goal][i], c)] += 1
            for i in sorted(truly):
                code, nums = lv.get(i, ("?", ()))
                lay[code] += 1
                lay[(code, "accesses")] += asked[goal][i]
                if code == "1":
                    shapes[shape(nums)] += 1
                    lout.write(f"{goal}\t{label_of[goal]}\t{i}\t{asked[goal][i]}\t{position.get((goal, i), '-')}\n")
                    rc_ = rv.get(i, "?")
                    recd[rc_] += 1
                    recd[(rc_, "accesses")] += asked[goal][i]
                    if rc_ in ("2", "3") and len(apart[rc_]) < 12:
                        apart[rc_].append(f"{label_of[goal]}/{position.get((goal, i), '-')} fn {i}: the body reads "
                                          f"[{','.join(str(x) for x in nums) or '-'}], the record "
                                          f"[{recorded[goal].get(i, 'none')}]")
                    if rc_ == "1":
                        rout.write(f"{goal}\t{label_of[goal]}\t{i}\t{asked[goal][i]}\t{position.get((goal, i), '-')}\n")
                elif len(no_layout) < 12:
                    no_layout.append(f"{label_of[goal]}/{position.get((goal, i), '-')} ({code})")
            for i, (code, nums) in wl.items():
                base = i % 1000000
                if i in changed[goal] and base in truly and lv.get(base, ("0", ()))[0] in ("1", "2"):
                    moved[(changed[goal][i], "none" if code == "0" else "same" if nums == lv[base][1] else "another")] += 1
            for i, v in pairs:
                if i in changed[goal]:
                    # counted only for a body the kernel read as one of the family unchanged
                    if i % 1000000 in truly:
                        ctl[(changed[goal][i], v)] += 1
                    continue
                if i not in asked[goal]:
                    tot["stray"] += 1
                    continue
                seen.add(i)
                if v == "true":
                    tot["bodies"] += 1
                    tot["accesses"] += asked[goal][i]
                    out.write(f"{goal}\t{label_of[goal]}\t{i}\t{asked[goal][i]}\t{position.get((goal, i), '-')}\n")
                else:
                    tot["not bodies"] += 1
                    tot["accesses not"] += asked[goal][i]
            tot["read"] += len(seen)
            tot["in accepted"] += len(asked[goal])
            if len(seen) != len(asked[goal]):
                unread.append((goal, len(asked[goal]) - len(seen)))
    n = len(glob.glob(f"{d}/DR_*.v"))
    print(f"== the release family (proofs/StructuralDrop.v): {n} module statement(s)")
    print(f"   accepted {tot['accepted']}; not accepted {tot['not accepted']}; out of time {tot['out of time']}; "
          f"no answer {tot['no answer']}  (accepted: the module's own `dec` and `free` decode to the proven trees, "
          f"and the list below is the kernel's)")
    print(f"   functions asked about (one parameter, opening like a release): {tot['functions asked']}, holding "
          f"{tot['accesses asked']} loads and stores")
    print(f"   of those, bodies of the family (`release_ok`: the five statements, a quiet tail that hands on only "
          f"loaded words and never calls the free, the free through the module's proven free, the floor the module's `dec` reads): {tot['bodies']}, holding {tot['accesses']}")
    print(f"   answered `false`: {tot['not bodies']}, holding {tot['accesses not']}")
    print(f"   pairs read from what the accepted statements printed: {tot['read']} of {tot['in accepted']} function(s) asked about there")
    fam = tot["bodies"]
    print(f"== what the last reference hands on (proofs/StructuralDropLayout.v): of the {fam} bodies of the family")
    print(f"   a LAYOUT the kernel reads from the body, every routine it hands a word to taking one value and leaving "
          f"none by the module's own sections: {lay['1']}, holding {lay[('1', 'accesses')]} loads and stores "
          f"(of these `release_unique_layout` says what the last reference does: the count 0, the layout's words "
          f"handed on in order, the free -- no other write, no other call)")
    print(f"   a layout with a callee of another type: {lay['2']}, holding {lay[('2', 'accesses')]}; no layout (a tail "
          f"that is not a list of items): {lay['0']}, holding {lay[('0', 'accesses')]}; not read: {lay['?']}")
    if no_layout:
        print("   without such a layout, the first: " + ", ".join(no_layout))
    if shapes:
        print("   the layouts by kind (offsets and routines left out), the most first: "
              + "; ".join(f"{s} {n}" for s, n in shapes.most_common(14))
              + (f"; ... {len(shapes) - 14} more kind(s)" if len(shapes) > 14 else ""))
    if named or recd["1"] or recd["2"]:
        print(f"== against the emitter's own record of what each release routine hands on (the anchor files' "
              f"`droplayouts` lines; `recorded_all`): of the {lay['1']} bodies with a layout and callees of the right type")
        print(f"   the layout the kernel reads from the body IS the record's, its routines of the types they must have "
              f"(ONE answer of the kernel's, `recorded_all`): {recd['1']}, holding {recd[('1', 'accesses')]} "
              f"loads and stores; the record names ANOTHER: {recd['2']}, holding {recd[('2', 'accesses')]}; the record "
              f"has none for the function: {recd['3']}, holding {recd[('3', 'accesses')]}; the record's layout with a "
              f"routine of another type: {recd['4']}; not read: {recd['?']}")
        print(f"   the other way: functions the records name: {named}; of them a body of the family with that layout: "
              f"{agreed}; not: {named - agreed}")
        for key, title in (("2", "the record names ANOTHER"), ("3", "the record has none"),
                           ("named", "named by a record and not a body of the family with that layout")):
            if apart[key]:
                print(f"   the first {len(apart[key])} where {title}:")
                for line in apart[key]:
                    print(f"     {line}")
        print("   NOT SAID: that the record is the layout the block's TYPE has (it comes from the type table the body "
              "was built from)")
    else:
        print("   NOT SAID: that a layout is the one the block's TYPE has (this corpus was kept before the emitter "
              "wrote its record of the layouts: nothing to compare with)")
    if unread:
        print(f"   !! {sum(k for _, k in unread)} pair(s) of {len(unread)} accepted module(s) NOT READ (counted nowhere: the "
              f"reader's fault, not the kernel's): " + ", ".join(f"{g} {k}" for g, k in unread[:8]))
    if tot["stray"]:
        print(f"   !! {tot['stray']} pair(s) the kernel printed for a function the index does not have (not counted)")
    for g, rc in bad[:12]:
        print(f"   not counted: {g} ({label_of.get(g, '?')}), exit {rc}")
    if ctl:
        print("== a control: bodies of the family with ONE byte changed (its place kept), asked the same question")
        print(f"   {'the change':<14} {'made':>7} {'refused':>8} {'STILL A BODY':>13}")
        for kind in ("count-test", "free-callee", "count-store", "trap-test", "floor-test", "decrement", "field", "child", "flag"):
            no, yes = ctl[(kind, "false")], ctl[(kind, "true")]
            note = ("   (the family does not look at which word is handed on, nor to which routine, nor under which "
                    "global a side entry is cleared: a stated limit)" if kind in ("field", "child", "flag") else "")
            print(f"   {kind:<14} {no + yes:>7} {no:>8} {yes:>13}{note}")
        if moved:
            print("   the same changed bodies' LAYOUTS (of bodies with a layout): "
                  + "; ".join(f"{kind}: another layout {moved[(kind, 'another')]}, THE SAME LAYOUT {moved[(kind, 'same')]}, "
                              f"none {moved[(kind, 'none')]}" for kind in ("field", "child", "flag")))
        if against:
            print("   the same changed bodies against the RECORD of the function they were made from (of bodies whose "
                  "own layout is the record's): "
                  + "; ".join(f"{kind}: another layout than the record's {against[(kind, '2')]}, no layout "
                              f"{against[(kind, '0')]}, STILL THE RECORD'S {against[(kind, '1')]}"
                              for kind in ("field", "child", "flag")))
        broken = sum(ctl[(k, "true")] for k in ("count-test", "free-callee", "count-store", "trap-test", "floor-test", "decrement"))
        broken += moved[("field", "same")] + moved[("child", "same")] + moved[("flag", "same")]
        broken += against[("field", "1")] + against[("child", "1")] + against[("flag", "1")]
        print(f"   changes of the count's discipline or of the free still read as a body: {broken}")
        if broken:
            sys.exit(1)


if __name__ == "__main__":
    main()
