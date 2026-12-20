#!/usr/bin/env python3
"""#1423 stage 1 / #1827 — measure the single-leg stdlib surface WITH THE
RENDERER'S EYES, over the WHOLE public surface: for every public stdlib fn
(the compiler's own module interface, `almide query interface <mod> --json` — the
source the docs/stdlib signature indexes are generated from), synthesize a
minimal well-typed call and attempt the leg's build (or run). Record
ok | wall | unprobed | error.

Name-diffs over self_host_registry.rs over-report (~199 false rows — linkage
is multi-mechanism); this probe cannot: it asks the one authority, the
renderer itself.

Enumeration (#1827): the `### \\`mod.fn(...)\\`` prose headings of
docs/stdlib/*.md covered 391 of the ~970 public fns — everything without its
own heading (the bytes width family, matrix, the sized-numeric modules,
`string.split_once`, `result.filter`, …) was never probed, never compared,
and the "declared == measured" agreement was over 43 % of the surface. The
interface JSON is complete by construction (it IS the surface), carries the
tuple element types the markdown index flattens to `()`, and flags effect
and deprecated fns. Every fn of every registered module is enumerated; a fn
the synthesizer cannot build a probe program for is an ERROR line and a
non-zero exit — never a silent skip.

The sweep is per-LEG (--leg, #1710 increment 2's vocabulary):
  structural   ALMIDE_WASM_SKIP_STOCK_AUDIT=1 build — the emitter frontier.
  stock-p1     default `build --target wasm` (reroute included) — walls
               mean no build path serves the fn (the E081 set).
               (--default-routing is the legacy alias.)
  embedded     `run --target wasm` through the embedded host — service
               measured by EXECUTION: a run that reaches the host and is
               answered (even with a runtime err like a missing file) is
               service; a build wall or an `unknown ... op` host reply is
               not.

Output (stdout): one line per fn — `status<TAB>module.fn<TAB>detail`.
  ok        lowered and emitted (embedded: executed and answered)
  wall      the leg refused (detail = the leg's own first error line)
  unprobed  the leg walled on an ARGUMENT CONSTRUCTOR the probe injected
            (detail names it), so the fn under probe was never reached —
            the honesty bucket for values that only exist through another
            fn (a SafeHtml from html.empty). Claimed neither way; the gate
            holds it under
            a per-leg ceiling so it can never grow silently.
  error     the probe could not synthesize a well-typed minimal call
            (detail = why). Fails the probe (exit 1) and the gate: the
            synthesizer is the thing to fix, never the enumeration.
"""
import json
import multiprocessing
import os
import re
import subprocess
import sys
import shutil
import tempfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
ALMIDE = os.environ.get("ALMIDE", os.path.join(ROOT, "target/release/almide"))
DOCDIR = os.path.join(ROOT, "docs/stdlib")
# The module tables: the ones generated from the modules' `// @module` lines
# (#5148) and the auto-import lists.
REGISTRY = [os.path.join(ROOT, "crates/almide-types/src", p) for p in ("generated/modules.rs", "stdlib_info.rs")]


def _registry_source() -> str:
    return "\n".join(open(p, encoding="utf-8").read() for p in REGISTRY)

LEGS = ("structural", "stock-p1", "embedded")

def _registry_list(const: str) -> list:
    """The names of a `pub const <const>: &[&str]` in the registry, re-read
    so the probe holds no copy that can drift."""
    src = _registry_source()
    m = re.search(rf"pub const {const}[^=]*= &\[(.*?)\];", src, re.S)
    return re.findall(r'"([a-z0-9_]+)"', re.sub(r"//[^\n]*", "", m.group(1)))


# Modules that need an explicit import: every registered module outside the
# auto-import surface (TIER1_ALWAYS_ACCESSIBLE + AUTO_IMPORT_BUNDLED), the one
# list the resolver reads. A hand-kept set here missed every module added
# after it (`secret`).
EXPLICIT_IMPORT = (set(_registry_list("STDLIB_MODULES")) | set(_registry_list("BUNDLED_MODULES"))) - (
    set(_registry_list("TIER1_ALWAYS_ACCESSIBLE")) | set(_registry_list("AUTO_IMPORT_BUNDLED"))
)
# docs/stdlib pages that document CHECKER surface (clock constructors), not
# a module interface — tools/gen-stdlib-doc-index.py's own exclusion — and the
# generated index page README.md.
DOC_EXCLUDED = {"compute", "duration", "README"}
# Registered modules with no public page by design: the v1 primitive floor.
INTERNAL_MODULES = {"prim"}

SIZED_INTS = {"Int8", "Int16", "Int32", "Int64", "UInt8", "UInt16", "UInt32", "UInt64"}
SIZED_FLOATS = {"Float32", "Float64"}
# Error-slot type variables resolve to String so `!` propagation types;
# every other type variable resolves to Int.
STRING_TVARS = {"E", "F"}

# Cells the interface JSON renders as `{"kind": "unknown"}` — types its
# emitter does not model (the Never return). Keyed "mod.fn" -> {param name | "return": type node}. A NEW
# unknown cell outside this table is an ERROR line, never a guess.
NEVER = {"kind": "never"}
UNMODELED = {
    "process.exit": {"return": NEVER},
}

# Nominal runtime types with no `types` entry in the interface JSON: the
# constructor expression, the stdlib fn it calls (recorded as an INJECTED
# constructor — a wall naming it is `unprobed`, not the probed fn's wall),
# and the module to import.
NOMINAL = {
    "Value": ("value.int(0)", "value.int", None),
    # value's path (R-value, wave 4A): built from `value.root()` by key/index.
    "Path": ("value.root()", "value.root", None),
    "Rng": ("random.seeded(1)", "random.seeded", "random"),
    # Bytes 2.0 (#5509): a Buf is made by `bytes.buf` (zeroed, owned); a
    # parameter that takes a Span lends a Bytes, so a Bytes value is one.
    "Buf": ("bytes.buf(4)", "bytes.buf", None),
    "Mem": ("mem.reserve(1)", "mem.reserve", "mem"),
    "Span": ("bytes.zeros(4)", "bytes.zeros", None),
    # A width form: an array read has no one-byte form (U8, the first case,
    # is refused there by E139), so a two-byte form serves every caller.
    "IntForm": ("U16Le", "bytes.U16Le", None),
    "FloatForm": ("F32Le", "bytes.F32Le", None),
    # A capability root over the probe's own working directory.
    "FsRoot": ('fs.open_root(".")!', "fs.open_root", "fs"),
    "SafeHtml": ("html.empty()", "html.empty", "html"),
    # A typed response body (ADR-0032): only `http.typed` makes one.
    "TypedBody": ('http.typed("text/csv", bytes.from_string("x"))', "http.typed", "http"),
    "HttpResponse": ('http.response(200, "x")', "http.response", "http"),
    # The call handle (#2631): only `http.start` makes one.
    "HttpCall": ('http.start(http.new_request("GET", "http://127.0.0.1:1/", "", []), { total_ms: 1, idle_ms: 0 })!', "http.start", "http"),
    # A route is built with `http.route` — its record fields are the parsed
    # pattern, never written by hand (#2588).
    "HttpRoute": ('http.route("/", (_r) => http.response(200, "x"))', "http.route", "http"),
    # The stream handles (R-io-05): only io's three constructors make one.
    "Stdin": ("io.stdin()!", "io.stdin", "io"),
    "Stdout": ("io.stdout()!", "io.stdout", "io"),
    "Stderr": ("io.stderr()!", "io.stderr", "io"),
    # The opaque socket and descriptor handles: only their opening calls make one.
    # A CLOSED listener: an open one would block `tcp_accept` forever, where a
    # closed one answers its err at once (an answered err is service).
    "TcpListener": ('{ let l = net.tcp_listen("127.0.0.1", 0)!\n  io.close(l)!\n  l }', "net.tcp_listen", "net,io"),
    "TcpStream": ('net.tcp_connect("127.0.0.1", 1)!', "net.tcp_connect", "net"),
    # A CLOSED udp socket too (#4306): an open one would block
    # `udp_recv_from` forever; a closed one answers its err at once.
    "UdpSocket": ('{ let u = net.udp_bind("127.0.0.1", 0)!\n  io.close(u)!\n  u }', "net.udp_bind", "net,io"),
    "IpAddr": ('net.parse_ip("127.0.0.1")!', "net.parse_ip", "net"),
    "Fd": ("unix.shm_create(8)!", "unix.shm_create", "unix"),
    "Uuid": ('uuid.parse("00000000-0000-0000-0000-000000000000")!', "uuid.parse", "uuid"),
    # An opaque wrapper: only `secret.new` makes one.
    "Secret": ("secret.new({0})", "secret.new", "secret"),
    # The opaque collections (#4256): built through their list constructor.
    "Deque": ("deque.from_list([{0}])", "deque.from_list", None),
    "Heap": ("heap.from_list([{0}])", "heap.from_list", None),
    "ProcessChild": ('process.start(process.ProcessCommand { cmd: "true", args: [] })!', "process.start", "process"),
    # ADR-0040: a store handle is opaque; only `kv.store` / `kv.secrets`
    # (a literal name, E123) make one.
    "KvStore": ('kv.store("probe")', "kv.store", "kv"),
    "KvSecrets": ('kv.secrets("probe")', "kv.secrets", "kv"),
    # ADR-0031: a writable Region is a fresh allocation; only `ffi.alloc`
    # (and the read-only `ffi.region` over a Bytes) makes one.
    "Region": ("ffi.alloc(8)!", "ffi.alloc", "ffi"),
}
BYTES8 = "bytes.from_list([0, 0, 0, 0, 0, 0, 0, 0])"


class Unsynth(Exception):
    """The synthesizer has no expression for this type."""


class Ctx:
    """Per-program synthesis state: imports, hoisted typed leaves, and the
    stdlib constructors the probe itself injected."""

    def __init__(self):
        self.imports = set()
        self.hoists = []
        self.ctors = set()
        self.n = 0

    def hoist(self, ty: str, expr: str) -> str:
        name = f"h{self.n}"
        self.n += 1
        self.hoists.append(f"let {name}: {ty} = {expr}")
        return name


# Type variables pinned for the current synthesis (variant 6): a generic the
# call's arguments cannot fix — it appears only in the return — is given an
# input record that derives Decode, the one bound a return-only stdlib
# generic carries (`http.decode_json[T: Decode]`); left open it would default
# to Int, which conforms to nothing.
PINNED: dict = {}
PROBE_INPUT = "ProbeIn"
PROBE_INPUT_DECL = f"type {PROBE_INPUT}: Decode = {{ n: Int }}\n"


def tvar(name: str) -> dict:
    if name in PINNED:
        return {"kind": "named", "name": PINNED[name]}
    return {"kind": "string"} if name in STRING_TVARS else {"kind": "int"}


def return_only_generics(f: dict, params, ret) -> list:
    """The fn's generics no parameter mentions but its return does."""
    def mentions(t, g):
        if t.get("kind") == "type_var":
            return t.get("name") == g
        subs = [t[k] for k in ("inner", "ok", "err", "key", "value", "return") if k in t]
        subs += t.get("params", []) + t.get("elements", []) + t.get("args", [])
        return any(mentions(x, g) for x in subs)
    return [g for g in f.get("generics", []) if mentions(ret, g) and not any(mentions(t, g) for _, t in params)]


def render(t: dict) -> str:
    """Almide type syntax for a type node, type variables resolved."""
    k = t.get("kind")
    if k == "literal": return "String"
    if k == "int": return "Int"
    if k == "float": return "Float"
    if k == "string": return "String"
    if k == "bool": return "Bool"
    if k == "unit": return "Unit"
    if k == "bytes": return "Bytes"
    if k == "matrix": return "Matrix"
    if k == "value": return "Value"
    if k == "type_var": return render(tvar(t["name"]))
    if k == "list": return f"List[{render(t['inner'])}]"
    if k == "option": return f"Option[{render(t['inner'])}]"
    if k == "set": return f"Set[{render(t['inner'])}]"
    if k == "result": return f"Result[{render(t['ok'])}, {render(t['err'])}]"
    if k == "map": return f"Map[{render(t['key'])}, {render(t['value'])}]"
    if k == "tuple": return "(" + ", ".join(render(e) for e in t["elements"]) + ")"
    if k == "fn":
        return "(" + ", ".join(render(p) for p in t.get("params", [])) + f") -> {render(t['return'])}"
    if k == "named":
        args = t.get("args", [])
        return t["name"] + (f"[{', '.join(render(a) for a in args)}]" if args else "")
    raise Unsynth(f"no type syntax for kind={k}")


def has_tvar(t: dict) -> bool:
    if t.get("kind") == "type_var":
        return True
    for key in ("inner", "ok", "err", "key", "value", "return"):
        if key in t and has_tvar(t[key]):
            return True
    return any(has_tvar(x) for x in t.get("params", []) + t.get("elements", []) + t.get("args", []))


def dummy(t: dict, ctx: Ctx, types: dict) -> str:
    """A minimal well-typed expression for a type node, or raise Unsynth."""
    k = t.get("kind")
    if k == "literal": return t["expr"]
    if k == "int": return "0"
    if k == "float": return "0.0"
    if k == "string": return '"x"'
    if k == "bool": return "true"
    if k == "unit": return "()"
    if k == "value": return NOMINAL["Value"][0]
    if k == "bytes":
        ctx.ctors.add("bytes.from_list")
        return BYTES8
    if k == "matrix":
        ctx.ctors.add("matrix.zeros")
        return "matrix.zeros(1, 1)"
    if k == "type_var":
        return dummy(tvar(t["name"]), ctx, types)
    if k == "list":
        return f"[{dummy(t['inner'], ctx, types)}]"
    if k == "option":
        return f"some({dummy(t['inner'], ctx, types)})"
    if k == "set":
        ctx.ctors.add("set.from_list")
        return f"set.from_list([{dummy(t['inner'], ctx, types)}])"
    if k == "result":
        # Hoisted with its full annotation so the error slot is pinned
        # (a bare `ok(0)` leaves E free and the call ill-typed).
        return ctx.hoist(render(t), f"ok({dummy(t['ok'], ctx, types)})")
    if k == "map":
        return f"[{dummy(t['key'], ctx, types)}: {dummy(t['value'], ctx, types)}]"
    if k == "tuple":
        return "(" + ", ".join(dummy(e, ctx, types) for e in t["elements"]) + ")"
    if k == "fn":
        names = [f"_p{i}" for i in range(len(t.get("params", [])))]
        ret = t["return"]
        # A Result the lambda RETURNS is built inline: the slot's declared
        # type pins its error type, and a hoisted leaf would make the lambda
        # capture a heap value — a capture the probe injected, not the fn
        # under probe (#2588: `http.wrap`'s handler argument).
        body = f"ok({dummy(ret['ok'], ctx, types)})" if ret.get("kind") == "result" else dummy(ret, ctx, types)
        return f"({', '.join(names)}) => {body}"
    if k == "named":
        name = t["name"]
        if name in SIZED_INTS:
            return ctx.hoist(name, "0")
        if name in SIZED_FLOATS:
            return ctx.hoist(name, "0.0")
        if name == "HttpRequest":
            # #2588: a request is built in code — no http.serve handler (and
            # no listener the legs cannot bind) stands between the probe and
            # the accessor it measures.
            ctx.imports.add("http")
            ctx.ctors.add("http.new_request")
            return 'http.new_request("GET", "/", "", [])'
        # A record's own type parameter (`Heap[A]`'s `slots: List[(A, Int)]`)
        # reaches the synthesizer as a bare named type: it is a type
        # variable, measured at Int like every other unpinned one.
        if len(name) == 1 and name.isupper() and name not in types:
            return "0"
        if name in NOMINAL:
            expr, ctor, imp = NOMINAL[name]
            ctx.ctors.add(ctor)
            for m in (imp or "").split(","):
                if m:
                    ctx.imports.add(m)
            # A generic opaque type is built at its own type argument
            # (`Secret[Bytes]` is `secret.new(<bytes>)`), Int when unapplied.
            if "{0}" in expr:
                args = t.get("args") or []
                expr = expr.replace("{0}", dummy(args[0], ctx, types) if args else "0")
            return expr
        if name in types:
            mod, kind = types[name]
            if mod in EXPLICIT_IMPORT:
                ctx.imports.add(mod)
            if kind.get("kind") == "record":
                fields = ", ".join(
                    f"{f['name']}: {dummy(f['type'], ctx, types)}" for f in kind["fields"]
                )
                return f"{name} {{ {fields} }}"
            if kind.get("kind") == "variant":
                for case in kind.get("cases", []):
                    if not case.get("fields") and not case.get("payload") and not case.get("args"):
                        return case["name"]
                raise Unsynth(f"variant {name} has no payload-less case")
            # The interface keeps a transparent alias's name where the source
            # wrote it (`handler: HttpHandler`); a value of it is a value of
            # its target.
            if kind.get("kind") == "alias":
                return dummy(kind["target"], ctx, types)
            raise Unsynth(f"type {name} of kind {kind.get('kind')}")
        raise Unsynth(f"nominal type {name} has no known constructor")
    raise Unsynth(f"type kind={k}")


def parse_registry():
    """The module names the compiler registers (STDLIB_MODULES ∪ BUNDLED_MODULES)."""
    src = _registry_source()
    names = set()
    for const in ("STDLIB_MODULES", "BUNDLED_MODULES"):
        m = re.search(rf"pub const {const}: &\[&str\] = &\[(.*?)\];", src, re.S)
        if not m:
            raise SystemExit(f"::error::{REGISTRY}: cannot find {const}")
        body = re.sub(r"//[^\n]*", "", m.group(1))
        names.update(re.findall(r'"([a-z0-9_]+)"', body))
    return names - INTERNAL_MODULES


def enumerate_surface():
    """Every public fn of every module: [(mod, fn-record)], plus the
    cross-module nominal type table {name: (module, kind)}."""
    docs = {n[:-3] for n in os.listdir(DOCDIR) if n.endswith(".md")} - DOC_EXCLUDED
    registry = parse_registry()
    missing = sorted(registry - docs)
    if missing:
        # A registered module without a page would otherwise vanish from
        # the sweep — the #1827 shape, one level up.
        raise SystemExit(f"::error::registered stdlib modules without a docs/stdlib page: {', '.join(missing)}")
    sigs, types = [], {}
    for mod in sorted(docs):
        r = subprocess.run([ALMIDE, "query", "interface", mod, "--json"], capture_output=True, text=True, cwd=ROOT)
        if r.returncode != 0 or not r.stdout.strip():
            raise SystemExit(f"::error::`almide query interface {mod} --json` failed:\n{r.stderr.strip()}")
        iface = json.loads(r.stdout)["result"]  # the --json envelope's payload
        for t in iface.get("types", []):
            types[t["name"]] = (mod, t["kind"])
        for f in iface.get("functions", []):
            # __-prefixed fns are INTERNAL carriers (ADR-0006 D3) — not surface.
            if not f["name"].startswith("__"):
                sigs.append((mod, f))
    return sigs, types


# Protocol-bounded type variables (`[H: Read]`, `[M: HttpMessage]`): the
# interface JSON names the variable but not its bound, so the probe pins each
# to one conformer. Keyed "mod.fn" -> {variable: type node}.
STDIN = {"kind": "named", "name": "Stdin"}
STDOUT = {"kind": "named", "name": "Stdout"}
TCP_LISTENER = {"kind": "named", "name": "TcpListener"}
HTTP_RESPONSE = {"kind": "named", "name": "HttpResponse"}
BOUNDED_TVARS = {
    "io.read": {"H": STDIN},
    "io.read_exact": {"H": STDIN},
    "io.read_to_end": {"H": STDIN},
    "io.write": {"H": STDOUT},
    "io.close": {"H": TCP_LISTENER},
    **{f"http.{n}": {"M": HTTP_RESPONSE} for n in (
        "header", "header_values", "headers", "body", "body_bytes",
        "set_header", "set_body", "set_body_bytes")},
    # list.join[T: Text]: String is the conformer a probe can print.
    "list.join": {"T": {"kind": "string"}},
    # A response body (`[B: Body]`, ADR-0032): String is a Body.
    **{f"http.{n}": {"B": {"kind": "string"}} for n in ("response", "with_headers", "with_body")},
}

# Parameters whose String must be a literal of a checked shape (the checker
# reads it at compile time), so the probe's `"x"` would be a type error, not
# the leg's wall. Keyed "mod.fn" -> {param: source literal}.
CHECKED_LITERALS = {
    # http.typed's media type is checked as `type/subtype` (E117).
    "http.typed": {"media_type": '"text/csv"'},
}


def pin_tvars(t, table):
    """t with each type variable named in table replaced by its conformer."""
    if not table or not isinstance(t, dict):
        return t
    if t.get("kind") == "type_var" and t.get("name") in table:
        return table[t["name"]]
    out = dict(t)
    for key in ("inner", "ok", "err", "key", "value", "return"):
        if key in out:
            out[key] = pin_tvars(out[key], table)
    for key in ("params", "elements", "args"):
        if key in out:
            out[key] = [pin_tvars(x, table) for x in out[key]]
    return out


def resolve_unknowns(mod, f):
    """Substitute the UNMODELED table into a fn record; raise on a new cell."""
    key = f"{mod}.{f['name']}"
    table = UNMODELED.get(key, {})
    bounded = BOUNDED_TVARS.get(key, {})
    f = dict(f, params=[dict(p, type=pin_tvars(p["type"], bounded)) for p in f.get("params", [])],
             **({"return": pin_tvars(f["return"], bounded)} if "return" in f else {}))
    params = []
    for p in f.get("params", []):
        t = p["type"]
        if t.get("kind") == "unknown":
            if p["name"] not in table:
                raise Unsynth(f"param {p['name']}: interface JSON kind=unknown, not in UNMODELED")
            t = table[p["name"]]
        if p["name"] in CHECKED_LITERALS.get(key, {}):
            t = {"kind": "literal", "expr": CHECKED_LITERALS[key][p["name"]]}
        params.append((p["name"], t))
    ret = f.get("return", {"kind": "unit"})
    if ret.get("kind") == "unknown":
        if "return" not in table:
            raise Unsynth("return: interface JSON kind=unknown, not in UNMODELED")
        ret = table["return"]
    # The interface JSON names `Never` since #1834 (it was kind=unknown,
    # resolved through UNMODELED); a Never return is the statement-position
    # shape (`process.exit(0)!`), never a bound value.
    if ret.get("kind") == "named" and ret.get("name") == "Never":
        ret = NEVER
    return params, ret


def synth(mod, f, params, ret, types, variant, shape=0):
    if variant != 6:
        return _synth(mod, f, params, ret, types, variant, shape)
    pinned = return_only_generics(f, params, ret)
    if not pinned:
        return None, "no-return-only-generic"
    PINNED.clear()
    PINNED.update({g: PROBE_INPUT for g in pinned})
    try:
        prog, ctx = _synth(mod, f, params, ret, types, 0, shape)
    finally:
        PINNED.clear()
    if prog is None:
        return prog, ctx
    targs = ", ".join(PROBE_INPUT if g in pinned else render(tvar(g)) for g in f.get("generics", []))
    prog = prog.replace(f"{mod}.{f['name']}(", f"{mod}.{f['name']}[{targs}](", 1)
    head, sep, rest = prog.partition("effect fn main()")
    return f"{head}{PROBE_INPUT_DECL}\n{sep}{rest}", ctx


def _synth(mod, f, params, ret, types, variant, shape=0):
    """A minimal program calling module.fn once, or (None, why).

    variant 0: plain args, discarded bind.
    variant 1: FIRST arg bound as a `var` (mut-param fns, E032).
    variant 2: the bind annotated with the resolved return type (generic-
               empty producers, E018: `map.new`, `set.new`,
               `list.with_capacity`) — only for returns carrying a type
               variable.
    variant 3: EVERY arg hoisted into a `var` and passed by name — the
               reachability sweep's repertoire (a var-bound callback
               lowers where the inline lambda walls: the fs.for_each_line
               lesson, where the weaker shape produced a false
               wasm-unavailable row and E081 blocked a working fn).
    variant 4: hoisted args AND the call as the FINAL statement (no
               trailing print) — the same lesson's second half: the
               postlude itself walls some shapes.
    variant 5: `http.serve` alone — the call as main's ONLY statement, its
               args inline. The stock build serves http.serve only from a
               serve-shaped main (#2659, C-375: the artifact is a
               wasi:http/handler@0.3.0 export, where main is not run), so
               the opening print of every other variant walls it there by
               the shape rule, not by the fn.
    variant 6: (built by `synth`) variant 0 with every return-only generic
               pinned by an explicit type argument to a declared
               `ProbeIn: Decode` record — `http.decode_json[T: Decode]`
               left open defaults T to Int, which has no Decode.

    Tuple-shaped returns are CONSUMED the way real code consumes them,
    through a `shape` ladder of their own (every variant tries each):
    a tuple — `let (a, b) = …`, then the discard; an Option of a tuple
    (the string.split_once shape of #1827) — `match … { some((a, b)) =>
    … }`, then `let (a, b) = … ?? (…)`, then the discard. The ladder
    exists because the incumbent walls the call-bearing match ARMS while
    serving the fn (the `??` and discard forms build and run) — a
    consumption-shape wall must not become the fn's row (the process.exit
    lesson again). Shapes beyond the return's ladder return (None, why).
    """
    ctx = Ctx()
    args = [dummy(t, ctx, types) for _, t in params]
    if variant == 5:
        if (mod, f["name"]) != ("http", "serve") or ctx.hoists:
            return None, "not-the-serve-export"
        bang = "!" if f.get("effect") else ""
        imp = "".join(f"import {m}\n" for m in sorted(ctx.imports | {mod}))
        return f"{imp}\neffect fn main() -> Unit = {mod}.serve({', '.join(args)}){bang}\n", ctx
    # A hoisted `var` carries the param's type: an un-annotated rebinding
    # of a Result value is E041 (ADR-0008), and the annotation is what
    # keeps a nested `Result[Result[A, E], E]` argument at its full depth.
    tys = [render(t) for _, t in params]
    prelude = ""
    if variant == 1:
        if not args:
            return None, "no-first-arg"
        prelude = f"  var subj: {tys[0]} = {args[0]}\n"
        args = ["subj"] + args[1:]
    elif variant in (3, 4):
        if not args:
            return None, "no-args"
        prelude = "".join(f"  var a{i}: {tys[i]} = {a}\n" for i, a in enumerate(args))
        args = [f"a{i}" for i in range(len(args))]
    call = f"{mod}.{f['name']}({', '.join(args)})"
    # An effect fn (and a Result-returning one) propagates; Unit- and
    # Never-returning fns sit in STATEMENT position (a bare Unit call is
    # legal and matches real usage); everything else binds discarded. The
    # probe body opens with a print so the call sits MID-BODY — a
    # single-call main measures the renderer's minimal-program shape
    # support, not the fn (the process.exit lesson: the fn was served,
    # the one-statement main was not, and the conflated wall row broke
    # real programs through E081).
    rk = ret.get("kind")
    bang = "!" if (f.get("effect") or rk == "result") else ""
    is_unit = rk in ("unit", "never")
    # What the bind receives: `!` strips one layer — the Result's ok
    # payload, or (an effect fn declared `-> Option[A]`) the Option's
    # inner, a none propagating as the error.
    payload = ret
    if bang and rk == "result":
        payload = ret["ok"]
    elif bang and rk == "option":
        payload = ret["inner"]
    pk = payload.get("kind")
    opt_tuple = pk == "option" and payload["inner"].get("kind") == "tuple"
    shapes = ["default"]
    if variant == 2 or is_unit:
        pass
    elif pk == "tuple":
        shapes = ["destructure", "discard"]
    elif opt_tuple:
        shapes = ["match", "coalesce", "discard"]
    if shape >= len(shapes):
        return None, "no-such-shape"
    how = shapes[shape]
    if variant == 2:
        if not has_tvar(ret):
            return None, "no-generic-ret"
        stmt = f"let _r: {render(payload)} = {call}{bang}"
    elif is_unit:
        stmt = f"{call}{bang}"
    elif how == "destructure":
        names = ", ".join(f"_t{i}" for i in range(len(payload["elements"])))
        stmt = f"let ({names}) = {call}{bang}"
    elif how == "match":
        names = ", ".join(f"_t{i}" for i in range(len(payload["inner"]["elements"])))
        stmt = (f"match {call}{bang} {{\n    some(({names})) => println(\"s\"),\n"
                f"    none => println(\"n\"),\n  }}")
    elif how == "coalesce":
        names = ", ".join(f"_t{i}" for i in range(len(payload["inner"]["elements"])))
        stmt = f"let ({names}) = {call}{bang} ?? {dummy(payload['inner'], ctx, types)}"
    else:
        stmt = f"let _ = {call}{bang}"
    hoists = "".join(f"  {h}\n" for h in ctx.hoists)
    # Every program opens with a print: the call sits mid-body, and on the
    # embedded leg the printed line is the proof the build succeeded and
    # execution began (variant 4 keeps the call FINAL — no trailing print).
    body = f"  println(\"pre\")\n{hoists}{prelude}  {stmt}"
    if variant != 4:
        body = f"{body}\n  println(\"p\")"
    if mod in EXPLICIT_IMPORT:
        ctx.imports.add(mod)
    # The raw-pointer `bytes` spellings sit outside the memory-safety
    # guarantee: a file calling one must `import ffi` (E100).
    if any(f"bytes.{p}(" in body for p in ("as_ptr", "as_mut_ptr", "data_ptr", "copy_to_ptr", "from_raw_ptr")):
        ctx.imports.add("ffi")
    imp = "".join(f"import {m}\n" for m in sorted(ctx.imports))
    imp = imp + "\n" if imp else ""
    return f"{imp}effect fn main() -> Unit = {{\n{body}\n}}\n", ctx


GENERIC_WALL = "this program shape is not yet supported"


def first_error_line(text: str) -> str:
    """The leg's own verdict line: the first `error`/`wall` line, else the
    first non-empty one (a deprecation WARNING must never pose as the
    wall). The incumbent's generic wall headline carries its reason on
    the NEXT line (`main is outside the MIR-lowering subset: …`) — that
    line is the verdict, so it is joined in."""
    lines = [l for l in text.splitlines() if l.strip()]
    for i, l in enumerate(lines):
        if l.startswith("error") or l.startswith("wall"):
            if GENERIC_WALL in l and i + 1 < len(lines):
                return f"{l} — {lines[i + 1].strip()}"
            return l
    return lines[0] if lines else "?"


def names_injected_ctor(detail: str, ctors) -> str:
    """The injected constructor a wall detail names, if any."""
    for c in sorted(ctors):
        if re.search(rf"(?<![A-Za-z0-9_.]){re.escape(c)}(?![A-Za-z0-9_])", detail):
            return c
    return ""


def run_serve_probe(prog: str, src: str, tmp: str, env: dict):
    """The embedded leg SERVES `http.serve` (#2650): the probe program never
    returns, so service is measured the way a client sees it — bind a free
    port, send one request, and take an HTTP answer (any status: a handler
    err is the host's 500 ANSWER) as ok. A process that ends first (a build
    wall, a trap) is judged from its output as usual."""
    import socket
    import time

    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        port = s.getsockname()[1]
    with open(src, "w") as fh:
        fh.write(prog.replace("http.serve(0,", f"http.serve({port},"))
    cmd = [ALMIDE, "run", src, "--target", "wasm"]
    p = subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True,
                         env=env, cwd=tmp, stdin=subprocess.DEVNULL, start_new_session=True)
    deadline = time.monotonic() + 120
    try:
        while time.monotonic() < deadline:
            if p.poll() is not None:
                out, err = p.communicate()
                return subprocess.CompletedProcess(cmd, p.returncode, out, err)
            try:
                with socket.create_connection(("127.0.0.1", port), timeout=30) as c:
                    c.sendall(b"GET /probe HTTP/1.1\r\nHost: probe\r\n\r\n")
                    got = c.recv(64)
            except OSError:
                time.sleep(0.1)
                continue
            if got.startswith(b"HTTP/1.1 "):
                return subprocess.CompletedProcess(cmd, 0, "pre\n", "")
            time.sleep(0.1)
        raise subprocess.TimeoutExpired(cmd, 120)
    finally:
        if p.poll() is None:
            os.killpg(p.pid, 9)
            p.communicate()


SECOND_MEMORY_DECLINE = "mem:second-memory"


def only_second_memory_incomplete(r) -> bool:
    """A refusal whose sole cause is an INCOMPLETE certificate in which every
    uncertified function declines for the program's second memory (a `Mem`,
    #5509 stage 4): the flag build serves it."""
    text = r.stderr + r.stdout
    if "certificate INCOMPLETE" not in text:
        return False
    reasons = [l.split(": ", 1)[1].strip() for l in text.splitlines() if l.strip().startswith("UNCERTIFIED") and ": " in l]
    return bool(reasons) and all(x == SECOND_MEMORY_DECLINE for x in reasons)


def run_probe(prog: str, leg: str, tmp: str, env: dict):
    r = run_probe_once(prog, leg, tmp, env, [])
    if r.returncode != 0 and only_second_memory_incomplete(r):
        r = run_probe_once(prog, leg, tmp, env, ["--allow-incomplete-verification"])
    return r


def run_probe_once(prog: str, leg: str, tmp: str, env: dict, flags: list):
    src = os.path.join(tmp, "probe.almd")
    with open(src, "w") as fh:
        fh.write(prog)
    if leg == "embedded" and "http.serve(0," in prog:
        return run_serve_probe(prog, src, tmp, env)
    if leg == "embedded":
        return subprocess.run(
            [ALMIDE, "run", src, "--target", "wasm", *flags],
            capture_output=True, text=True, env=env, cwd=tmp,
            stdin=subprocess.DEVNULL, timeout=120,
        )
    out = os.path.join(tmp, "probe.wasm")
    r = subprocess.run(
        [ALMIDE, "build", src, "--target", "wasm", "-o", out, *flags],
        capture_output=True, text=True, env=env, cwd=tmp,
    )
    # A host capability (#2589, ADR-0025): the build succeeds, but the stock
    # artifact imports a PRIVATE `almide:*` interface that a stock runtime
    # refuses at load. That is a wall on the stock-p1 leg, by the leg's own
    # meaning (what a stock runtime runs), with the import as its reason.
    if leg == "stock-p1" and r.returncode == 0:
        private = private_imports(out)
        if private:
            r = subprocess.CompletedProcess(
                r.args, 1, r.stdout,
                f"host-capability: the artifact imports {', '.join(private)}\n" + r.stderr,
            )
    return r


def private_imports(path: str) -> list:
    """The `almide:*` import modules of a core wasm module (the import
    section, read directly — no tool dependency)."""
    try:
        with open(path, "rb") as fh:
            b = fh.read()
    except OSError:
        return []
    if b[:4] != b"\0asm":
        return []

    def leb(i):
        n, shift = 0, 0
        while True:
            byte = b[i]
            i += 1
            n |= (byte & 0x7F) << shift
            shift += 7
            if byte < 0x80:
                return n, i

    def name(i):
        n, i = leb(i)
        return b[i:i + n].decode("utf-8", "replace"), i + n

    i, found = 8, []
    while i < len(b):
        sid = b[i]
        size, i = leb(i + 1)
        end = i + size
        if sid == 2:
            count, j = leb(i)
            for _ in range(count):
                mod, j = name(j)
                _, j = name(j)
                kind = b[j]
                j += 1
                if kind == 0:  # func: type index
                    _, j = leb(j)
                elif kind == 1:  # table: reftype + limits
                    j += 1
                    flags = b[j]
                    _, j = leb(j + 1)
                    if flags & 1:
                        _, j = leb(j)
                elif kind == 2:  # memory: limits
                    flags = b[j]
                    _, j = leb(j + 1)
                    if flags & 1:
                        _, j = leb(j)
                else:  # global: valtype + mut
                    j += 2
                if mod.startswith("almide:") and mod not in found:
                    found.append(mod)
            break
        i = end
    return found


# A fn callable only directly in a test block (E099 elsewhere), probed as a
# test file through the wasm test lane instead of a program with a `main`:
# the probe each leg would otherwise build is ill-typed by design.
TEST_ONLY_PROBES = {
    # ADR-0029: the closure runs in a fresh instance, which the embedded host
    # starts and a stock runtime cannot (the stock runner's declared limit).
    "testing.assert_aborts": 'import testing\n\ntest "probe" {\n  testing.assert_aborts("PANIC: probe", () => panic("probe"))\n}\n',
}


def measure_test_only(prog: str, leg: str, tmp: str, env: dict):
    """`almide test --target wasm` over the test-file probe: the default
    (embedded) runner for the structural and embedded legs, the stock
    `wasmtime` runner for stock-p1. A pass is service; a SKIP or a failure
    is the leg's wall, with the runner's own line as the reason."""
    src = os.path.join(tmp, "probe_test.almd")
    with open(src, "w") as fh:
        fh.write(prog)
    run_env = dict(env)
    if leg == "stock-p1":
        run_env["ALMIDE_TEST_WASM_RUNNER"] = "wasmtime"
    r = subprocess.run(
        [ALMIDE, "test", src, "--target", "wasm"],
        capture_output=True, text=True, env=run_env, cwd=tmp,
        stdin=subprocess.DEVNULL, timeout=120,
    )
    combined = r.stderr + r.stdout
    if r.returncode == 0 and "tests passed" in combined:
        return "ok", ""
    first = next((l for l in combined.splitlines() if l.startswith(("SKIP ", "WALL ", "FAIL "))), None)
    return "wall", (first or first_error_line(combined))[:200]


def measure(mod, f, types, leg, tmp, env):
    """The verdict for one fn on one leg: (status, detail)."""
    test_only = TEST_ONLY_PROBES.get(f"{mod}.{f['name']}")
    if test_only is not None:
        return measure_test_only(test_only, leg, tmp, env)
    try:
        params, ret = resolve_unknowns(mod, f)
    except Unsynth as e:
        return "error", str(e)
    verdict, ctors = None, set()
    for variant, shape in [(v, sh) for v in (0, 1, 2, 3, 4, 5, 6) for sh in (0, 1, 2)]:
        try:
            prog, ctx = synth(mod, f, params, ret, types, variant, shape)
        except Unsynth as e:
            return "error", str(e)
        if prog is None:
            continue
        ctors |= ctx.ctors
        try:
            r = run_probe(prog, leg, tmp, env)
        except subprocess.TimeoutExpired:
            # A hang is not a service verdict either way — record it
            # honestly; the row needs human eyes, not a guess.
            if verdict is None or verdict[0] != "wall":
                verdict = ("wall", "probe-timeout (120s)")
            continue
        combined = r.stderr + r.stdout
        if leg == "embedded" and "unknown" in combined and " op " in combined:
            # The host answered "unknown ... op N": the run REACHED the
            # host and the service is absent — an embedded wall.
            first = next((l for l in combined.splitlines() if "unknown" in l), "?")
            if verdict is None or verdict[0] != "wall":
                verdict = ("wall", first[:200])
            continue
        if r.returncode == 0 or (leg == "embedded" and "pre" in r.stdout.splitlines()):
            # Embedded service includes an answered runtime err (a probe
            # arg like a missing file): the program's opening print on
            # stdout proves the build succeeded and execution began, so
            # the non-zero exit is the host's ANSWER. A refusal before
            # that line (a build wall, a native-only guard) is not
            # service — the text heuristic this replaces took a
            # native-only refusal for a runtime err (#1827).
            return "ok", ""
        first = first_error_line(combined)
        # A type/synthesis error is the probe's fault — try the next
        # variant. A wall is only the VERDICT once every variant walled:
        # the ladder exists because verdicts are shape-sensitive (the
        # fs.for_each_line lesson — variant 0 walls, variant 4 builds),
        # so a first-shape wall must not stop it.
        # E082 is the wasm leg's WALL (#2752: a decline is a hard error, no
        # fallback), and E081 is the leg saying that it does not serve the
        # operation: neither is a type error in the probe program.
        refused = "error[E081]" in first or "error[E082]" in first
        ill_typed = ("error[E0" in first and not refused) or "Expected" in first
        if ill_typed or "type error" in first.lower():
            # Never let a later shape's TYPE error demote an earlier
            # shape's renderer wall — verdict precedence is ok > wall > error.
            if verdict is None or verdict[0] != "wall":
                verdict = ("error", f"probe-ill-typed: {first[:100]}")
            continue
        if verdict is None or verdict[0] != "wall":
            verdict = ("wall", first[:200])
    if verdict is None:
        return "error", "no variant produced a program"
    status, detail = verdict
    if status == "wall":
        c = names_injected_ctor(detail, ctors - {f"{mod}.{f['name']}"})
        if c:
            # The leg refused the probe's OWN argument constructor before
            # the fn under probe was reached: not this fn's wall.
            return "unprobed", f"arg-constructor-walls: {c} ({detail[:80]})"
    return status, detail


_SWEEP = None


def _measure_nth(i):
    """Measure the i-th fn of the sweep in a scratch dir of its own."""
    sigs, types, leg, tmp, env = _SWEEP
    mod, f = sigs[i]
    sub = tempfile.mkdtemp(dir=tmp)
    try:
        return measure(mod, f, types, leg, sub, env)
    finally:
        shutil.rmtree(sub, ignore_errors=True)


def main():
    argv = sys.argv[1:]
    leg = "structural"
    if "--default-routing" in argv:
        leg = "stock-p1"
    for i, a in enumerate(argv):
        if a == "--leg":
            leg = argv[i + 1]
    if leg not in LEGS:
        print(f"::error::unknown leg {leg!r}; swept legs are {', '.join(LEGS)}", file=sys.stderr)
        return 2
    if leg == "structural":
        env = dict(os.environ, ALMIDE_WASM_SKIP_STOCK_AUDIT="1")
    else:
        env = dict(os.environ)
        env.pop("ALMIDE_WASM_SKIP_STOCK_AUDIT", None)
    # Measure the ground truth, not our own declaration (see
    # check_wasm_availability's escape).
    env["ALMIDE_NO_AVAIL_CHECK"] = "1"
    sigs, types = enumerate_surface()
    tmp = tempfile.mkdtemp(prefix="almide-avail-")
    counts = {"ok": 0, "wall": 0, "unprobed": 0, "error": 0}
    # Every fn is an independent compile, so the sweep fans out over forked
    # workers (each with its own copy of the synthesis globals and its own
    # scratch dir); the rows still print in surface order. AVAIL_JOBS=1 is
    # the serial sweep.
    global _SWEEP
    _SWEEP = (sigs, types, leg, tmp, env)
    jobs = int(os.environ.get("AVAIL_JOBS") or os.cpu_count() or 1)
    with multiprocessing.get_context("fork").Pool(max(1, jobs)) as pool:
        verdicts = list(pool.imap(_measure_nth, range(len(sigs))))
    for (mod, f), (status, detail) in zip(sigs, verdicts):
        counts[status] += 1
        print(f"{status}\t{mod}.{f['name']}\t{detail}", flush=True)
        if status == "error":
            print(f"::error::[{leg}] cannot probe {mod}.{f['name']}: {detail}", file=sys.stderr)
    mods = len({m for m, _ in sigs})
    print(
        f"# [{leg}] {len(sigs)} public fns over {mods} modules: "
        + ", ".join(f"{k} {v}" for k, v in counts.items()),
        file=sys.stderr,
    )
    return 1 if counts["error"] else 0


if __name__ == "__main__":
    sys.exit(main())
