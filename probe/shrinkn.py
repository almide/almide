import sys,subprocess,re,tempfile,concurrent.futures as cf
alm,gen,seed,want=sys.argv[1:5]; bare=len(sys.argv)>5
PRE='fn okay[T](x: T) -> Result[T, String] = ok(x)\n'
def strip(s):
    while True:
        m=re.search(r'(?:(?<=, )|(?<=f\d\())\(\((?=x\d+: )',s)
        if not m: return s
        d=0
        for i in range(m.start(),len(s)):
            d+=(s[i]=='(')-(s[i]==')')
            if d==0: break
        s=s[:m.start()]+s[m.start()+1:i]+s[i+1:]
def src(r):
    t=r[4].replace('\\n','\n')
    return PRE+(strip(t) if bare else t)+f'\neffect fn main() -> Unit = println(p{seed}show())\n'
def sig(r):
    f=tempfile.mkdtemp()+'/p.almd'; open(f,'w').write(src(r))
    try: p=subprocess.run([alm,'check',f],capture_output=True,text=True,timeout=8)
    except subprocess.TimeoutExpired: return 'HANG'
    if p.returncode:
        if r[2]=='refuse': return 'agree'
        m=re.findall(r'error\[(E\d+)\]',p.stdout+p.stderr); return m[0] if m else 'other'
    if r[2]=='refuse': return 'ACCEPT'
    p=subprocess.run([alm,'run',f,'--target','rust'],capture_output=True,text=True,timeout=120,env=dict(__import__('os').environ,ALMIDE_CERTIFY_OWNERSHIP='off'))
    if r[2]=='abort': return 'agree' if p.returncode==1 else 'VALUE'
    if p.returncode:
        m=re.search(r'error.*?\[(E\d+)\]',p.stderr+p.stdout); return 'N:'+m[1] if m else 'RUN'
    return 'agree' if p.stdout.rstrip('\n')==r[3].rstrip('\n') else 'VALUE'
def rows(*a):
    o=subprocess.run([gen,*map(str,a)],capture_output=True,text=True).stdout
    return [l.split('\t') for l in o.rstrip('\n').split('\n') if l]
if __name__=='__main__':
    cur=rows(seed,1)[0]; path=[]
    assert sig(cur)==want,sig(cur)
    while True:
        c=sorted([r for r in rows('smaller',seed,*path) if len(r[4])<len(cur[4]) and r[2]!='BROKEN'],key=lambda r:len(r[4]))
        hit=None
        with cf.ThreadPoolExecutor(8) as ex:
            for i in range(0,len(c),24):
                b=c[i:i+24]
                for r,s in zip(b,ex.map(sig,b)):
                    if s==want: hit=r; break
                if hit: break
        if not hit: break
        path.append(int(hit[0])); cur=hit
    print(f'== {seed} {want} model: {cur[2]} {cur[3]}'); print(src(cur))
