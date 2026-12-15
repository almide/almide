import re, sys, tomllib, json

path, log = sys.argv[1], sys.argv[2]
want = {}
for line in open(log):
    m = re.search(r"\[(permissions[^\]]*)\] (\w+)(?:\.(read|write))? is yours to finish", line)
    if m:
        want.setdefault(m.group(1), {}).setdefault(m.group(2), set()).add(m.group(3))

text = open(path).read()
data = tomllib.loads(text)

def table(d, dotted):
    for k in dotted.split("."):
        d = d.get(k, {}) if isinstance(d, dict) else {}
    return d

def render(key, val):
    if isinstance(val, dict):
        inner = ", ".join(f"{k} = {json.dumps(v)}" for k, v in val.items())
        return f"{key} = {{ {inner} }}"
    return f"{key} = {json.dumps(val)}"

lines = text.splitlines()
written = []
for tname, kinds in want.items():
    cur = table(data, tname)
    start = next((i for i, l in enumerate(lines) if l.strip() == f"[{tname}]"), None)
    if start is None:
        lines += ["", f"[{tname}]"]
        start = len(lines) - 1
    end = next((i for i in range(start + 1, len(lines)) if re.match(r"\s*\[", lines[i])), len(lines))
    for kind, sides in kinds.items():
        if sides == {None}:
            val = ["*"]
        else:
            val = dict(cur.get(kind, {})) if isinstance(cur.get(kind), dict) else {}
            for s in sides:
                val[s] = ["*"]
        new = render(kind, val)
        idx = next((i for i in range(start + 1, end) if re.match(rf"\s*{kind}\s*=", lines[i])), None)
        if idx is None:
            lines.insert(end, new)
            end += 1
        else:
            lines[idx] = new
        written.append(f"[{tname}] {new}")
open(path, "w").write("\n".join(lines) + "\n")
print("\n".join(written))
