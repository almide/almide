#!/usr/bin/env python3
"""Rust sources stay without removable comments.

    check-comments.py              refuse a removable comment outside PENDING, the
                                   files that open branches were editing
    check-comments.py --fix DIR    remove the removable comments under DIR
    check-comments.py --self-test

Kept: `SAFETY` or `# Safety` to the end of its paragraph, a license or generated-file header,
the `@marker:`, `@feature`, `fresh-fn:` and `sanctioned:` marks that tests and gates read, `///`
on a `pub` item or a member of one, `///` in a file that derives clap help from it,
and the `//!` of a mod.rs or lib.rs. Generated and vendored files are not read.
A why that the code cannot show goes in the name, the type, a test, or the commit
message.
"""
import glob
import os
import sys
import re
def lex(s):
    i=0;n=len(s)
    raw=re.compile(r'(?:b|c)?r(#*)"'); ch=re.compile(r"b?'(?:\\(?:x[0-9a-fA-F]{2}|u\{[^}]*\}|.)|[^\\'\n])'")
    while i<n:
        if s.startswith('//',i):
            j=s.find('\n',i); j=n if j<0 else j
            t=s[i:j]; doc=(t.startswith('///') and not t.startswith('////')) or t.startswith('//!')
            yield('doc' if doc else 'line',i,j); i=j; continue
        if s.startswith('/*',i):
            d=1;j=i+2
            while d:
                if s.startswith('/*',j): d+=1;j+=2
                elif s.startswith('*/',j): d-=1;j+=2
                else: j+=1
            yield('block',i,j); i=j; continue
        c=s[i]; prev=s[i-1] if i else ' '
        if not (prev.isalnum() or prev=='_'):
            m=raw.match(s,i)
            if m:
                e='"'+m[1]; j=s.index(e,m.end())+len(e); yield('str',i,j); i=j; continue
        if c=='"':
            j=i+1
            while s[j]!='"': j+=2 if s[j]=='\\' else 1
            yield('str',i,j+1); i=j+1; continue
        if c=="'":
            m=ch.match(s,i)
            if m: yield('chr',i,m.end()); i=m.end(); continue
        i+=1


KEEP = re.compile(r'SAFETY|# Safety|@[a-z-]+:|fresh-fn:|sanctioned: |^//\s*@[a-z_]+\s*$')
HEADER = re.compile(r'Copyright|Permission to use|SPDX-|^//\s*(?:@generated|GENERATED)\b', re.M)
HELP = re.compile(r'derive\([^)]*\b(?:Parser|Subcommand|Args|ValueEnum)\b')
NOT_OURS = re.compile(r'(?:^|/)generated/|(?:^|/)target/|/libm(?:_p\d)?\.rs$')
def kept_paragraphs(s,toks):
    kept=set(); run=[]
    def close():
        text='\n'.join(s[a:b] for a,b in run)
        if HEADER.search(text): kept.update(a for a,_ in run)
        else:
            first=next((n for n,(a,b) in enumerate(run) if re.search('SAFETY|# Safety',s[a:b])),None)
            if first is not None: kept.update(a for a,_ in run[first:])
    for k,a,b in toks:
        if k in('str','chr'): continue
        own=s[s.rfind('\n',0,a)+1:a].strip()==''
        if not(run and own and s[run[-1][1]:a].strip()=='' and s.count('\n',run[-1][1],a)==1): close(); run=[]
        run.append((a,b))
    close()
    return kept
def documents_pub(s,i):
    while i<len(s):
        j=s.find('\n',i); j=len(s) if j<0 else j
        l=s[i:j].strip()
        if l=='' or l.startswith(('//','#[')): i=j+1; continue
        return l.startswith('pub ')
    return False
def pub_bodies(s):
    toks=[(a,b) for k,a,b in lex(s)]
    code=list(s)
    for a,b in toks:
        for i in range(a,b):
            if code[i]!='\n': code[i]=' '
    code=''.join(code); out=[]
    for m in re.finditer(r'\bpub\s+(?:enum|struct|trait)\s+\w+[^;{(]*\{',code):
        d=1;i=m.end()
        while d: d+={'{':1,'}':-1}.get(code[i],0); i+=1
        out.append((m.end(),i))
    return out
def strip(s, keep_mod):
    spans=pub_bodies(s); cut=[]; toks=list(lex(s)); kept=kept_paragraphs(s,toks); helped=HELP.search(s)
    for k,a,b in toks:
        if k in('str','chr') or a in kept: continue
        t=s[a:b]
        if KEEP.search(t): continue
        if k=='doc':
            if helped and t.startswith('///'): continue
            if t.startswith('//!'):
                if keep_mod: continue
            elif documents_pub(s,b+1) or any(x<=a<y for x,y in spans): continue
        ls=s.rfind('\n',0,a)+1; le=s.find('\n',b); le=len(s) if le<0 else le
        if s[ls:a].strip()=='' and s[b:le].strip()=='': cut.append((ls,min(le+1,len(s)),True))
        elif s[b:le].strip()=='': cut.append((len(s[:a].rstrip(' \t')),b,False))
        else: cut.append((a,b,False))
    out=[];p=0;blank=set()
    for a,b,own in cut:
        out.append(s[p:a]); p=b
        if own: blank.add(sum(x.count('\n') for x in out))
    out.append(s[p:]); r=''.join(out)
    strs=set()
    for k,a,b in lex(r):
        if k=='str': strs.update(range(r.count('\n',0,a)+1,r.count('\n',0,b)+1))
    L=r.split('\n'); res=[]
    for i,l in enumerate(L):
        if i not in strs and l.strip()=='' and i>=0:
            near=any(j in blank for j in(i-1,i,i+1))
            prev=res[-1] if res else None
            if near and (prev is None or prev.strip()=='' or prev.rstrip().endswith('{')): continue
        res.append(l)
    return '\n'.join(res), len(cut)


CLEAN = ("crates", "runtime", "src", "tests", "tools")
PENDING = frozenset("""
crates/almide-codegen/src/pass_borrow_inference_call_sites.rs
crates/almide-codegen/src/walker/expressions_calls_binops.rs
crates/almide-codegen/src/walker/expressions_control.rs
crates/almide-codegen/src/walker/expressions.rs
crates/almide-codegen/src/walker/mod.rs
crates/almide-codegen/src/walker/program_render.rs
crates/almide-driver/src/lib.rs
crates/almide-driver/src/test_progress.rs
crates/almide-driver/src/test_runner.rs
crates/almide-frontend/src/attr_vocab.rs
crates/almide-frontend/src/check/infer.rs
crates/almide-frontend/src/check/intrinsic_authority.rs
crates/almide-frontend/src/check/mod.rs
crates/almide-frontend/src/concurrent_reach.rs
crates/almide-ir/src/annotations.rs
crates/almide-ir/src/lib.rs
crates/almide-ir/src/mut_param_err_carry.rs
crates/almide-ir/src/mut_param_option_bang.rs
crates/almide-ir/src/mut_param_unpropagated.rs
crates/almide-ir/src/mut_param.rs
crates/almide-mir/src/lower/calls_b.rs
crates/almide-mir/src/lower/calls_p3.rs
crates/almide-mir/src/lower/desugar_c.rs
crates/almide-mir/src/lower/mod_p2.rs
crates/almide-rt-core/src/wasmhost_code_core.rs
crates/almide-rt-core/src/wasmhost_core.rs
crates/almide-rt-core/src/wasmhost_limits_core.rs
crates/almide-rt-core/src/wasmhost_net_core.rs
crates/almide-rt-core/src/wasmhost_prepared_core.rs
crates/almide-rt-core/src/wasmhost_replace_core.rs
crates/almide-rt-core/src/wasmhost_serve_core.rs
crates/almide-wasm-run/tests/wasmhost_serve.rs
crates/almide-wasm/examples/emit_structural_bundle.rs
crates/almide-wasm/src/bytes_rw.rs
crates/almide-wasm/src/inline_calls/readers.rs
crates/almide-wasm/src/rebind_move.rs
crates/almide-wasm/src/stmts.rs
crates/almide-wasm/tests/byte_reader_inline.rs
crates/almide-wasm/tests/closure_mut_capture.rs
crates/almide-wasm/tests/witness_cells.rs
src/cli/commands.rs
src/cli/test_output.rs
src/cli/test_wasm.rs
src/wasm_leg.rs
src/wasm_route.rs
tests/assert_aborts_runner_test.rs
tests/capital_module_var_mut_test.rs
tests/lambda_bang_stays_in_lambda_test.rs
tests/module_bytes_var_arg_test.rs
tests/mut_param_option_bang_test.rs
tests/mut_param_scalar_cell_test.rs
tests/mut_param_shared_heap_cell_test.rs
tests/package_grants_test.rs
tests/stdlib_only_attributes_test.rs
tests/test_wasm_leg_runner_test.rs
tests/wasm_test_filter_parity_test.rs
tests/wasm_test_progress_report_test.rs
tests/wasmhost_ceilings_test.rs
tests/wasmhost_replace_test.rs
""".split())
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))


def rust_files(directory):
    found = sorted(glob.glob(f"{directory}/**/*.rs", recursive=True))
    if not found:
        raise SystemExit(f"::error::check-comments: no .rs file under {directory}; the directory moved")
    return [path for path in found if not NOT_OURS.search(path)]


def strip_file(path, text):
    return strip(text, os.path.basename(path) in {"mod.rs", "lib.rs"})


def self_test():
    kept = ('// SAFETY: p is live\n// @contract: C-001\n/// The API.\n#[inline]\npub fn f() {}\n'
            'pub enum E {\n    /// A member.\n    A,\n}\nconst U: &str = "http://x"; // @pass: fold\n'
            '/// # Safety\n/// The input holds eight.\nunsafe fn g() {}\n// SAFETY: p is live\n// for the whole call.\nconst V: u8 = 1; // fresh-fn: no params\nconst W: u8 = 1; // @simd\n'
            "const C: char = '\"'; const R: &str = r#\"// \"not\" one\"#;\n")
    failures = [] if strip(kept, False)[0] == kept else ["a comment or literal that stays was changed"]
    for label, text, want in [
        ("a plain line", "fn f() {\n    // why\n    g();\n}\n", "fn f() {\n    g();\n}\n"),
        ("a trailing one", "g(); // why\n", "g();\n"),
        ("a doc on a private fn", "/// Why.\nfn f() {}\n", "fn f() {}\n"),
        ("a doc on a pub(crate) fn", "/// Why.\npub(crate) fn f() {}\n", "pub(crate) fn f() {}\n"),
        ("a module header", "//! Split out.\nfn f() {}\n", "fn f() {}\n"),
        ("a nested block", "g(/* a /* b */ c */ 1);\n", "g( 1);\n"),
    ]:
        got, cut = strip(text, False)
        if got != want or cut != 1:
            failures.append(f"{label}: cut {cut}, got {got!r}")
    for label, text in [
        ("a license header", "// origin: musl\n// Copyright (c) someone\n// Permission to use it is granted.\nfn f() {}\n"),
        ("clap help", "#[derive(Parser)]\nstruct A {\n    /// Shown by --help.\n    a: u8,\n}\n"),
    ]:
        if strip(text, False)[0] != text:
            failures.append(f"{label} was changed")
    if failures:
        print("CHECK-COMMENTS SELF-TEST FAIL", *failures, sep="\n  ", file=sys.stderr)
        return 1
    print("check-comments self-test OK: 6 comments removed, the kept kinds and the literals untouched")
    return 0


def main(argv):
    if argv == ["--self-test"]:
        return self_test()
    if len(argv) == 2 and argv[0] == "--fix":
        for path in rust_files(argv[1]):
            text = open(path, encoding="utf-8").read()
            new, cut = strip_file(path, text)
            if cut:
                open(path, "w", encoding="utf-8").write(new)
                print(f"{path}: {cut} removed")
        return 0
    if argv:
        raise SystemExit(__doc__)
    bad = []
    for directory in CLEAN:
        for path in rust_files(f"{ROOT}/{directory}"):
            if os.path.relpath(path, ROOT) in PENDING:
                continue
            cut = strip_file(path, open(path, encoding="utf-8").read())[1]
            if cut:
                bad.append(f"{os.path.relpath(path, ROOT)}: {cut} removable comment(s)")
    if bad:
        print("CHECK-COMMENTS FAIL", *bad, sep="\n  ", file=sys.stderr)
        print("Put the why in the code, a test or the commit message, then run: "
              "python3 scripts/check-comments.py --fix <directory>", file=sys.stderr)
        return 1
    print(f"check-comments OK: no removable comment under {', '.join(CLEAN)} ({len(PENDING)} file(s) pending)")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
