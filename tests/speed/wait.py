# continuous updates like the real client: how long after a change does the picture arrive?
import sys,time,struct; sys.path.insert(0,'.'); import rfb
c=rfb.C(sys.argv[1],[50,7,0,-26,-254,-224,-308,-223,-239,-312,-313]); c.ask(0); got=[]; c.update(); t0=time.time(); on=False
while time.time()-t0<float(sys.argv[3]):
    if c.cont and not on: c.k.sendall(struct.pack('>BBHHHH',150,1,0,0,c.w,c.h)); on=True
    if not on: c.ask(1)
    n=c.n
    try: c.update()
    except Exception as e: break
    got.append((time.time(),c.n-n))
ch=[float(x) for x in open(sys.argv[2]).read().split()]; d=[]; size=[]
for a in ch[2:-1]:
    if a<t0+.5: continue
    b=[g for g in got if g[0]>a and g[1]>2000]
    if b and b[0][0]-a<.4: d.append((b[0][0]-a)*1000); size.append(b[0][1])
d.sort(); print(f'{sys.argv[4]:28} changes {len(d)}, middle {d[len(d)//2]:.0f} ms, slow ones (9 of 10 are faster) {d[int(len(d)*.9)]:.0f} ms, {sum(size)/len(size)/1e6:.2f} MB, updates {len(got)}')
if len(sys.argv) > 5:
    for a in ch[2:-1]:
        if a < t0 + .5: continue
        n = [(round((g[0] - a) * 1000), g[1] // 1000) for g in got if a - .05 < g[0] < a + .45]
        print('  ', n)
