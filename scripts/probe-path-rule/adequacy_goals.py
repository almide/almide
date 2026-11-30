#!/usr/bin/env python3
"""For every path cut_paths.py proposed, ask the kernel whether proofs/GuardPathAdequate.v's
theorem is about it: whether the path read off the function's TREE is the path the rule reads
off the window's BYTES. And the same for what the header, the tag and the static-address
cutters listed (proofs/GuardRulesAdequate.v).

  adequacy_goals.py <work dir> <label>=<module.wasm>=<path cut file> [...]

Beside a path cut file <stem>.cut, <stem>.hdr (cut_headers.py), <stem>.tag (cut_tags.py) and
<stem>.sta (cut_static.py) are read when they are there.

Untrusted: it only writes what the kernel is asked. Per module, <work>/<label>/M.v holds the
contents of the module's type, import and function sections, and per function asked about
<work>/<label>/B_<function>.v holds the body's instruction bytes. That those four are the
module's is the kernel's own reading, not this script's: <work>/<label>/Mod.v holds the
module's bytes, every one, and a proof that always compiles and prints

  MOD sections | sections-differ        `module_ok`: the module is framed as a module is, and
                                        its type, import and function sections hold what M.v says
  MOD <function> body | body-differs    `body_ok`: the instruction bytes of that function's entry
                                        in the code section are what B_<function>.v says

<work>/<label>/F_<function>_<n>.v (what is asked of a function, at most 120 a file) holds a
name for the tree the kernel reads from the body (`tree_or_nil`, with the signatures of the
sections; not written out: a tree's positions are unary numbers, and a function of a few
thousand instructions written out took gigabytes), and one proof that always compiles and
prints what the kernel could show:

  ADQ <function> read | unread          the body is a tree (`tree_read ... = true`, and so
                                        `tree_of ... = Some tree` by `tree_read_some`)
  ADQ <function> apart | not-apart      no two instructions at one byte (`incb (poss tree)`)
  ADQ <function> <instruction> same     `same_reading`: the two readings are one path
  ADQ <function> <instruction> now (Some <v>)
                                        (after `same`) the number the path gives the memory the
                                        access finds, as the kernel computes it (`now_of`): a
                                        statement about a length word in memory <v> is about the
                                        memory the access itself finds
  ADQ <function> <instruction> unread   the tree gives no path here (`tree_reading = WBad`)
  ADQ <function> <instruction> differs  neither could be shown
  RULE <function> <id> same             the rule accepts this access (`hcert_ok` / `tcert_ok` /
                                        `scert_ok` on the body and the two bytes), the window
                                        it cuts is read the same off the tree (`same_at`), and --
                                        the header rule -- an allocation the certificate names
                                        is one the path made (`fresh_at`): what the rule's
                                        theorem about a run of the function asks
  RULE <function> <id> not-made         (the header rule) accepted and read the same; the
                                        allocation is not shown to be one the path made
  RULE <function> <id> accepted         the rule accepts it; the two readings are not shown one
  RULE <function> <id> refused          the rule does not accept it
  BASE <function> <id> fixed | assigned (the header rule, an address that is what a local holds)
                                        whether the tree ever assigns that local (`never_set`,
                                        proofs/GuardFunction.v): `fixed`, and the address is the
                                        one the function was entered with in it (`local_kept`);
                                        `assigned`, and the rule says nothing of what the local
                                        holds -- it may be a position the function moves

<work>/<label>/Wasm.v holds the module's bytes again, alone; <work>/<label>/Ok.v three lemmas the
closed theorems share (the sections are the module's, `one_memory`, the code section's entries),
and it does not compile for a module they do not hold of. <work>/<label>/T_<function>.v is ONE
closed theorem about a function of the module, `function_keeps_through` or `function_keeps_args_through`
(proofs/GuardFunction.v): its statement names `Wasm.wasm`, the function's number, the
allocator's number and the heap's start. It compiles or it does not; when it does it prints
what it rests on (`Print Assumptions`) and

  THM <function> kept | kept-args | kept-given

(`kept-given`: `function_keeps_given`, proofs/GuardBlocks.v -- some write is into the PAYLOAD
of the block a local the tree never assigns holds, inside the length that block's header
holds: the path rule's `WLen` statement.) A `kept` theorem's file first proves `is_judged : function_judged Wasm.wasm <function>
<allocator> <heap start>` (what is computed and proved of the function;
`function_keeps_through` follows by `judged_keeps_through`). N_<function>.v proves the same `is_judged` of a function with no
writing instruction (the list of writes judged is empty and the kernel computes that the tree
has none), and prints

  NOW <function> judged

It is written only for a function that could be in a set of the module's functions closed
under its calls (proofs/GuardSet.v): <work>/calls.tsv lists every function of every module
asked about --

  <label> <function> <I | T | N | q | w> <allocator> <heap start> <callees | -> <1 when it has a
  call through a table or memory.grow> <writing instructions> <the import's name | F | ->

(`I` an import; `T` a `kept` theorem is asked; `N` no writing instruction, N file written; `q`
none, no N file: it calls outside any such set; `w` a writing instruction and no `kept`
theorem asked; `F` in the last column: the function's body is the free routine's bytes as
proofs/StructuralDecode.v lists them -- a PROPOSAL, the kernel decides, proofs/GuardParts.v)
-- and closed_set.py, run after the kernel answered these files, proposes the sets and writes
the one theorem about each (S.v, SA.v, SP.v). The N files are written for the widest of them:
a function with no writing instruction that calls only the allocator, an import, the function
proposed as the free routine, or a function that could itself be a member.

K_<function>.v asks the same write by write and always compiles; it is run only where the
theorem did not compile, to say which write is not judged:

  WRITE <function> <instruction> path | header | static
                                        (K_<function>.v) the write has its statement about
                                        every run (`judged`): by the path rule against a block
                                        the path allocated, by the header rule for a header
                                        word of such a block, or by the static rule
  WRITE <function> <instruction> through
                                        the same against a block the path allocated, the path
                                        read off the tree through calls of other functions
                                        (proofs/GuardThrough.v; <stem>.cutc proposes the path)
  WRITE <function> <instruction> held   the write lies in the twelve bytes at what a local holds
                                        (`judged_h`: the header rule's statement for a local)
  WRITE <function> <instruction> pay    the write lies in the payload of the block a local holds,
                                        inside the length its header holds (`judged_p`: the path
                                        rule's statement against that block)
  WHOLE <function> kept-placed          `keeps_but_placed`: the same with some writes named as
                                        `pay` (`writes_kept_placed`)
  WRITE <function> <instruction> no     none of the ways asked showed it
  WHOLE <function> kept                 `keeps_others`: the writes named are all the writing
                                        instructions the tree has (`covered`) and each has its
                                        statement, so GuardWrites.v's `writes_kept` is about
                                        this function
  WHOLE <function> kept-held            `keeps_but_held`: the same with some writes named as
                                        `held` (`writes_kept_held`)
  WHOLE <function> covered | not-covered
                                        (not kept) whether the writes named are all it has

A line is printed only after the kernel's tactic proved the statement, and the file's `Qed`
checks every such proof again. <work>/whole.tsv lists the functions (label, function, how many
writing instructions, `asked` | `asked-held` | `no-writes` | `no-statement`, the file) and <work>/writes.tsv
their writes (label, function, instruction, the ways asked). <work>/index.tsv lists the paths
asked:

  <label> <function> <instruction> <byte of the path's first instruction> <byte of the access>
  <the file the path is asked in>

and <work>/rules.tsv what the three rules were asked:

  <label> <function> <id> <header | tag | static> <instruction> <first byte> <access byte> <file>

<work>/accesses.tsv lists every load and store of every module, asked about or not:

  <label> <function> <instruction> <load | store> <recorded | other | untold>

(`recorded`: the anchor file beside the module, <module>.anchors, has an ownership record for
the function; `untold`: there is no such file).
"""
import collections
import os
import re
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import wasm_read as W

HEAD = ("From Stdlib Require Import ZArith List.\n"
        "From AlmideTrust Require Import GuardWindow GuardFresh GuardPath GuardSigs GuardPathHist GuardWasmRef "
        "GuardPathAdequate GuardAcquire GuardTag GuardStatic GuardHeader GuardRulesAdequate GuardModule GuardWrites "
        "GuardFunction GuardBlocks GuardThrough GuardCompose GuardCalls GuardSet GuardComposeArgs.\n")
OPEN = "Import ListNotations.\nOpen Scope Z_scope.\n\n"
# In a file about one function: its tree is the one the kernel reads from the module's bytes.
TREE_OK = ("Lemma tree_ok : module_tree Wasm.wasm {func} = Some tree.\nProof.\n"
           "  apply (module_tree_intro Wasm.wasm types imps funcs {func} body tree Ok.sections_ok);\n"
           "    [ rewrite Ok.code_ok; vm_compute; reflexivity | apply tree_read_some; vm_compute; reflexivity\n"
           "    | vm_compute; reflexivity ].\nQed.\n\n")
CHUNK = 4096        # bytes of the module in one definition
PER = 120           # statements about a function in one file, at most
BUDGET = 500000     # ... and statements times bytes of body, about
HCERT = re.compile(r"^([LWF])(\d+):(\d+):(\d+):(\d+)$")
BASE = {"L": "HBLocal {}", "W": "HBWrap {}", "F": "HBFresh {}%nat"}


def sections(b):
    """The content of each section of a module, by its id (the first of each)."""
    out, p = {}, 8
    while p < len(b):
        sid = b[p]
        size, p = W.uleb(b, p + 1)
        out.setdefault(sid, b[p:p + size])
        p += size
    return out


def lit(bs):
    return "[" + "; ".join(str(x) for x in bs) + "]"


def lines_of(path):
    return open(path, encoding="utf-8") if os.path.exists(path) else []


def rule_certs(stem):
    """What the header, tag and static cutters listed for a module, per function:
    (rule, instruction, first byte, access byte, allocator, the kernel's own check of it,
    what the rule's theorem about a run asks besides -- or None). And, for GuardWrites.v, what
    may be asked of a WRITE at (function, instruction): `("head", allocation, first byte, access
    byte, allocator)` for a header word of a block the path allocated, `("stat", first byte,
    access byte, allocator)` for a constant address below the heap; the heap's start; and
    (the allocator, the global its body sets) as cut_static.py read them -- hints: the kernel
    decodes the allocator's body itself and reads the global's initial value from the module."""
    out = collections.defaultdict(list)
    cand = collections.defaultdict(list)
    for line in lines_of(stem + ".hdr"):
        if not line.startswith("HEADER ") or line.count("|") != 2:
            continue
        head, certs, _ = line.split("|")
        _, _pos, func, alloc, _n = head.split()
        for c in certs.split():
            m = HCERT.match(c)
            if not m:
                sys.exit(f"{stem}.hdr: not a header certificate: {c}")
            kind, num, a, p, instr = m.groups()
            cert = f"({BASE[kind].format(num)}, Z.to_nat {a}, Z.to_nat {p})"
            # `hcert_adequate` asks one computation more than the rule: an allocation the
            # certificate names is one the path made (`fresh_at`). The last field: the local
            # the certificate names, when it names one (asked besides: does the function ever
            # assign it?).
            out[int(func)].append(("header", instr, a, p, alloc, f"hcert_ok {alloc} body {cert}",
                                   f"fresh_at {alloc} body {cert}", None if kind == "F" else num))
            if kind == "F":
                cand[(int(func), int(instr))].append(("head", num, a, p, alloc))
            else:
                cand[(int(func), int(instr))].append(("held", BASE[kind].format(num), a, p, alloc))
    alloc, frames = None, []
    for line in lines_of(stem + ".tag"):
        t = line.split()
        if t[:1] == ["ALLOC"]:
            alloc = t[1]
        elif t[:1] == ["TAGS"] and line.count("|") == 3:
            frames.append(line)
    for line in frames if alloc is not None else []:
        head, certs, _, _ = line.split("|")
        _, _pos, func, _frac = head.split()
        for c in certs.split():
            if c == "-":
                continue
            a, p, kind, instr = c.split(":")
            out[int(func)].append(("tag", instr, a, p, alloc,
                                   f"tcert_ok {alloc} body (Z.to_nat {a}, Z.to_nat {p}, ({kind}))", None, None))
    alloc = heap = frontier = None
    for line in lines_of(stem + ".sta"):
        t = line.split()
        if t[:1] == ["HEAP"]:
            alloc, heap = t[1], t[3]
            frontier = (t[1], t[2])
        elif t[:1] == ["STATIC"] and line.count("|") == 2 and alloc is not None:
            head, certs, _ = line.split("|")
            _, _pos, func, _n = head.split()
            for c in certs.split():
                a, p, instr = c.split(":")
                out[int(func)].append(("static", instr, a, p, alloc,
                                       f"scert_ok {alloc} ({heap}) body (Z.to_nat {a}, Z.to_nat {p})", None, None))
                cand[(int(func), int(instr))].append(("stat", a, p, alloc))
    return out, cand, heap, frontier


def writers(ins):
    """The instructions that write memory, each with the access GuardPath.v reads it as."""
    out = []
    for k, i in enumerate(ins):
        if W.is_store(i.op):
            out.append((k, f"FStore {i.imm} {W.WIDTH[i.op]}"))
        elif i.op == 0xFC and i.sub == 10:
            out.append((k, "FCopy"))
        elif i.op == 0xFC and i.sub == 11:
            out.append((k, "FFill"))
    return out


def whole_asks(func, ins, base, per_f, certs_f, cand, heap, through_f=None):
    """What GuardWrites.v is asked of a function: every instruction of it that writes memory
    (instruction, access, byte, the ways its statement may be shown: (kind, tactic), and --
    when the header rule names a local for it -- (the local, the tactic that shows the write
    lies in the twelve bytes at what that local holds)). `through_f`: instruction -> (first
    instruction, allocator, guesses) of the paths cut with calls passed (<stem>.cutc)."""
    paths = {x[0]: x for x in per_f}
    asks = []
    for k, fi in writers(ins):
        alts, held, pay = [], None, None
        # A block the path allocated, the path read off the tree through calls of other
        # functions (proofs/GuardThrough.v): asked where the plain window names none.
        if through_f and k in through_f and not any(
                re.fullmatch(r"F\d+", g) for g in (paths[k][5] if k in paths else [])):
            first, alloc, wr = through_f[k]
            for g in wr:
                mg = re.fullmatch(r"F(\d+)", g)
                if mg:
                    alts.append(("through",
                                 f"apply (judged_through {alloc} ({heap}) (Z.to_nat {ins[first].at - base}) "
                                 f"(Z.to_nat {ins[k].at - base}) tree {mg.group(1)}%nat ({fi}) Hinc); "
                                 "[vm_compute; reflexivity | tree_auto]"))
        if k in paths:
            _at, first, alloc, raw, rest, wr = paths[k]
            lens = {}
            for g in wr:
                mg = re.fullmatch(r"F(\d+)", g)
                if mg:
                    alts.append(("path",
                                 f"apply (judged_path {alloc} ({heap}) (Z.to_nat {ins[first].at - base}) "
                                 f"(Z.to_nat {ins[k].at - base}) tree {lit(raw)} "
                                 f"{lit(rest) if rest else '(@nil Z)'} {mg.group(1)}%nat ({fi}) Hinc); "
                                 "[same_auto | path_auto | vm_compute; reflexivity]"))
                ml = re.fullmatch(r"L(\d+)\.(\d+)", g)
                if ml:
                    lens.setdefault(ml.group(1), []).append(ml.group(2))
            # The payload of the block a local holds (proofs/GuardBlocks.v): the first local
            # the cutter guessed, by any of the memories it guessed the length read in. Asked
            # only with ADQ_PAY=1: in a 40-module trial the kernel proved 24 of 795 such
            # statements (most are stores to a record's field, which no length bounds), no
            # function got a closed theorem by it, and the failing proofs doubled the time.
            if lens and os.environ.get("ADQ_PAY") == "1":
                local = next(iter(lens))
                pay = (local, "first [ " + " | ".join(
                    f"(apply (judged_pay {alloc} ({heap}) (Z.to_nat {ins[first].at - base}) "
                    f"(Z.to_nat {ins[k].at - base}) tree {lit(raw)} {lit(rest) if rest else '(@nil Z)'} "
                    f"({local}) {v}%nat ({fi}) Hinc); [same_auto | path_auto | vm_compute; reflexivity])"
                    for v in lens[local]) + " ]")
        for c in cand.get((func, k), []):
            if not fi.startswith("FStore "):
                continue
            off, wd = fi.split()[1:]
            if c[0] == "head":
                _h, num, ca, cp, alloc = c
                alts.append(("header",
                             f"apply (judged_hcert {alloc} ({heap}) body {num}%nat (Z.to_nat {ca}) "
                             f"(Z.to_nat {cp}) tree {off} {wd}); [vm_compute; reflexivity | "
                             "vm_compute; reflexivity | exact Hinc | same_at_auto | vm_compute; reflexivity]"))
            elif c[0] == "held":
                _h, local, ca, cp, alloc = c
                if held is None:
                    held = (local,
                            f"apply (judged_held {alloc} ({heap}) body ({local}) (Z.to_nat {ca}) (Z.to_nat {cp}) "
                            f"tree {off} {wd}); [exact I | vm_compute; reflexivity | vm_compute; reflexivity | "
                            "exact Hinc | same_at_auto | vm_compute; reflexivity]")
            else:
                _s, ca, cp, alloc = c
                alts.append(("static",
                             f"apply (judged_scert {alloc} ({heap}) body (Z.to_nat {ca}) (Z.to_nat {cp}) "
                             f"tree {off} {wd}); [vm_compute; reflexivity | exact Hinc | same_at_auto | "
                             "vm_compute; reflexivity]"))
        asks.append((k, fi, ins[k].at - base, alts, held, pay))
    return asks


def ask_class(asks):
    """Which statement is asked of the function: `pure` (no write needs a local named),
    `held` (some write is into the twelve bytes at what a local holds), `placed` (some write is
    into the payload of the block a local holds), or None (a write with nothing to ask)."""
    if any(not alts and not held and not pay for _k, _fi, _p, alts, held, pay in asks):
        return None
    if all(alts for _k, _fi, _p, alts, _held, _pay in asks):
        return "pure"
    if all(alts or held for _k, _fi, _p, alts, held, _pay in asks):
        return "held"
    return "placed"


def placed_parts(func, alloc, heap, asks):
    """For the `placed` class: per write (the statement asked, the tactic, the line's word, the
    certificate, the proof term of `judged_p`)."""
    out = []
    for j, (_k, fi, p, alts, held, pay) in enumerate(asks):
        if alts:
            out.append((f"judged {alloc} ({heap}) tree (Z.to_nat {p}, {fi})", alts,
                        f"(Z.to_nat {p}, {fi}, PNone)", f"(judged_p_plain _ _ _ _ _ Hw{j})"))
        elif held:
            local, script = held
            out.append((f"judged_h {alloc} ({heap}) tree (Z.to_nat {p}, {fi}, Some ({local}))", [("held", script)],
                        f"(Z.to_nat {p}, {fi}, PHead ({local}))", f"(judged_p_of_h _ _ _ _ _ (Some ({local})) Hw{j})"))
        else:
            local, script = pay
            out.append((f"judged_p {alloc} ({heap}) tree (Z.to_nat {p}, {fi}, PPay ({local}))", [("pay", script)],
                        f"(Z.to_nat {p}, {fi}, PPay ({local}))", f"Hw{j}"))
    return out


def whole_file(func, alloc, heap, asks):
    """K_<function>.v: each write's statement (`judged`, or `judged_h` for a write into the
    header of what a local holds), then the function's: `keeps_others` by `writes_kept` when no
    write needs a local named, else `keeps_but_held` by `writes_kept_held`. Either way the
    kernel computes that the writes named are all the tree has."""
    cls = ask_class(asks)
    with_held = cls == "held"
    out = [HEAD, f"From W Require Import M B_{func}.\n", OPEN,
           "Definition tree : list node := tree_or_nil types imps funcs body.\n\n",
           "Goal True.\n",
           "  tryif (assert (Hinc : incb (poss tree) = true) by (vm_compute; reflexivity))\n"
           f"  then idtac else idtac \"WHOLE\" \"{func}\" \"not-apart\".\n"]
    if cls == "placed":
        # Some write is into the payload of the block a local holds: `keeps_but_placed`
        # (proofs/GuardBlocks.v), every write with its place.
        parts = placed_parts(func, alloc, heap, asks)
        for j, ((k, _fi, _p, _a, _h, _pay), (goal, ways, _cert, _term)) in enumerate(zip(asks, parts)):
            chain = f"idtac \"WRITE\" \"{func}\" \"{k}\" \"no\""
            for kind, script in reversed(ways):
                chain = (f"tryif (assert (Hw{j} : {goal}) by ({script}))\n"
                         f"  then idtac \"WRITE\" \"{func}\" \"{k}\" \"{kind}\"\n  else {chain}")
            out.append("  " + chain + ".\n")
        jl = "[" + "; ".join(c for _g, _w, c, _t in parts) + "]"
        term = "".join(f"(Forall_cons _ {t} " for _g, _w, _c, t in parts) + "(Forall_nil _)" + ")" * len(parts)
        out.append(f"  tryif (assert (keeps_but_placed {alloc} ({heap}) tree {jl}) by (apply (writes_kept_placed {alloc} "
                   f"({heap}) tree {jl}); [vm_compute; reflexivity | exact {term}]))\n"
                   f"  then idtac \"WHOLE\" \"{func}\" \"kept-placed\"\n"
                   f"  else tryif (assert (covered tree (map fst {jl}) = true) by (vm_compute; reflexivity))\n"
                   f"  then idtac \"WHOLE\" \"{func}\" \"covered\" else idtac \"WHOLE\" \"{func}\" \"not-covered\".\n")
        out.append("  exact I.\nQed.\n")
        return "".join(out)
    certs, terms = [], []
    for j, (k, fi, p, alts, held, _pay) in enumerate(asks):
        if alts:
            goal = f"judged {alloc} ({heap}) tree (Z.to_nat {p}, {fi})"
            chain = f"idtac \"WRITE\" \"{func}\" \"{k}\" \"no\""
            for kind, script in reversed(alts):
                chain = (f"tryif (assert (Hw{j} : {goal}) by ({script}))\n"
                         f"  then idtac \"WRITE\" \"{func}\" \"{k}\" \"{kind}\"\n  else {chain}")
            out.append("  " + chain + ".\n")
            certs.append(f"(Z.to_nat {p}, {fi}, None)" if with_held else f"(Z.to_nat {p}, {fi})")
            terms.append(f"(judged_plain _ _ _ _ _ Hw{j})" if with_held else f"Hw{j}")
        else:
            local, script = held
            out.append(f"  tryif (assert (Hw{j} : judged_h {alloc} ({heap}) tree (Z.to_nat {p}, {fi}, Some ({local}))) "
                       f"by ({script}))\n"
                       f"  then idtac \"WRITE\" \"{func}\" \"{k}\" \"held\" else idtac \"WRITE\" \"{func}\" \"{k}\" \"no\".\n")
            certs.append(f"(Z.to_nat {p}, {fi}, Some ({local}))")
            terms.append(f"Hw{j}")
    jl = "[" + "; ".join(certs) + "]"
    term = "".join(f"(Forall_cons _ {t} " for t in terms) + "(Forall_nil _)" + ")" * len(terms)
    if with_held:
        out.append(f"  tryif (assert (keeps_but_held {alloc} ({heap}) tree {jl}) by (apply (writes_kept_held {alloc} "
                   f"({heap}) tree {jl}); [vm_compute; reflexivity | exact {term}]))\n"
                   f"  then idtac \"WHOLE\" \"{func}\" \"kept-held\"\n"
                   f"  else tryif (assert (covered tree (map fst {jl}) = true) by (vm_compute; reflexivity))\n"
                   f"  then idtac \"WHOLE\" \"{func}\" \"covered\" else idtac \"WHOLE\" \"{func}\" \"not-covered\".\n")
    else:
        out.append(f"  tryif (assert (keeps_others {alloc} ({heap}) tree) by (apply (writes_kept {alloc} ({heap}) tree "
                   f"{jl}); [vm_compute; reflexivity | exact {term}]))\n"
                   f"  then idtac \"WHOLE\" \"{func}\" \"kept\"\n"
                   f"  else tryif (assert (covered tree {jl} = true) by (vm_compute; reflexivity))\n"
                   f"  then idtac \"WHOLE\" \"{func}\" \"covered\" else idtac \"WHOLE\" \"{func}\" \"not-covered\".\n")
    out.append("  exact I.\nQed.\n")
    return "".join(out)


def theorem_file(func, alloc, heap, asks):
    """T_<function>.v: ONE closed theorem about this function OF THIS MODULE
    (proofs/GuardFunction.v). Its statement names the module's bytes (`Wasm.wasm`), the
    function's number and the allocator's number, and nothing else (the heap's start is
    read by the kernel from the module, and the allocator's number is held to the proven
    allocator's body: `Ok.heap_ok`):
    `function_keeps_through` when no write needs a local named, else `function_keeps_args_through`
    (proofs/GuardCalls.v: the premise about calls is one sentence a call the run makes) (every local
    named is one the tree never assigns, `args_only`). The file compiles only if the kernel
    proved it; `Print Assumptions` then says what it rests on, and the last line is printed."""
    cls = ask_class(asks)
    with_held = cls == "held"
    out = [HEAD, f"From W Require Import M B_{func}.\nFrom W Require Wasm Ok.\n", OPEN,
           "Definition tree : list node := tree_or_nil types imps funcs body.\n\n", TREE_OK.format(func=func)]
    if cls == "placed":
        # `function_keeps_given` (proofs/GuardBlocks.v): some write is into the payload of the
        # block a local holds; every local named is one the tree never assigns (`given_only`).
        parts = placed_parts(func, alloc, heap, asks)
        jl = "[" + "; ".join(c for _g, _w, c, _t in parts) + "]"
        term = "".join(f"(Forall_cons _ {t} " for _g, _w, _c, t in parts) + "(Forall_nil _)" + ")" * len(parts)
        out += [f"Theorem whole : function_keeps_given Wasm.wasm {func} {alloc} {jl}.\nProof.\n",
                "  assert (Hread : tree_of types imps funcs body = Some tree) by (apply tree_read_some; vm_compute; reflexivity).\n",
                "  assert (Hinc : incb (poss tree) = true) by (vm_compute; reflexivity).\n"]
        for j, (goal, ways, _cert, _term) in enumerate(parts):
            script = "first [ " + " | ".join(f"({s})" for _kind, s in ways) + " ]"
            out.append(f"  assert (Hw{j} : {goal}) by ({script}).\n")
        out += [f"  apply (function_keeps_given_intro Wasm.wasm types imps funcs {func} body tree {alloc} ({heap}) {jl}\n"
                "           Ok.memory_ok Ok.heap_ok Ok.sections_ok);\n"
                "    [ rewrite Ok.code_ok; vm_compute; reflexivity | exact Hread | exact Hinc | vm_compute; reflexivity\n"
                f"    | exact {term} | vm_compute; reflexivity ].\n",
                "Qed.\n\nPrint Assumptions whole.\n\n",
                f"Goal True.\n  idtac \"THM\" \"{func}\" \"kept-given\".\n"
                "  tryif (assert (calls_only [] tree = true) by (vm_compute; reflexivity))\n"
                f"  then idtac \"CALLS\" \"{func}\" \"none\"\n"
                f"  else tryif (assert (calls_only [{alloc}] tree = true) by (vm_compute; reflexivity))\n"
                f"  then idtac \"CALLS\" \"{func}\" \"allocator\" else idtac \"CALLS\" \"{func}\" \"others\".\n"
                "  exact I.\nQed.\n"]
        return "".join(out)
    certs, terms, steps = [], [], []
    for j, (_k, fi, p, alts, held, _pay) in enumerate(asks):
        if alts:
            script = "first [ " + " | ".join(f"({s})" for _kind, s in alts) + " ]"
            steps.append(f"  assert (Hw{j} : judged {alloc} ({heap}) tree (Z.to_nat {p}, {fi})) by ({script}).\n")
            certs.append(f"(Z.to_nat {p}, {fi}, None)" if with_held else f"(Z.to_nat {p}, {fi})")
            terms.append(f"(judged_plain _ _ _ _ _ Hw{j})" if with_held else f"Hw{j}")
        else:
            local, script = held
            steps.append(f"  assert (Hw{j} : judged_h {alloc} ({heap}) tree (Z.to_nat {p}, {fi}, Some ({local}))) "
                         f"by ({script}).\n")
            certs.append(f"(Z.to_nat {p}, {fi}, Some ({local}))")
            terms.append(f"Hw{j}")
    jl = "[" + "; ".join(certs) + "]"
    term = "".join(f"(Forall_cons _ {t} " for t in terms) + "(Forall_nil _)" + ")" * len(terms)
    # `Ok.heap_ok`: function `alloc` is the proven allocator and `heap` is what its frontier
    # global starts as -- so neither number is taken from this script.
    if with_held:
        # What is computed and proved of the function with its certificates
        # (`function_judged_a`: the theorems through the calls that take such callees start
        # from it, proofs/GuardComposeArgs.v), then the closed theorem about its runs. The
        # premise about calls is said of the calls the run makes, each leaving the bytes as
        # it found them (proofs/GuardCalls.v).
        tag = "kept-args"
        out += [f"Definition certs : list wcert := {jl}.\n\n",
                f"Theorem is_judged_a : function_judged_a Wasm.wasm {func} {alloc} ({heap}) certs.\nProof.\n",
                "  assert (Hinc : incb (poss tree) = true) by (vm_compute; reflexivity).\n"]
        out += steps
        out += ["  exists tree. split; [exact tree_ok | split; [vm_compute; reflexivity | split; "
                f"[exact {term} | vm_compute; reflexivity]]].\nQed.\n\n",
                f"Theorem whole : function_keeps_args_through Wasm.wasm {func} {alloc} certs.\nProof.\n"]
        close = "  exact (judged_a_keeps _ _ _ _ _ Ok.memory_ok Ok.heap_ok is_judged_a).\n"
    else:
        # First what is computed and proved of the function (`function_judged`: the theorems
        # through the calls start from it, GuardSet.v; and the same with certificates that
        # name no local, for GuardComposeArgs.v), then the closed theorem about its runs.
        tag = "kept"
        out += [f"Definition certs0 : list (nat * fin) := {jl}.\n\n",
                "Lemma covered_ok : covered tree certs0 = true.\nProof. vm_compute. reflexivity. Qed.\n\n",
                f"Lemma judged_all : Forall (judged {alloc} ({heap}) tree) certs0.\nProof.\n",
                "  assert (Hinc : incb (poss tree) = true) by (vm_compute; reflexivity).\n"]
        out += steps
        out += [f"  exact {term}.\nQed.\n\n",
                f"Theorem is_judged : function_judged Wasm.wasm {func} {alloc} ({heap}).\nProof.\n"
                "  exists tree, certs0. split; [exact tree_ok | split; [exact covered_ok | exact judged_all]].\nQed.\n\n",
                "Definition certs : list wcert := plain_certs certs0.\n\n",
                f"Theorem is_judged_a : function_judged_a Wasm.wasm {func} {alloc} ({heap}) certs.\nProof.\n"
                "  exact (judged_a_of_pure _ _ _ _ _ _ tree_ok covered_ok judged_all).\nQed.\n\n",
                f"Theorem whole : function_keeps_through Wasm.wasm {func} {alloc}.\nProof.\n"]
        close = "  exact (judged_keeps_through _ _ _ _ Ok.memory_ok Ok.heap_ok is_judged).\n"
    # After the theorem: what the tree calls (`calls_only`, computed by the kernel). `none`:
    # no call and no `memory.grow`; `allocator`: nothing but the allocator; `others`.
    out += [close, "Qed.\n\nPrint Assumptions whole.\n\n",
            f"Goal True.\n  idtac \"THM\" \"{func}\" \"{tag}\".\n"
            "  tryif (assert (calls_only [] tree = true) by (vm_compute; reflexivity))\n"
            f"  then idtac \"CALLS\" \"{func}\" \"none\"\n"
            f"  else tryif (assert (calls_only [{alloc}] tree = true) by (vm_compute; reflexivity))\n"
            f"  then idtac \"CALLS\" \"{func}\" \"allocator\" else idtac \"CALLS\" \"{func}\" \"others\".\n"
            "  exact I.\nQed.\n"]
    return "".join(out)


def quiet_file(func, alloc, heap):
    """N_<function>.v: a function with no writing instruction. `function_judged` of it with
    the empty list: the kernel computes that the tree it reads for the function has no
    writing instruction (`covered tree [] = true`). Such a function is what a set closed
    under calls (GuardSet.v) mostly consists of."""
    return "".join([HEAD, f"From W Require Import M B_{func}.\nFrom W Require Wasm Ok.\n", OPEN,
                    "Definition tree : list node := tree_or_nil types imps funcs body.\n\n",
                    TREE_OK.format(func=func),
                    f"Theorem is_judged : function_judged Wasm.wasm {func} {alloc} ({heap}).\nProof.\n"
                    "  exists tree, []. split; [exact tree_ok | split; [vm_compute; reflexivity | exact (Forall_nil _)]].\n"
                    "Qed.\n\n"
                    "Definition certs : list wcert := plain_certs [].\n\n"
                    f"Theorem is_judged_a : function_judged_a Wasm.wasm {func} {alloc} ({heap}) certs.\nProof.\n"
                    "  apply (judged_a_of_pure _ _ _ _ tree []); [exact tree_ok | vm_compute; reflexivity | exact (Forall_nil _)].\n"
                    "Qed.\n\nPrint Assumptions is_judged.\n\n"
                    f"Goal True. idtac \"NOW\" \"{func}\" \"judged\". exact I. Qed.\n"])


def call_row(m, func):
    """What a function calls directly, and whether it has a call through a table or
    `memory.grow` (`bad`): for choosing a set closed under calls. None when it is not read."""
    try:
        ins = W.instructions(m, func - m.nimp)
    except W.Unread:
        return None
    callees = sorted({i.imm for i in ins if i.op in (0x10, 0x12)})
    bad = any(i.op in (0x11, 0x13, 0x40) for i in ins)
    return ins, callees, bad


def proven_free_bytes():
    """The free routine's body as proofs/StructuralDecode.v lists it (`free_bytes`), to PROPOSE
    which function of a module is the free routine: one whose body is these bytes. Whether a
    function IS it the kernel decides (proofs/GuardParts.v's `is_free`, on the body as the module
    ships it). None when the list is not found: then no function is proposed."""
    path = os.environ.get("ADQ_PROOFS") or os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "proofs")
    try:
        s = open(os.path.join(path, "StructuralDecode.v"), encoding="utf-8").read()
    except OSError:
        return None
    at = s.find("Definition free_bytes : list Z :=")
    if at < 0:
        return None
    lo, hi = s.find("[", at), s.find("]", at)
    try:
        return bytes(int(x) for x in s[lo + 1:hi].replace("\n", " ").split(";"))
    except ValueError:
        return None


def recorded_positions(anchors):
    """The positions (among the defined functions) the anchor file's `rc` line has an ownership
    record for; None when there is no such file."""
    if not os.path.exists(anchors):
        return None
    frames = set()
    for line in open(anchors, encoding="utf-8"):
        s = line.rstrip("\n")
        if s.split(" ")[0] == "rc" and " " in s:
            for part in s.split(" ", 1)[1].split(";"):
                if "|" in part and part.split("|", 1)[0].strip().isdigit():
                    frames.add(int(part.split("|", 1)[0]))
    return frames


def main():
    work = sys.argv[1]
    rows, rules, files, nfuncs = [], [], 0, 0
    wholes, writes, calls, accs = [], [], [], []
    free_bytes = proven_free_bytes()
    for arg in sys.argv[2:]:
        label, wasm, cut = arg.split("=", 2)
        m = W.Module(wasm)
        # Every load and store of the module (the opcodes 0x28..0x35 and 0x36..0x3E), with
        # whether the witness has an ownership record for its function (the anchor file beside
        # the module): what access_sum.py counts the accesses with a theorem against.
        frames = recorded_positions(os.path.splitext(wasm)[0] + ".anchors")
        for k in range(len(m.bodies)):
            try:
                ins_k = W.instructions(m, k)
            except W.Unread:
                accs.append((label, str(m.nimp + k), "-", "unread", "-"))
                continue
            col = "untold" if frames is None else "recorded" if k in frames else "other"
            for j, x in enumerate(ins_k):
                if 0x28 <= x.op <= 0x35:
                    accs.append((label, str(m.nimp + k), str(j), "load", col))
                elif 0x36 <= x.op <= 0x3E:
                    accs.append((label, str(m.nimp + k), str(j), "store", col))
        secs = sections(m.bytes)
        per = {}
        for line in open(cut, encoding="utf-8"):
            t = line.split()
            if not t or t[0] != "ACCESS":
                continue
            if line.count("|") != 5:
                sys.exit(f"{cut}: not a cutter line: {line.strip()[:80]}")
            head, wr, _rd, raw, rest, _evs = line.split("|")
            _, func, at, _kind, alloc, _sig, first = head.split()
            if not (func.isdigit() and at.isdigit() and alloc.isdigit() and first.isdigit()):
                sys.exit(f"{cut}: not a cutter line: {line.strip()[:80]}")
            per.setdefault(int(func), []).append((int(at), int(first), int(alloc), raw.split(),
                                                  [] if rest.split() == ["-"] else rest.split(), wr.split()))
        stem = cut[:-4] if cut.endswith(".cut") else cut
        certs, cand, heap, frontier = rule_certs(stem)
        heap = heap if heap is not None else "0"
        # <stem>.cutc: the writes' paths cut with calls of other functions passed
        # (cut_paths.py --calls --writes), for proofs/GuardThrough.v.
        through = collections.defaultdict(dict)
        for line in lines_of(stem + ".cutc"):
            if not line.startswith("ACCESS ") or line.count("|") != 5:
                continue
            head, wr, _rd, _raw, _rest, _evs = line.split("|")
            _, func, at, _kind, alloc, _sig, first = head.split()
            through[int(func)][int(at)] = (int(first), int(alloc), wr.split())
        asked = sorted(set(per) | set(certs) | set(through))
        if not asked:
            continue
        d = f"{work}/{label}"
        os.makedirs(d, exist_ok=True)
        with open(f"{d}/M.v", "w", encoding="utf-8") as f:
            f.write("From Stdlib Require Import ZArith List.\n" + OPEN
                    + f"Definition types : list Z := {lit(secs.get(1, b''))}.\n"
                    + f"Definition imps : list Z := {lit(secs.get(2, b''))}.\n"
                    + f"Definition funcs : list Z := {lit(secs.get(3, b''))}.\n")
        # The module's own bytes, and the kernel's reading of them against what M.v and every
        # B_<function>.v hold (proofs/GuardModule.v). A file of its own: the function files do
        # not load the module.
        # Wasm.v: the module's bytes and nothing else. Ok.v: what the closed theorems about
        # its functions (T_<function>.v) all use, proved once -- the sections are what M.v
        # says, the module has one 32-bit unshared memory, and the code section's entries as
        # the kernel computed them. A module Ok.v does not compile for has no closed theorem.
        chunks = [m.bytes[i:i + CHUNK] for i in range(0, len(m.bytes), CHUNK)]
        with open(f"{d}/Wasm.v", "w", encoding="utf-8") as f:
            f.write("From Stdlib Require Import ZArith List.\n" + OPEN
                    + "".join(f"Definition c{i} : list Z := {lit(c)}.\n" for i, c in enumerate(chunks))
                    + "Definition wasm : list Z := " + " ++ ".join(f"c{i}" for i in range(len(chunks))) + ".\n")
        # `heap_ok`: the function the cutters took for the allocator decodes, in the kernel,
        # to the proven allocator's tree (StructuralShipped.v's `alloc_verdict` on its body as
        # the module ships it), bumping one global, and that global starts as the heap's
        # start in the module's own global section. Given as hints: the allocator's body, the
        # global, and the import named `proc_exit` (what its exit calls must all name).
        heap_ok = ""
        if frontier is not None and int(frontier[0]) >= m.nimp:
            ains = W.instructions(m, int(frontier[0]) - m.nimp)
            abody = m.bytes[ains[0].at:ains[-1].end]
            exits = [i for i, (_mod, nm) in enumerate(m.imports) if nm == "proc_exit"]
            ex = exits[0] if exits else -1
            heap_ok = (f"Definition alloc_bytes : list Z := {lit(abody)}.\n"
                       f"Lemma heap_ok : module_heap Wasm.wasm {frontier[0]} ({heap}).\n"
                       f"Proof.\n  exists {frontier[1]}. split.\n"
                       f"  - exists ({ex}), alloc_bytes. split; [rewrite code_ok; vm_compute; reflexivity | reflexivity].\n"
                       "  - vm_compute. reflexivity.\nQed.\n")
        with open(f"{d}/Ok.v", "w", encoding="utf-8") as f:
            f.write("From Stdlib Require Import ZArith List.\n"
                    "From AlmideTrust Require Import GuardWindow GuardSigs GuardModule GuardFunction.\n"
                    "From AlmideTrust Require StructuralAlloc StructuralShipped.\n"
                    "From W Require M Wasm.\n" + OPEN
                    + "Lemma sections_ok : module_ok Wasm.wasm M.types M.imps M.funcs = true.\n"
                      "Proof. vm_compute. reflexivity. Qed.\n"
                      "Lemma memory_ok : one_memory Wasm.wasm = true.\n"
                      "Proof. vm_compute. reflexivity. Qed.\n"
                      "Definition code_v : option (nat * list (list Z)) :=\n"
                      "  Eval vm_compute in code_of (sections_of Wasm.wasm).\n"
                      "Lemma code_ok : code_of (sections_of Wasm.wasm) = code_v.\n"
                      "Proof. vm_compute. reflexivity. Qed.\n" + heap_ok)
        mod = ["From Stdlib Require Import ZArith List.\n",
               "From AlmideTrust Require Import GuardWindow GuardSigs GuardModule.\n",
               "From W Require M" + "".join(f" B_{func}" for func in asked) + ".\n",
               "From W Require Import Wasm.\n", OPEN]
        mod.append("Definition code : option (nat * list (list Z)) := code_of (sections_of wasm).\n\n")
        mod.append("Goal True.\n"
                   "  tryif (assert (module_ok wasm M.types M.imps M.funcs = true) by (vm_compute; reflexivity))\n"
                   "  then idtac \"MOD\" \"sections\" else idtac \"MOD\" \"sections-differ\".\n")
        for func in asked:
            mod.append(f"  tryif (assert (body_ok code {func} B_{func}.body = true) by (vm_compute; reflexivity))\n"
                       f"  then idtac \"MOD\" \"{func}\" \"body\" else idtac \"MOD\" \"{func}\" \"body-differs\".\n")
        mod.append("  exact I.\nQed.\n")
        with open(f"{d}/Mod.v", "w", encoding="utf-8") as f:
            f.write("".join(mod))
        pure_m, held_m = set(), set()
        for func in asked:
            ins = W.instructions(m, func - m.nimp)
            base = ins[0].at
            body = m.bytes[base:ins[-1].end]
            with open(f"{d}/B_{func}.v", "w", encoding="utf-8") as f:
                f.write("From Stdlib Require Import ZArith List.\n" + OPEN + f"Definition body : list Z := {lit(body)}.\n")
            # What is asked of the function, some a file: one function of the corpus has more
            # than a thousand paths, and a file holds every proof it made until its `Qed`.
            # Fewer a file the longer the body is (a proof walks the tree): at most PER, at
            # least 20.
            items = [("path", x) for x in sorted(per.get(func, []))] + [("rule", x) for x in certs.get(func, [])]
            step = max(20, min(PER, BUDGET // max(1, len(body))))
            rid = 0
            # The function as a whole (proofs/GuardWrites.v). A function with a write no
            # statement can be asked of is not asked about; one with no write is asked in its
            # first file; any other in a file of its own, K_<function>.v.
            allocs = ({str(x[2]) for x in per.get(func, [])} | {x[4] for x in certs.get(func, [])}
                      | {str(v[1]) for v in through.get(func, {}).values()})
            alloc_f = sorted(allocs)[0]
            asks = whole_asks(func, ins, base, per.get(func, []), certs.get(func, []), cand, heap, through.get(func))
            for k, _fi, _p, alts, held, pay in asks:
                writes.append((label, str(func), str(k),
                               ",".join(sorted({a[0] for a in alts})) or ("held" if held else "pay" if pay else "none")))
            cls = ask_class(asks)
            whole_line = None
            if not asks:
                whole_line = (f"  tryif (assert (keeps_others {alloc_f} ({heap}) tree) by (apply (writes_kept {alloc_f} "
                              f"({heap}) tree []); [vm_compute; reflexivity | exact (Forall_nil _)]))\n"
                              f"  then idtac \"WHOLE\" \"{func}\" \"kept\" else idtac \"WHOLE\" \"{func}\" \"not-covered\".\n")
                wholes.append((label, str(func), "0", "no-writes", f"F_{func}_0"))
            elif cls is None:
                wholes.append((label, str(func), str(len(asks)), "no-statement", "-"))
            else:
                with open(f"{d}/K_{func}.v", "w", encoding="utf-8") as f:
                    f.write(whole_file(func, alloc_f, heap, asks))
                # The same as ONE closed theorem about this function of this module.
                with open(f"{d}/T_{func}.v", "w", encoding="utf-8") as f:
                    f.write(theorem_file(func, alloc_f, heap, asks))
                # `asked-held`: some write of it is asked as a write into the header of what a
                # local holds (`keeps_but_held`); `asked`: none is (`keeps_others`).
                # `asked-given`: some write of it is asked as a write into the payload of the block
                # a local holds (`keeps_but_placed`, proofs/GuardBlocks.v).
                wholes.append((label, str(func), str(len(asks)),
                               {"pure": "asked", "held": "asked-held", "placed": "asked-given"}[cls], f"K_{func}"))
                if cls == "pure" and frontier is not None and alloc_f == frontier[0]:
                    pure_m.add(func)
                if cls == "held" and frontier is not None and alloc_f == frontier[0]:
                    held_m.add(func)
            for n, lo in enumerate(range(0, len(items), step)):
                name = f"F_{func}_{n}"
                out = [HEAD, f"From W Require Import M B_{func}.\n", OPEN,
                       "Definition tree : list node := tree_or_nil types imps funcs body.\n\n",
                       "Goal True.\n",
                       "  tryif (assert (tree_read types imps funcs body = true) by (vm_compute; reflexivity))\n"
                       f"  then idtac \"ADQ\" \"{func}\" \"read\" else idtac \"ADQ\" \"{func}\" \"unread\".\n",
                       "  tryif (assert (incb (poss tree) = true) by (vm_compute; reflexivity))\n"
                       f"  then idtac \"ADQ\" \"{func}\" \"apart\" else idtac \"ADQ\" \"{func}\" \"not-apart\".\n"]
                if n == 0 and whole_line:
                    out.append(whole_line)
                for what, item in items[lo:lo + step]:
                    if what == "rule":
                        rule, instr, a, p, alloc, check, also, local = item
                        rid += 1
                        if local is not None:
                            out.append(f"  tryif (assert (never_set tree {local} = true) by (vm_compute; reflexivity))\n"
                                       f"  then idtac \"BASE\" \"{func}\" \"r{rid}\" \"fixed\"\n"
                                       f"  else idtac \"BASE\" \"{func}\" \"r{rid}\" \"assigned\".\n")
                        same = f"idtac \"RULE\" \"{func}\" \"r{rid}\" \"same\""
                        if also:
                            same = (f"(tryif (assert ({also} = true) by (vm_compute; reflexivity))\n"
                                    f"              then {same}\n"
                                    f"              else idtac \"RULE\" \"{func}\" \"r{rid}\" \"not-made\")")
                        out.append(f"  tryif (assert ({check} = true) by (vm_compute; reflexivity))\n"
                                   f"  then (tryif (assert (same_at {alloc} (Z.to_nat {a}) (Z.to_nat {p}) tree body) by same_at_auto)\n"
                                   f"        then {same}\n"
                                   f"        else idtac \"RULE\" \"{func}\" \"r{rid}\" \"accepted\")\n"
                                   f"  else idtac \"RULE\" \"{func}\" \"r{rid}\" \"refused\".\n")
                        rules.append((label, str(func), f"r{rid}", rule, instr, a, p, name))
                        continue
                    at, first, alloc, raw, rest, _wr = item
                    if bytes(int(x) for x in raw) != m.bytes[ins[first].at:ins[at].end]:
                        sys.exit(f"{cut}: function {func} instruction {at}: the window is not the body's bytes")
                    a, p = ins[first].at - base, ins[at].at - base
                    # The two bytes as `Z.to_nat` of a binary number: written as unary numbers
                    # they were most of what a function's file held.
                    out.append(f"  let bs := constr:({lit(raw)}) in\n"
                               f"  let rs := constr:({lit(rest) if rest else '(@nil Z)'}) in\n"
                               f"  tryif (assert (same_reading {alloc} (Z.to_nat {a}) (Z.to_nat {p}) tree bs rs) by same_auto)\n"
                               f"  then (idtac \"ADQ\" \"{func}\" \"{at}\" \"same\";\n"
                               f"        let d := eval vm_compute in (now_of {alloc} bs rs) in\n"
                               f"        idtac \"ADQ\" \"{func}\" \"{at}\" \"now\" d)\n"
                               f"  else tryif (assert (tree_reading {alloc} (Z.to_nat {a}) (Z.to_nat {p}) tree = WBad) by (vm_compute; reflexivity))\n"
                               f"  then idtac \"ADQ\" \"{func}\" \"{at}\" \"unread\"\n"
                               f"  else idtac \"ADQ\" \"{func}\" \"{at}\" \"differs\".\n")
                    rows.append((label, str(func), str(at), str(a), str(p), name))
                out.append("  exact I.\nQed.\n")
                with open(f"{d}/{name}.v", "w", encoding="utf-8") as f:
                    f.write("".join(out))
                files += 1
            nfuncs += 1
        # What a set of the module's functions closed under its calls is chosen from
        # (proofs/GuardSet.v; closed_set.py chooses after the kernel answered). Every function
        # the reader reads is listed with what it calls. A member is a function whose every
        # writing instruction is judged with no local named (`T`: its T_<function>.v is asked
        # above) or one with no writing instruction (`N`: N_<function>.v, written here), that
        # has no call through a table and no `memory.grow`, and calls only the allocator or a
        # member. N files are written only for the functions of the largest such set THIS
        # script can see: a function outside it could be in no set the kernel is asked about.
        alloc_m = int(frontier[0]) if frontier is not None else None
        info = {}
        for k in range(len(m.bodies)):
            r = call_row(m, m.nimp + k)
            if r is not None:
                info[m.nimp + k] = r + (len(writers(r[0])),)
        #
        # The widest of the sets closed_set.py chooses among (proofs/GuardParts.v) may besides
        # hold a function whose theorem names locals, and its members may call an import or the
        # free routine (a premise at each such call). The free routine is PROPOSED here: a
        # function whose body is the bytes proofs/StructuralDecode.v lists; the kernel decides.
        free_m = {g for g, (ins_g, _c, _bad, _nw) in info.items()
                  if free_bytes is not None and m.bytes[ins_g[0].at:ins_g[-1].end] == free_bytes}
        member = {g for g, (_i, _c, bad, nw) in info.items()
                  if alloc_m is not None and g != alloc_m and g not in free_m and not bad
                  and (g in pure_m or g in held_m or nw == 0)}
        changed = True
        while changed:
            changed = False
            for g in sorted(member):
                if any(c != alloc_m and c >= m.nimp and c not in free_m and c not in member for c in info[g][1]):
                    member.discard(g)
                    changed = True
        for g in range(m.nimp):
            calls.append((label, str(g), "I", "-", heap, "-", "0", "0", ".".join(m.imports[g])))
        for g, (ins_g, callees, bad, nw) in sorted(info.items()):
            kind = "T" if g in pure_m else "w" if nw else "N" if g in member else "q"
            if kind == "N":
                if g not in per and g not in certs:
                    with open(f"{d}/B_{g}.v", "w", encoding="utf-8") as f:
                        f.write("From Stdlib Require Import ZArith List.\n" + OPEN
                                + f"Definition body : list Z := {lit(m.bytes[ins_g[0].at:ins_g[-1].end])}.\n")
                with open(f"{d}/N_{g}.v", "w", encoding="utf-8") as f:
                    f.write(quiet_file(g, alloc_m, heap))
            calls.append((label, str(g), kind, str(alloc_m) if alloc_m is not None else "-", heap,
                          ",".join(str(c) for c in callees) or "-", "1" if bad else "0", str(nw),
                          "F" if g in free_m else "-"))
    for name, table in (("index", rows), ("rules", rules), ("whole", wholes), ("writes", writes), ("calls", calls),
                        ("accesses", accs)):
        with open(f"{work}/{name}.tsv", "w", encoding="utf-8") as f:
            for r in table:
                f.write("\t".join(r) + "\n")
    by = collections.Counter(r[3] for r in rules)
    print(f"{len(rows)} path(s) and {len(rules)} access(es) of the three rules "
          f"(header {by['header']}, tag {by['tag']}, static {by['static']}) of {nfuncs} function(s) in "
          f"{len({r[0] for r in rows} | {r[0] for r in rules})} module(s), asked in {files} file(s) of at most {PER} statements")
    wc = collections.Counter(r[3] for r in wholes)
    print(f"whole functions: {wc['asked']} asked about in a file of their own (every write of theirs has a statement "
          f"to ask), {wc['asked-held']} more with a write into the header of what a local holds, {wc['asked-given']} "
          f"more with a write into the payload of the block a local holds, {wc['no-writes']} "
          f"with no writing instruction asked in their first file, {wc['no-statement']} not asked (a write no "
          f"statement is asked of)")
    cc = collections.Counter(r[2] for r in calls)
    print(f"sets closed under calls: of {len(calls) - cc['I']} function(s) read, {cc['T']} with every write asked with no local "
          f"named, {cc['N']} with no writing instruction asked as members (N files), {cc['q']} with none not asked "
          f"(they call outside any set), {cc['w']} with a write and no such theorem asked")


if __name__ == "__main__":
    main()
