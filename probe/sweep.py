import sys,subprocess,tempfile,re,collections,gzip,concurrent.futures as cf
alm=sys.argv[1]
BIG=['--budget','type_size=1000000']
def run(*a):
    try: p=subprocess.run([alm,*a],capture_output=True,text=True,timeout=20)
    except subprocess.TimeoutExpired: return 99,'','error: HANG '+a[0]
    return p.returncode,p.stdout,p.stderr
def judge(r):
    f=tempfile.mkdtemp()+'/p.almd'
    open(f,'w').write('fn okay[T](x: T) -> Result[T, String] = ok(x)\n'+r[4].replace('\\n','\n')+f'\neffect fn main() -> Unit = println(p{r[0]}show())\n')
    c,o,e=run('check',f)
    big=[]
    errs=set(re.findall(r'^error.*',o+e,re.M))
    if c and errs and all('[E111]' in x for x in errs):
        big=BIG
        c,o,e=run('check',f,*big)
    if c:
        if r[2]=='refuse' and c!=99: return r,'agree',''
        return r,'HANG' if c==99 else 'REFUSED',' | '.join(sorted(set(re.findall(r'^error.*',o+e,re.M))))[:400]
    if r[2]=='refuse': return r,'ACCEPT',r[1]
    c,o,e=run('run',f,'--target','wasm','--allow-incomplete-verification',*big)
    ok='agree-over-budget' if big else 'agree'
    if r[2]=='abort': return r,ok if c==1 else 'VALUE',''
    if c: return r,'WASM',e.replace('\n',' ')[:400]
    return (r,ok,'') if o.rstrip('\n')==r[3] else (r,'VALUE',f'want {r[3]} got {o}')
C=collections.Counter()
R=[l.rstrip('\n').split('\t') for l in gzip.open('probe/rows.tsv.gz','rt')]
with cf.ThreadPoolExecutor(8) as ex:
    for r,k,d in ex.map(judge,R):
        C[k]+=1
        if k not in ('agree','agree-over-budget'): print('@@',r[0],r[1],k,d.replace('\n',' '),sep='\t')
        if k=='agree-over-budget': print('@@ budget',r[0],sep='\t')
print('@@ #',dict(C))
import os
env=dict(os.environ,ALMIDE_CERTIFY_OWNERSHIP='off')
def native(batch):
    f=tempfile.mkdtemp()+'/p.almd'
    open(f,'w').write('fn okay[T](x: T) -> Result[T, String] = ok(x)\n'+'\n'.join(r[4].replace('\\n','\n') for r in batch)+'\neffect fn main() -> Unit = {\n'+'\n'.join(f'  println("{r[0]}=" + p{r[0]}show())' for r in batch)+'\n}\n')
    try: p=subprocess.run([alm,'run',f,'--target','rust',*BIG],capture_output=True,text=True,timeout=300,env=env)
    except subprocess.TimeoutExpired: return [(batch[0][0],'HANG','')]
    if p.returncode:
        if len(batch)==1: return [(batch[0][0],'NATIVE',' '.join(re.findall(r'error\[?E?\d*\]?.*|panicked.*',re.sub(r'\x1b\[[0-9;]*m','',p.stdout+p.stderr))[:3])[:400])]
        h=len(batch)//2; return native(batch[:h])+native(batch[h:])
    got=dict(l.split('=',1) for l in p.stdout.splitlines() if '=' in l)
    return [(r[0],'NVALUE',f'want {r[3]} got {got.get(r[0])}') for r in batch if got.get(r[0])!=r[3]]
V=[r for r in R if r[2]=='value']
B=[V[i:i+40] for i in range(0,len(V),40)]
n=0
with cf.ThreadPoolExecutor(4) as ex:
    for out in ex.map(native,B):
        for s,k,d in out: n+=1; print('@@',s,'-',k,d.replace('\n',' '),sep='\t',flush=True)
print('@@ # native',len(V),'wrong',n)
