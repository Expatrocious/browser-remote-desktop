# how long after a page of text has changed (pages.sh) the whole new page is at the other end: after.py <socket> <sec> <label>
# counts from the first small sign of the change; compare two versions only over the same line.py
import sys, time, struct, rfb
c = rfb.C(sys.argv[1], [50, 0, -224, -308, -223, -239, -312, -313, -26]); c.k.settimeout(5); c.ask(0); on = False; t0 = time.time(); ev = []; k = []
while time.time() - t0 < float(sys.argv[2]):
    if c.cont and not on: c.k.sendall(struct.pack('>BBHHHH', 150, 1, 0, 0, c.w, c.h)); on = True
    while len(c.b) < 1: c.b += c.k.recv(1); c.n += 1
    a = time.time(); n = len(k); c.update(k)
    if len(k) > n: ev.append((a, time.time(), len(k[-1])))
big = sorted((b - a) * 1000 for a, b, s in ev[2:] if s > 90000); print(f'{sys.argv[3]:24} {len(big)} page changes, {sum(s for *_, s in ev if s > 90000) / max(1, sum(s > 90000 for *_, s in ev)) / 1024:.0f} KB each, on the line for {big[len(big) // 2] if big else 0:.0f} ms')
