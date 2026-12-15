#!/usr/bin/env python3
"""ADR-0046 D1: every branch on whether code is the stdlib's is in the census.

    check-stdlib-branch-census.py                      check the census
    check-stdlib-branch-census.py --base-census FILE   also refuse a ceiling above FILE's
    check-stdlib-branch-census.py --sites              print the detected sites
    check-stdlib-branch-census.py --self-test

A site is a non-test function (or const/static item) in compiler source that
names an origin test: a name in ORIGIN_TESTS below. Repeats inside one function
are one site, so a site is keyed by (file, function), never by line.

The census, proofs/stdlib-branch-census.tsv, has one row per site:
`file<TAB>function<TAB>class<TAB>note`. The gate refuses
  (a) a detected site with no row,
  (b) a row that names no detected site,
  (c) more rows outside the exempt classes (distribution, runtime-core codegen)
      than `# ceiling = N` in the census header; and a ceiling above the
      count, which is lowered to the count in the same change. With
      --base-census, a ceiling above the base's is refused too.
"""
import os
import re
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
CENSUS = "proofs/stdlib-branch-census.tsv"

# What answers "is this the stdlib's?": origin predicates and markers, the
# readers of embedded stdlib source, the module-name lists that stand for
# stdlib modules, and the readers of declarations honoured only in stdlib
# source. A name that collides with an unrelated one is written qualified.
ORIGIN_TESTS = [
    # origin predicates and markers
    "stdlib_authority", "grant_stdlib_authority", "STDLIB_AUTHORITY_DIRS",
    "in_bundled_module", "entry_bundled_module",
    "is_stdlib_module", "is_bundled_module", "is_any_stdlib", "is_stdlib_fn",
    "is_stdlib", "is_bundled", "in_stdlib", "is_bundled_only",
    "is_bundled_stdlib_call", "is_stdlib_exit",
    # embedded stdlib source
    "bundled_source", "get_bundled_source", "bundled_sources",
    "embedded::source_of", "BUNDLED_MODULES", "STDLIB_MODULES",
    # module-name lists standing for stdlib modules
    "PURE_MODULES", "HOST_CALL_MODULES", "CAP_MODULES", "BOUNDED_PURE_MODULES",
    "BOUNDED_DENIED_MODULES", "MODULE_CRATES", "NOT_USER_IMPORTABLE",
    "MODULE_EFFECTS", "STDLIB_ONLY_ATTRS",
    # declarations honoured only in stdlib source
    "is_ordered_stdlib_fn", "is_memory_unsafe_stdlib_fn",
    "is_signals_process_stdlib_fn", "is_ordered_runtime_symbol",
    "is_bundled_intrinsic_symbol", "stdlib_fn_decl", "stdlib_callee",
    "stdlib_call_effect", "stdlib_module_effects", "stdlib_fn_judges_a_place",
    "stdlib_fn_reaches_host", "stdlib_fn_reaches_category",
    "is_host_import_module", "is_pure_module",
    # a reviewed fn's native code fetched with the program (a package's), not
    # shipped inside the compiler (the standard SDK's)
    "fetched_native", "any_fetched_native",
]

EXEMPT = {"distribution", "runtime-core codegen"}
CLASSES = EXEMPT | {"safety", "other", "stdlib-module codegen", "privilege gate"}

TEST_ATTR = re.compile(r"#\[\s*(?:cfg\s*\(\s*(?:all\s*\(\s*)?test\b|test\s*\]|tokio::test)")
ITEM = re.compile(r"(?<![A-Za-z0-9_'])(fn|impl|trait|mod|const|static|struct|enum|union)(?![A-Za-z0-9_])|[{};]")
USE = re.compile(r"^\s*(?:pub(?:\s*\([^)]*\))?\s+)?use\b")


def blank(src):
    """Comments and literal contents become spaces; newlines are kept."""
    out = []
    i, n = 0, len(src)
    raw = re.compile(r'(?:b|c)?r(#*)"')
    ch = re.compile(r"b?'(?:\\(?:x[0-9a-fA-F]{2}|u\{[^}]*\}|.)|[^\\'\n])'")
    keep = lambda s: re.sub(r"[^\n]", " ", s)
    word = lambda k: k > 0 and (src[k - 1].isalnum() or src[k - 1] == "_")
    while i < n:
        if src.startswith("//", i):
            j = src.find("\n", i)
            j = n if j < 0 else j
            out.append(keep(src[i:j])); i = j
        elif src.startswith("/*", i):
            d, j = 1, i + 2
            while j < n and d:
                if src.startswith("/*", j): d += 1; j += 2
                elif src.startswith("*/", j): d -= 1; j += 2
                else: j += 1
            out.append(keep(src[i:j])); i = j
        elif not word(i) and raw.match(src, i):
            m = raw.match(src, i)
            close = '"' + m.group(1)
            j = src.find(close, m.end())
            j = n if j < 0 else j + len(close)
            out.append('""' + keep(src[i + 2:j])); i = j
        elif src[i] == '"' or (src.startswith('b"', i) and not word(i)):
            j = i + (2 if src[i] == "b" else 1)
            while j < n and src[j] != '"':
                j += 2 if src[j] == "\\" else 1
            j = min(j + 1, n)
            out.append('""' + keep(src[i + 2:j])); i = j
        elif src[i] in "b'" and not word(i) and ch.match(src, i):
            m = ch.match(src, i)
            out.append("' '" + " " * (m.end() - i - 3)); i = m.end()
        else:
            out.append(src[i]); i += 1
    return "".join(out)


def scan_source(src, tests=ORIGIN_TESTS):
    """{function: [line, ...]} for every non-test use of an origin test."""
    hit = re.compile(r"(?<![A-Za-z0-9_])(?:" + "|".join(re.escape(t) for t in tests) + r")(?![A-Za-z0-9_])")
    stack = []  # [kind, name, depth, test]
    depth = 0
    pending = None
    test_attr = False
    found = {}
    for ln, line in enumerate(blank(src).split("\n"), 1):
        if TEST_ATTR.search(line):
            test_attr = True
        events = sorted([(m.start(), 0, m) for m in ITEM.finditer(line)] + [(m.start(), 1, m) for m in hit.finditer(line)], key=lambda e: e[0])
        for _, is_hit, m in events:
            t = m.group(0)
            if is_hit:
                quiet = any(e[3] or e[0] in ("struct", "enum", "union") for e in stack) or (pending and pending[2]) or USE.match(line)
                if not quiet and not re.search(r"\b(fn|const|static)\s+$", line[:m.start()]):
                    found.setdefault(owner(stack, pending), []).append(ln)
            elif t in ("fn", "mod", "const", "static", "struct", "enum", "union", "trait"):
                nm = re.match(r"\s+(?:mut\s+)?([A-Za-z_][A-Za-z0-9_]*)", line[m.end():])
                if nm and pending is None:
                    pending = (t, nm.group(1), test_attr)
                    test_attr = False
            elif t == "impl":
                if pending is None:
                    head = line[m.end():].split("{")[0]
                    head = re.sub(r"^\s*<[^>]*>", "", head)
                    if re.search(r"\sfor\s", head):
                        head = re.split(r"\sfor\s", head)[-1]
                    names = re.findall(r"[A-Za-z_][A-Za-z0-9_]*", re.sub(r"<.*", "", head))
                    pending = ("impl", names[-1] if names else "?", test_attr)
                    test_attr = False
            elif t == "{":
                depth += 1
                if pending is not None:
                    stack.append([pending[0], pending[1], depth, pending[2]])
                    pending = None
            elif t == "}":
                while stack and stack[-1][2] == depth:
                    stack.pop()
                depth -= 1
            elif t == ";" and pending is not None:
                pending = None
                test_attr = False
    return found


def owner(stack, pending):
    for k in range(len(stack) - 1, -1, -1):
        if stack[k][0] in ("fn", "const", "static"):
            name = stack[k][1]
            if k > 0 and stack[k - 1][0] in ("impl", "trait"):
                name = stack[k - 1][1] + "::" + name
            return name
    if pending and pending[0] in ("fn", "const", "static"):
        name = pending[1]
        if stack and stack[-1][0] in ("impl", "trait"):
            name = stack[-1][1] + "::" + name
        return name
    return "(module)"


TEST_MOD = re.compile(r"#\[\s*cfg\s*\(\s*test\s*\)\s*\]\s*(?:#\[\s*path\s*=\s*\"([^\"]+)\"\s*\]\s*)?(?:pub(?:\s*\([^)]*\))?\s+)?mod\s+([A-Za-z_][A-Za-z0-9_]*)\s*;")


def test_module_files(root, rel):
    """Files that `rel` declares as `#[cfg(test)] mod name;`."""
    with open(os.path.join(root, rel), encoding="utf-8", errors="replace") as h:
        src = h.read()
    here = os.path.dirname(rel)
    stem = os.path.splitext(os.path.basename(rel))[0]
    owns = here if stem in ("mod", "lib", "main") else os.path.join(here, stem)
    for m in TEST_MOD.finditer(src):
        if m.group(1):
            yield os.path.normpath(os.path.join(here, m.group(1)))
        else:
            yield os.path.join(owns, m.group(2) + ".rs")
            yield os.path.join(owns, m.group(2), "mod.rs")


def compiler_files(root):
    tops = ["src"] + [os.path.join("crates", c, "src") for c in sorted(os.listdir(os.path.join(root, "crates")))]
    files = []
    for top in tops:
        for dp, dn, fn in os.walk(os.path.join(root, top)):
            dn[:] = sorted(d for d in dn if d not in ("tests", "generated"))
            for f in sorted(fn):
                if not f.endswith(".rs") or f == "tests.rs" or f.endswith("_tests.rs") or f.endswith("_test.rs") or f.startswith("tests_"):
                    continue
                files.append(os.path.relpath(os.path.join(dp, f), root))
    test_mods = {t for f in files for t in test_module_files(root, f)}
    test_dirs = {os.path.dirname(t) for t in test_mods if t.endswith("mod.rs")}
    return [f for f in files if f not in test_mods and not any(f.startswith(d + os.sep) for d in test_dirs)]


def detect(root):
    sites = {}
    for f in compiler_files(root):
        with open(os.path.join(root, f), encoding="utf-8", errors="replace") as h:
            for fn, lines in scan_source(h.read()).items():
                sites[(f, fn)] = lines
    return sites


def read_census(text):
    rows, ceiling, problems = {}, None, []
    for i, l in enumerate(text.split("\n"), 1):
        if l.startswith("# ceiling = "):
            ceiling = int(l[len("# ceiling = "):].strip().strip('"'))
        if not l.strip() or l.startswith("#") or l.startswith("file\t"):
            continue
        cols = l.split("\t")
        if len(cols) != 4:
            problems.append(f"{CENSUS}:{i}: {len(cols)} columns, want file, function, class, note")
            continue
        f, fn, cls, note = cols
        if cls not in CLASSES:
            problems.append(f"{CENSUS}:{i}: class {cls!r} is not one of {sorted(CLASSES)}")
        if not note.strip():
            problems.append(f"{CENSUS}:{i}: no note")
        if (f, fn) in rows:
            problems.append(f"{CENSUS}:{i}: second row for {f} {fn}")
        rows[(f, fn)] = cls
    if ceiling is None:
        problems.append(f"{CENSUS}: no `# ceiling = N` line in the header")
    return rows, ceiling, problems


def judge(sites, rows, ceiling, base_ceiling=None):
    problems = []
    for (f, fn), lines in sorted(sites.items()):
        if (f, fn) not in rows:
            problems.append(f"new site, not in the census: {f} {fn} (line {lines[0]}). Add a row; only distribution and runtime-core codegen are free (ADR-0046 D1)")
    for (f, fn) in sorted(rows):
        if (f, fn) not in sites:
            problems.append(f"stale row: {f} {fn} names no origin test now. Remove the row")
    counted = sum(1 for c in rows.values() if c not in EXEMPT)
    if ceiling is not None:
        if counted > ceiling:
            problems.append(f"{counted} rows outside distribution and runtime-core codegen, over the ceiling {ceiling}: the ceiling only falls")
        elif counted < ceiling:
            problems.append(f"{counted} rows outside distribution and runtime-core codegen, under the ceiling {ceiling}: lower `# ceiling` to {counted}")
        if base_ceiling is not None and ceiling > base_ceiling:
            problems.append(f"the ceiling rose from {base_ceiling} to {ceiling}: it only falls")
    return problems, counted


def self_test():
    src = '''
use almide_lang::stdlib_info::is_any_stdlib;
struct S { in_bundled_module: bool }
impl<T: X> Trait for Checker<T> {
    fn a(&self) -> &'static str { if is_any_stdlib(m) { "is_stdlib" } else { "" } }
    fn b(&self) { let c = 'x'; // is_any_stdlib
        self.in_bundled_module; is_any_stdlib(n); }
}
pub fn is_any_stdlib(m: &str) -> bool { STDLIB_MODULES.contains(&m) }
const L: &[&str] = &[BUNDLED_MODULES[0]];
fn source_of(x: u8) {}
fn reads() { almide_lang::embedded::source_of("prim"); source_of(1); }
#[cfg(test)]
mod tests { fn t() { is_any_stdlib("x"); } }
#[test]
fn u() { is_any_stdlib("y"); }
fn after() { r#"is_bundled"#; is_bundled(m) }
'''
    got = {k: len(v) for k, v in scan_source(src).items()}
    want = {"Checker::a": 1, "Checker::b": 2, "is_any_stdlib": 1, "L": 1, "reads": 1, "after": 1}
    assert got == want, f"self-test: {got} != {want}"
    rows = {("a.rs", "f"): "safety", ("a.rs", "g"): "distribution", ("a.rs", "gone"): "other"}
    sites = {("a.rs", "f"): [1], ("a.rs", "g"): [2], ("a.rs", "new"): [3]}
    p, n = judge(sites, rows, 2)
    assert n == 2 and any("new site" in x for x in p) and any("stale row" in x for x in p), p
    assert any("over the ceiling" in x for x in judge(sites, rows, 1)[0])
    assert any("lower `# ceiling`" in x for x in judge(sites, rows, 3)[0])
    assert any("rose" in x for x in judge(sites, rows, 2, base_ceiling=1)[0])
    print("check-stdlib-branch-census: self-test passed")


def main(argv):
    if "--self-test" in argv:
        self_test()
        return 0
    sites = detect(ROOT)
    if "--sites" in argv:
        for (f, fn), lines in sorted(sites.items()):
            print(f"{f}\t{fn}\t{','.join(map(str, lines))}")
        return 0
    with open(os.path.join(ROOT, CENSUS), encoding="utf-8") as h:
        rows, ceiling, problems = read_census(h.read())
    base = None
    if "--base-census" in argv:
        path = argv[argv.index("--base-census") + 1]
        with open(path, encoding="utf-8") as h:
            base = read_census(h.read())[1]
    more, counted = judge(sites, rows, ceiling, base)
    problems += more
    for p in problems:
        print(f"::error::stdlib-branch-census: {p}")
    if problems:
        return 1
    print(f"stdlib-branch-census: {len(sites)} sites, all in the census; {counted} outside distribution and runtime-core codegen (ceiling {ceiling})")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
