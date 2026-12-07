import tomllib

PLACED = ["FS.read", "FS.write", "Net.fetch", "Env.read", "Proc", "KV"]
PLAIN = ["IO.stdin", "IO.stdout", "IO.stderr", "Time", "Rand"]
KINDS = PLACED + PLAIN


def empty_grant():
    return {"kinds": {}, "native": []}


def norm_path(p):
    if p in (".", "*", "./"):
        return "." if p != "*" else "*"
    while p.startswith("./"):
        p = p[2:]
    return p.rstrip("/") or "."


def norm_places(kind, places):
    if kind.startswith("FS"):
        places = [norm_path(p) for p in places]
    return sorted(set(places))


def norm_grant(g):
    kinds = {}
    for k, v in (g.get("kinds") or {}).items():
        kinds[k] = None if v is None else norm_places(k, v)
    return {"kinds": dict(sorted(kinds.items())), "native": sorted(set(g.get("native") or []))}


def norm(c):
    out = {
        "program": norm_grant(c.get("program") or empty_grant()),
        "packages": {n: norm_grant(g) for n, g in sorted((c.get("packages") or {}).items())},
        "tests": norm_grant(c.get("tests") or empty_grant()),
        "except": {k: norm_places(k, v) for k, v in sorted((c.get("except") or {}).items()) if v},
    }
    out["packages"] = {n: g for n, g in out["packages"].items() if g["kinds"] or g["native"]}
    return out


class Bad(Exception):
    pass


def want_list(v, where):
    if not isinstance(v, list) or not all(isinstance(x, str) for x in v):
        raise Bad(f"{where}: expected a list of strings")
    return v


def q(items):
    return "[" + ", ".join('"' + i + '"' for i in items) + "]"


PLACE_KEY_P = {"FS.read": ("fs", "read"), "FS.write": ("fs", "write"), "Net.fetch": ("net", None), "Env.read": ("env", None), "Proc": ("proc", None), "KV": ("kv", None)}


class P:
    name = "allow-and-place-keys"
    reference = """`[permissions]` in almide.toml says what the program may reach.

- `allow` lists the kinds: `IO.stdin`, `IO.stdout`, `IO.stderr`, `FS.read`, `FS.write`, `Net.fetch`, `Env.read`, `Proc`, `KV`, `Time`, `Rand`.
- A kind that has a place must come with its places, in a key of its own:
  `fs = { read = [dirs], write = [dirs] }`, `net = [hosts]`, `env = [names]`, `proc = [commands]`, `kv = [stores]`.
  To grant every place of a kind, write `"*"` as its only place. A kind listed with no places is refused.
- `native = [packages]` names the dependencies that bring native code (code not written in Almide) the program may reach. A dependency written in Almide alone is never listed there.
- A dependency reaches nothing unless it has a table of its own, `[permissions.of.<package>]`, written the same way. `[permissions]` bounds the whole program, so whatever a dependency is granted is granted there as well.
- `[permissions.test]` is what the tests may reach on top of nothing; the built program holds none of it.
- `[permissions.except]` lists places that stay refused even under `"*"`: `net = [hosts]`, `fs = [paths]`, `env = [names]`.

```toml
[permissions]
allow = ["IO.stdout", "FS.read", "Net.fetch"]
fs = { read = ["./data"] }
net = ["api.example.com:443"]

[permissions.of.fetcher]
allow = ["Net.fetch"]
net = ["api.example.com:443"]

[permissions.test]
allow = ["IO.stderr"]

[permissions.except]
fs = ["./data/private"]
```"""

    @staticmethod
    def render_grant(g):
        lines = []
        kinds = g["kinds"]
        if kinds:
            lines.append("allow = " + q(list(kinds)))
        fs = {}
        for kind in ("FS.read", "FS.write"):
            if kinds.get(kind) is not None:
                fs[kind.split(".")[1]] = kinds[kind]
        if fs:
            lines.append("fs = { " + ", ".join(f"{k} = {q(v)}" for k, v in fs.items()) + " }")
        for kind, (key, sub) in PLACE_KEY_P.items():
            if sub is None and kinds.get(kind) is not None:
                lines.append(f"{key} = {q(kinds[kind])}")
        if g["native"]:
            lines.append("native = " + q(g["native"]))
        return lines

    @classmethod
    def render(cls, c):
        c = norm(c)
        out = ["[permissions]"] + cls.render_grant(c["program"])
        for name, g in c["packages"].items():
            out += ["", f"[permissions.of.{name}]"] + cls.render_grant(g)
        if c["tests"]["kinds"]:
            out += ["", "[permissions.test]"] + cls.render_grant(c["tests"])
        if c["except"]:
            out += ["", "[permissions.except]"]
            fs = sorted(set(c["except"].get("FS.read", []) + c["except"].get("FS.write", [])))
            if fs:
                out.append("fs = " + q(fs))
            for kind, key in (("Net.fetch", "net"), ("Env.read", "env")):
                if c["except"].get(kind):
                    out.append(f"{key} = {q(c['except'][kind])}")
        return "\n".join(out) + "\n"

    @staticmethod
    def parse_grant(t, where):
        known = {"allow", "fs", "net", "env", "proc", "kv", "native"}
        extra = [k for k in t if k not in known and not isinstance(t[k], dict)]
        if extra:
            raise Bad(f"{where}: unknown key {extra[0]}")
        kinds = {k: None for k in want_list(t.get("allow", []), where + ".allow")}
        for k in kinds:
            if k not in KINDS:
                raise Bad(f"{where}: unknown kind {k}")
        places = {}
        fs = t.get("fs")
        if fs is not None:
            if not isinstance(fs, dict):
                raise Bad(f"{where}.fs: expected {{ read = [...], write = [...] }}")
            for sub, v in fs.items():
                if sub not in ("read", "write"):
                    raise Bad(f"{where}.fs: unknown key {sub}")
                places["FS." + sub] = want_list(v, where + ".fs." + sub)
        for kind, (key, sub) in PLACE_KEY_P.items():
            if sub is None and key in t:
                places[kind] = want_list(t[key], where + "." + key)
        for kind, v in places.items():
            if kind not in kinds:
                raise Bad(f"{where}: places for {kind}, which allow does not list")
            kinds[kind] = v
        for kind in kinds:
            if kind in PLACED and kinds[kind] is None:
                raise Bad(f"{where}: {kind} has no place")
        return {"kinds": kinds, "native": want_list(t.get("native", []), where + ".native")}

    @classmethod
    def parse(cls, text):
        doc = tomllib.loads(text)
        perm = doc.get("permissions")
        if not isinstance(perm, dict):
            raise Bad("no [permissions] table")
        c = {"program": cls.parse_grant({k: v for k, v in perm.items() if k not in ("of", "test", "except")}, "permissions"), "packages": {}, "except": {}}
        for name, t in (perm.get("of") or {}).items():
            c["packages"][name] = cls.parse_grant(t, f"permissions.of.{name}")
        c["tests"] = cls.parse_grant(perm.get("test") or {}, "permissions.test")
        ex = perm.get("except") or {}
        for key in ex:
            if key not in ("fs", "net", "env"):
                raise Bad(f"permissions.except: unknown key {key}")
        if "fs" in ex:
            c["except"]["FS"] = want_list(ex["fs"], "permissions.except.fs")
        if "net" in ex:
            c["except"]["Net.fetch"] = want_list(ex["net"], "permissions.except.net")
        if "env" in ex:
            c["except"]["Env.read"] = want_list(ex["env"], "permissions.except.env")
        return c


class K:
    name = "kind-is-the-key"
    reference = """`[permissions]` in almide.toml says what the program may reach.

- Each kind is a key. A kind that has a place holds its places: `FS.read = [dirs]`, `FS.write = [dirs]`, `Net.fetch = [hosts]`, `Env.read = [names]`, `Proc = [commands]`, `KV = [stores]`.
  To grant every place of a kind, write `"*"` as its only place.
- A kind with no place is written `= true`: `IO.stdin`, `IO.stdout`, `IO.stderr`, `Time`, `Rand`.
- `native = [packages]` names the dependencies that bring native code (code not written in Almide) the program may reach. A dependency written in Almide alone is never listed there.
- A dependency reaches nothing unless it has a table of its own, `[permissions.of.<package>]`, written the same way. `[permissions]` bounds the whole program, so whatever a dependency is granted is granted there as well.
- `[permissions.test]` is what the tests may reach on top of nothing; the built program holds none of it.
- `[permissions.except]` lists places that stay refused even under `"*"`, under the same keys.

```toml
[permissions]
IO.stdout = true
FS.read = ["./data"]
Net.fetch = ["api.example.com:443"]

[permissions.of.fetcher]
Net.fetch = ["api.example.com:443"]

[permissions.test]
IO.stderr = true

[permissions.except]
FS.read = ["./data/private"]
```"""

    @staticmethod
    def render_grant(g):
        lines = []
        for kind, places in g["kinds"].items():
            lines.append(f"{kind} = true" if places is None else f"{kind} = {q(places)}")
        if g["native"]:
            lines.append("native = " + q(g["native"]))
        return lines

    @classmethod
    def render(cls, c):
        c = norm(c)
        out = ["[permissions]"] + cls.render_grant(c["program"])
        for name, g in c["packages"].items():
            out += ["", f"[permissions.of.{name}]"] + cls.render_grant(g)
        if c["tests"]["kinds"]:
            out += ["", "[permissions.test]"] + cls.render_grant(c["tests"])
        if c["except"]:
            out += ["", "[permissions.except]"] + [f"{k} = {q(v)}" for k, v in c["except"].items()]
        return "\n".join(out) + "\n"

    @staticmethod
    def flat(t, where, reserved):
        out = {}
        for key, v in t.items():
            if key in reserved:
                continue
            if isinstance(v, dict):
                for sub, vv in v.items():
                    out[f"{key}.{sub}"] = vv
            else:
                out[key] = v
        return out

    @classmethod
    def parse_grant(cls, t, where, reserved=()):
        kinds = {}
        native = []
        for key, v in cls.flat(t, where, reserved).items():
            if key == "native":
                native = want_list(v, where + ".native")
                continue
            if key not in KINDS:
                raise Bad(f"{where}: unknown kind {key}")
            if key in PLACED:
                kinds[key] = want_list(v, f"{where}.{key}")
            elif v is True:
                kinds[key] = None
            else:
                raise Bad(f"{where}.{key}: expected true")
        return {"kinds": kinds, "native": native}

    @classmethod
    def parse(cls, text):
        doc = tomllib.loads(text)
        perm = doc.get("permissions")
        if not isinstance(perm, dict):
            raise Bad("no [permissions] table")
        c = {"program": cls.parse_grant(perm, "permissions", ("of", "test", "except")), "packages": {}, "except": {}}
        for name, t in (perm.get("of") or {}).items():
            c["packages"][name] = cls.parse_grant(t, f"permissions.of.{name}")
        c["tests"] = cls.parse_grant(perm.get("test") or {}, "permissions.test")
        for key, v in cls.flat(perm.get("except") or {}, "permissions.except", ()).items():
            if key not in PLACED:
                raise Bad(f"permissions.except: unknown kind {key}")
            c["except"][key] = want_list(v, f"permissions.except.{key}")
        return c


class S:
    name = "place-in-the-entry"
    reference = """`[permissions]` in almide.toml says what the program may reach.

- `allow` lists what is granted, one entry for each kind and place.
  A kind that has a place is written with it, `<kind>=<place>`: `"FS.read=./data"`, `"FS.write=./out"`, `"Net.fetch=api.example.com:443"`, `"Env.read=HOME"`, `"Proc=git"`, `"KV=sessions"`.
  To grant every place of a kind, write `*` as the place (`"Net.fetch=*"`). A kind that has a place and is written without one is refused.
- A kind with no place is written alone: `"IO.stdin"`, `"IO.stdout"`, `"IO.stderr"`, `"Time"`, `"Rand"`.
- `native = [packages]` names the dependencies that bring native code (code not written in Almide) the program may reach. A dependency written in Almide alone is never listed there.
- A dependency reaches nothing unless it has a table of its own, `[permissions.of.<package>]`, written the same way. `[permissions]` bounds the whole program, so whatever a dependency is granted is granted there as well.
- `[permissions.test]` is what the tests may reach on top of nothing; the built program holds none of it.
- `deny` lists places that stay refused even under `*`, written as `allow` writes them.

```toml
[permissions]
allow = ["IO.stdout", "FS.read=./data", "Net.fetch=api.example.com:443"]
deny = ["FS.read=./data/private"]

[permissions.of.fetcher]
allow = ["Net.fetch=api.example.com:443"]

[permissions.test]
allow = ["IO.stderr"]
```"""

    @staticmethod
    def entries(kinds):
        out = []
        for kind, places in kinds.items():
            if places is None:
                out.append(kind)
            else:
                out += [f"{kind}={p}" for p in places]
        return out

    @classmethod
    def render_grant(cls, g):
        lines = []
        if g["kinds"]:
            lines.append("allow = " + q(cls.entries(g["kinds"])))
        if g["native"]:
            lines.append("native = " + q(g["native"]))
        return lines

    @classmethod
    def render(cls, c):
        c = norm(c)
        out = ["[permissions]"] + cls.render_grant(c["program"])
        if c["except"]:
            out.append("deny = " + q([f"{k}={p}" for k, v in c["except"].items() for p in v]))
        for name, g in c["packages"].items():
            out += ["", f"[permissions.of.{name}]"] + cls.render_grant(g)
        if c["tests"]["kinds"]:
            out += ["", "[permissions.test]"] + cls.render_grant(c["tests"])
        return "\n".join(out) + "\n"

    @staticmethod
    def read_entries(items, where, places_required=True):
        kinds = {}
        for item in items:
            kind, eq, place = item.partition("=")
            if kind not in KINDS:
                raise Bad(f"{where}: unknown kind {kind}")
            if kind in PLACED:
                if not eq or not place:
                    raise Bad(f"{where}: {kind} has no place")
                kinds.setdefault(kind, []).append(place)
            else:
                if eq:
                    raise Bad(f"{where}: {kind} takes no place")
                kinds[kind] = None
        return kinds

    @classmethod
    def parse_grant(cls, t, where):
        extra = [k for k in t if k not in ("allow", "native", "deny") and not isinstance(t[k], dict)]
        if extra:
            raise Bad(f"{where}: unknown key {extra[0]}")
        return {"kinds": cls.read_entries(want_list(t.get("allow", []), where + ".allow"), where), "native": want_list(t.get("native", []), where + ".native")}

    @classmethod
    def parse(cls, text):
        doc = tomllib.loads(text)
        perm = doc.get("permissions")
        if not isinstance(perm, dict):
            raise Bad("no [permissions] table")
        c = {"program": cls.parse_grant({k: v for k, v in perm.items() if k not in ("of", "test")}, "permissions"), "packages": {}, "except": {}}
        for name, t in (perm.get("of") or {}).items():
            c["packages"][name] = cls.parse_grant(t, f"permissions.of.{name}")
        c["tests"] = cls.parse_grant(perm.get("test") or {}, "permissions.test")
        for kind, places in cls.read_entries(want_list(perm.get("deny", []), "permissions.deny"), "permissions.deny").items():
            if places is None:
                raise Bad(f"permissions.deny: {kind} has no place")
            c["except"][kind] = places
        return c


VARIANTS = {"P": P, "K": K, "S": S}


def same(variant, got, want):
    got, want = norm(got), norm(want)

    def fold(c):
        ex = dict(c["except"])
        fs = sorted(set(ex.pop("FS.read", []) + ex.pop("FS.write", []) + ex.pop("FS", [])))
        if fs:
            ex["FS"] = fs
        return {**c, "except": ex}

    return fold(got) == fold(want)
