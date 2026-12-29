import subprocess,time,statistics,shutil,os,sys
N=int(sys.argv[1]); B={'before':sys.argv[2],'now':sys.argv[3]}; ROUNDS=int(sys.argv[4]); DEL=int(sys.argv[5]); T={}
def make(d):
    shutil.rmtree(d,ignore_errors=True)
    for i in range(N):
        if i%1000==0: os.makedirs(f'{d}/{i//1000}')
        p=f'{d}/{i//1000}/{i}.log'
        with open(p,'w') as f: f.write(f'{i} a line of a small log\n')
        os.utime(p,(1e9,1e9))
def run(c,n,a):
    t=time.perf_counter(); r=subprocess.run([B[n],*a],capture_output=True,text=True); t=time.perf_counter()-t; assert r.returncode==0,(a,r.stderr[-500:]); T.setdefault((c,n),[]).append(t); return r.stdout
make('sp'); run('warm up','now',['pack','sp','-o','sp.glass','--force'])
for i in range(ROUNDS):
    for c,a in {'pack':['pack','sp','-o','x.glass','--force'],'pack --verify':['pack','sp','-o','x.glass','--force','--verify'],'verify with folder':['verify','sp.glass','sp']}.items():
        for n in (B if i%2 else list(B)[::-1]): run(c,n,a)
for i in range(DEL):
    for n in (B if i%2 else list(B)[::-1]):
        make('del')
        if os.path.exists('del.glass'): os.remove('del.glass')
        run('pack --delete-originals',n,['pack','del','-o','del.glass','--delete-originals']); assert not os.path.exists('del')
for c in dict.fromkeys(k[0] for k in T):
    if c=='warm up': continue
    x,y=T[c,'before'],T[c,'now']; m=statistics.median
    print(f'COST {c}: before {m(x):.3f} s (least {min(x):.3f}), now {m(y):.3f} s (least {min(y):.3f}), median {100*(m(y)/m(x)-1):+.1f}%, least {100*(min(y)/min(x)-1):+.1f}%, {len(x)} runs each',flush=True)
