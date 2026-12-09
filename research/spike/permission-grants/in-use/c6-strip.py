import re, sys
p = sys.argv[1]
out, skip = [], False
for line in open(p).read().splitlines():
    h = re.match(r"\s*\[([^\]]+)\]\s*$", line)
    if h:
        skip = h.group(1).strip().startswith("permissions")
    if not skip:
        out.append(line)
while out and not out[-1].strip():
    out.pop()
open(p, "w").write("\n".join(out) + "\n")
