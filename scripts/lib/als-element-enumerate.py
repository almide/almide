import re


def enumerate_elements(root):
    src = open(f"{root}/crates/almide-syntax/src/ast.rs", encoding="utf-8").read()
    out = []
    for enum_name in ("ExprKind", "Stmt", "Decl"):
        m = re.search(rf"pub enum {enum_name}\b.*?\{{(.*?)\n\}}", src, re.S)
        if not m:
            continue
        for line in m.group(1).splitlines():
            mm = re.match(r"\s{4}([A-Z][A-Za-z0-9]*)\s*[\{(,]", line)
            if mm:
                out.append(f"{enum_name}::{mm.group(1)}")
    return out
