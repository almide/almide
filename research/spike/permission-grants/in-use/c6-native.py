import re, sys, json
path, deps = sys.argv[1], sys.argv[2:]
lines = open(path).read().splitlines()
start = next(i for i, l in enumerate(lines) if l.strip() == "[permissions]")
end = next((i for i in range(start + 1, len(lines)) if re.match(r"\s*\[", lines[i])), len(lines))
idx = next((i for i in range(start + 1, end) if re.match(r"\s*native\s*=", lines[i])), None)
have = json.loads(lines[idx].split("=", 1)[1]) if idx is not None else []
val = have + [d for d in deps if d not in have]
new = f"native = {json.dumps(val)}"
if idx is None: lines.insert(end, new)
else: lines[idx] = new
open(path, "w").write("\n".join(lines) + "\n")
print(f"[permissions] {new}")
