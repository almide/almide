import sys,subprocess,tempfile,re,collections,gzip,concurrent.futures as cf
alm=sys.argv[1]
def run(*a):
    try: p=subprocess.run([alm,*a],capture_output=True,text=True,timeout=20)
    except subprocess.TimeoutExpired: return 99,'','error: HANG '+a[0]
    return p.returncode,p.stdout,p.stderr
def judge(r):
    f=tempfile.mkdtemp()+'/p.almd'
    open(f,'w').write('fn okay[T](x: T) -> Result[T, String] = ok(x)\n'+r[4].replace('\\n','\n')+f'\neffect fn main() -> Unit = println(p{r[0]}show())\n')
    c,o,e=run('check',f)
    if c:
        if r[2]=='refuse' and c!=99: return r,'agree',''
        return r,'HANG' if c==99 else 'REFUSED',' | '.join(sorted(set(re.findall(r'^error.*',o+e,re.M))))[:400]
    if r[2]=='refuse': return r,'ACCEPT',r[1]
    c,o,e=run('run',f,'--target','wasm','--allow-incomplete-verification')
    if r[2]=='abort': return r,'agree' if c==1 else 'VALUE',''
    if c: return r,'WASM',e.replace('\n',' ')[:400]
    return (r,'agree','') if o.rstrip('\n')==r[3] else (r,'VALUE',f'want {r[3]} got {o}')
C=collections.Counter()
R=[l.rstrip('\n').split('\t') for l in gzip.open('probe/rows.tsv.gz','rt')]
with cf.ThreadPoolExecutor(8) as ex:
    for r,k,d in ex.map(judge,R):
        C[k]+=1
        if k!='agree': print('@@',r[0],r[1],k,d.replace('\n',' '),sep='\t')
print('@@ #',dict(C))
