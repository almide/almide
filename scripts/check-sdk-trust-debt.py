#!/usr/bin/env python3
"""The SDK-module trust debt may not grow (ADR-0046 D2).

proofs/TRUSTED_BASE.md has two parts: the runtime core, the language's proof
boundary, and "SDK modules: the trust debt", what is trusted of the standard
SDK's own native code. Each trusted statement of the second part is one row of
proofs/sdk-trust-debt.tsv. This gate refuses:

  - a row whose id the base commit's list did not have (a new entry);
  - a `debt_ceiling` above the base's, or a row count other than the ceiling
    (above it the list grew; below it, lower the ceiling in its own commit);
  - a `runtime_core_modules` entry the base did not have (moving a module into
    the core is not a way off the list);
  - a row whose module is not an SDK module, or whose `where` names no
    paragraph of the SDK part;
  - a paragraph of the SDK part that no row names;
  - a runtime-core paragraph that names an SDK module's runtime file
    (runtime/rs/src/<m>.rs) or host symbol (almide_rt_<m>_...), which is an
    SDK entry written outside the debt list.

The SDK modules are STDLIB_MODULES and HOST_CALL_MODULES
(crates/almide-types/src/generated/modules.rs) minus `runtime_core_modules`.

    check-sdk-trust-debt.py                 the tree alone
    check-sdk-trust-debt.py --base <rev>    and the growth checks against <rev>
    check-sdk-trust-debt.py --self-test     forged inputs, each refused
"""
import os
import re
import subprocess
import sys

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), '..'))
LIST = 'proofs/sdk-trust-debt.tsv'
DOC = 'proofs/TRUSTED_BASE.md'
MODULES = 'crates/almide-types/src/generated/modules.rs'
SDK_HEADING = '## SDK modules: the trust debt'
COLUMNS = ['id', 'module', 'trusted', 'where']


def read(root, rel):
    with open(os.path.join(root, rel), encoding='utf-8') as f:
        return f.read()


def header(text, key):
    m = re.search(r'^#\s*' + re.escape(key) + r'\s*=\s*"([^"]*)"\s*$', text, re.M)
    return m.group(1) if m else None


def parse_list(text, probs, label='list'):
    """(ceiling, core modules, rows) of a debt list; problems appended."""
    raw = header(text, 'debt_ceiling')
    ceiling = int(raw) if raw is not None and raw.isdigit() else None
    if ceiling is None:
        probs.append(f'{label}: no `# debt_ceiling = "N"` header line')
    core = header(text, 'runtime_core_modules')
    if core is None:
        probs.append(f'{label}: no `# runtime_core_modules = "..."` header line')
    core = set((core or '').split())
    lines = [l for l in text.splitlines() if l.strip() and not l.startswith('#')]
    rows = []
    if not lines or lines[0].split('\t') != COLUMNS:
        probs.append(f'{label}: the first row must be the column header {chr(9).join(COLUMNS)!r}')
        return ceiling, core, rows
    for n, line in enumerate(lines[1:], 2):
        cells = line.split('\t')
        if len(cells) != len(COLUMNS) or not all(c.strip() for c in cells):
            probs.append(f'{label}: row {n} must have {len(COLUMNS)} non-empty tab-separated cells: {line!r}')
            continue
        rows.append(dict(zip(COLUMNS, (c.strip() for c in cells))))
    return ceiling, core, rows


def stdlib_modules(modules_rs):
    out = set()
    for name in ('STDLIB_MODULES', 'HOST_CALL_MODULES'):
        m = re.search(r'pub const ' + name + r': &\[&str\] = &\[([^\]]*)\]', modules_rs)
        if not m:
            raise SystemExit(f'sdk-trust-debt: {MODULES} has no {name}; the module set went blind')
        out |= set(re.findall(r'"([a-z0-9_]+)"', m.group(1)))
    return out


def split_doc(doc, probs):
    """(runtime-core text, the SDK part's paragraph titles)."""
    starts = [m.start() for m in re.finditer(r'^' + re.escape(SDK_HEADING) + r'.*$', doc, re.M)]
    if len(starts) != 1:
        probs.append(f'{DOC}: expected one `{SDK_HEADING}` section, found {len(starts)}')
        return doc, []
    start = starts[0]
    nxt = re.search(r'^## ', doc[start + 3:], re.M)
    end = start + 3 + nxt.start() if nxt else len(doc)
    sdk = doc[start:end]
    core = doc[:start] + doc[end:]
    titles = [m.group(1).rstrip('.').strip()
              for m in re.finditer(r'(?:^|\n\n)\*\*([^*]+)\*\*', sdk)]
    return core, titles


def check(doc, text, modules, base_text=None):
    probs = []
    ceiling, core_mods, rows = parse_list(text, probs)
    sdk_mods = modules - core_mods
    unknown_core = sorted(core_mods - modules)
    if unknown_core:
        probs.append(f'runtime_core_modules names {", ".join(unknown_core)}, which no stdlib module list declares')
    core_text, titles = split_doc(doc, probs)

    ids = [r['id'] for r in rows]
    for i in sorted({i for i in ids if ids.count(i) > 1}):
        probs.append(f'id {i}: more than one row')
    for r in rows:
        if r['module'] not in sdk_mods:
            why = 'a runtime-core module' if r['module'] in core_mods else 'not a stdlib module'
            probs.append(f'{r["id"]}: module {r["module"]!r} is {why}; the debt list holds SDK modules only')
        if r['where'] not in titles:
            probs.append(f'{r["id"]}: names the paragraph {r["where"]!r}, which the SDK part of {DOC} does not have')
    named = {r['where'] for r in rows}
    for t in titles:
        if t not in named:
            probs.append(f'{DOC}: the SDK part\'s paragraph {t!r} has no row in {LIST}: '
                         f'a new SDK entry, which the debt list refuses')
    if ceiling is not None:
        if len(rows) > ceiling:
            probs.append(f'{len(rows)} rows > debt_ceiling {ceiling}: the debt list only shrinks')
        elif len(rows) < ceiling:
            probs.append(f'{len(rows)} rows < debt_ceiling {ceiling}: lower the ceiling (its own commit)')

    leaks = set()
    for m in re.finditer(r'runtime/rs/src/([a-z0-9_]+)\.rs', core_text):
        if m.group(1) in sdk_mods:
            leaks.add(m.group(0))
    for mod in sdk_mods:
        for m in re.finditer(r'\balmide_rt_' + re.escape(mod) + r'_[A-Za-z0-9_]*', core_text):
            leaks.add(m.group(0))
    for leak in sorted(leaks):
        probs.append(f'{DOC}: the runtime-core part names `{leak}`, an SDK module\'s native code; '
                     f'what is trusted of it belongs in the SDK part, as a row of {LIST}, '
                     f'and the list does not grow')

    if base_text is not None:
        bprobs = []
        bceiling, bcore, brows = parse_list(base_text, bprobs, label='base list')
        if bprobs:
            probs += bprobs
        else:
            bids = {r['id'] for r in brows}
            for r in rows:
                if r['id'] not in bids:
                    probs.append(f'{r["id"]} ({r["module"]}): a row the base did not have: '
                                 f'the debt list refuses a new entry (ADR-0046 D2); a new native '
                                 f'function in the standard SDK meets D3-D5 instead')
            if ceiling is not None and ceiling > bceiling:
                probs.append(f'debt_ceiling {ceiling} > the base\'s {bceiling}: the ceiling only comes down')
            for m in sorted(core_mods - bcore):
                probs.append(f'runtime_core_modules gained {m!r}: the runtime core does not grow '
                             f'to take a module off the debt list')
    return probs, rows


def base_list(root, rev):
    if subprocess.run(['git', '-C', root, 'cat-file', '-e', f'{rev}^{{commit}}'],
                      capture_output=True).returncode != 0:
        raise SystemExit(f'::error::sdk-trust-debt: base {rev} is not a commit here (fetch it first)')
    r = subprocess.run(['git', '-C', root, 'show', f'{rev}:{LIST}'], capture_output=True, text=True)
    return r.stdout if r.returncode == 0 else None


def self_test(doc, text, modules):
    done = []

    def expect(what, needle, d=doc, t=text, base=text):
        probs, _ = check(d, t, modules, base)
        if not any(needle in p for p in probs):
            raise SystemExit(f'self-test: {what} was not refused for {needle!r}; got {probs}')
        done.append(what)

    def accept(what, d=doc, t=text, base=text):
        probs, _ = check(d, t, modules, base)
        if probs:
            raise SystemExit(f'self-test: {what} was refused: {probs}')
        done.append(what)

    accept('the committed tree against itself')
    accept('the committed tree with no base list (bootstrap)', base=None)
    probs, rows = check(doc, text, modules, text)
    assert rows, 'self-test: the committed list has no rows'
    last = [l for l in text.splitlines() if l and not l.startswith('#')][-1]
    ceil = int(header(text, 'debt_ceiling'))
    bump = text.replace(f'# debt_ceiling = "{ceil}"', f'# debt_ceiling = "{ceil + 1}"')
    lower = text.replace(f'# debt_ceiling = "{ceil}"', f'# debt_ceiling = "{ceil - 1}"')
    new_row = last.replace(last.split('\t')[0], 'drill-new', 1)
    wheres = [r['where'] for r in rows]
    shared = next(r for r in rows if wheres.count(r['where']) > 1)
    drop = next(l for l in text.splitlines() if l.startswith(shared['id'] + '\t'))

    expect('a new row under a raised ceiling', 'a row the base did not have', t=bump + new_row + '\n')
    expect('a raised ceiling', 'the ceiling only comes down', t=bump + new_row + '\n')
    expect('a new row under the old ceiling', 'rows > debt_ceiling', t=text + new_row + '\n')
    expect('a row renamed to a new id', 'a row the base did not have', t=text.replace(last, new_row))
    expect('a dropped row whose ceiling did not come down', 'lower the ceiling',
           t=text.replace(drop + '\n', ''))
    accept('a dropped row with its ceiling lowered', t=lower.replace(drop + '\n', ''))
    cells = last.split('\t')
    accept('a reworded entry', t=text.replace(last, '\t'.join([cells[0], cells[1], 'reworded', cells[3]])))
    expect('a row of a runtime-core module', 'a runtime-core module',
           t=text.replace(last, '\t'.join([cells[0], 'string', cells[2], cells[3]])))
    expect('a row naming no paragraph', 'does not have',
           t=text.replace(last, '\t'.join(cells[:3] + ['No such paragraph'])))
    core_line = re.search(r'^# runtime_core_modules = "([^"]*)"', text, re.M).group(0)
    grown_core = text.replace(core_line, core_line[:-1] + ' ' + cells[1] + '"')
    expect('a module moved into the runtime core', 'runtime_core_modules gained', t=grown_core)
    expect('a runtime-core module no list declares', 'no stdlib module list declares',
           t=text.replace(core_line, core_line[:-1] + ' drillmod"'))
    sdk_at = doc.index(SDK_HEADING)
    new_para = '\n\n**Native drill host calls.** TRUSTED: the drill code.\n'
    hist = doc.index('\n## ', sdk_at + 3)
    expect('an SDK paragraph no row names', 'has no row', d=doc[:hist] + new_para + doc[hist:])
    leak_file = '\n\nTRUSTED: `runtime/rs/src/http.rs` does what it says.\n'
    expect('an SDK runtime file named in the runtime core', 'runtime/rs/src/http.rs',
           d=doc[:sdk_at] + leak_file + doc[sdk_at:])
    leak_sym = '\n\nTRUSTED: `almide_rt_process_exec` runs what it is given.\n'
    expect('an SDK host symbol named in the runtime core', 'almide_rt_process_exec',
           d=doc[:sdk_at] + leak_sym + doc[sdk_at:])
    accept('a runtime-core file named in the runtime core',
           d=doc[:sdk_at] + '\n\n`runtime/rs/src/list.rs` and `almide_rt_list_len`.\n' + doc[sdk_at:])
    expect('a document without the SDK part', 'expected one',
           d=doc.replace(SDK_HEADING, '## Something else'))
    expect('a list without its ceiling', 'no `# debt_ceiling',
           t=text.replace(f'# debt_ceiling = "{ceil}"', ''))
    print(f'sdk-trust-debt self-test: {len(done)} cases; growth, a raised ceiling, a stale ceiling, '
          f'a core leak and an unlisted SDK paragraph refused, shrink/reword/bootstrap accepted')
    return 0


def main(argv):
    root = os.environ.get('SDK_TRUST_DEBT_ROOT', ROOT)
    doc = read(root, DOC)
    text = read(root, LIST)
    modules = stdlib_modules(read(root, MODULES))
    if argv == ['--self-test']:
        return self_test(doc, text, modules)
    base = None
    if argv:
        if len(argv) != 2 or argv[0] != '--base':
            print(__doc__, file=sys.stderr)
            return 2
        base = base_list(root, argv[1])
        if base is None:
            print(f'sdk-trust-debt: {LIST} is new at {argv[1]}: bootstrap, the growth checks start here')
    probs, rows = check(doc, text, modules, base)
    if probs:
        print(f'::error::sdk-trust-debt: {len(probs)} problem(s)', file=sys.stderr)
        for p in probs:
            print(f'  {p}', file=sys.stderr)
        return 1
    mods = sorted({r['module'] for r in rows})
    print(f'sdk-trust-debt: {len(rows)} SDK-module entries over {len(mods)} modules '
          f'({", ".join(mods)}), none new; the runtime core names no SDK module\'s native code')
    return 0


if __name__ == '__main__':
    sys.exit(main(sys.argv[1:]))
