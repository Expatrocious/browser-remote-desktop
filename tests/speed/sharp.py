# light while moving, sharp when still: sizes and times of the pictures after each change of pages.sh (two full pages of text in turn),
# and how close the end result is to the screen (PSNR of the last decoded picture against a screenshot; 50 and more = cannot be told apart)
import sys, time, struct, subprocess, rfb
path, sec, label = sys.argv[1], float(sys.argv[2]), sys.argv[3]; q = int(sys.argv[4]) if len(sys.argv) > 4 else 6
c = rfb.C(path, [50, 0, -224, -308, -223, -239, -312, -313, -32 + q]); k = []; t0 = time.time(); c.ask(0); on = False; ev = []; c.k.settimeout(3)
while time.time() - t0 < sec:
    if c.cont and not on: c.k.sendall(struct.pack('>BBHHHH', 150, 1, 0, 0, c.w, c.h)); on = True
    n = len(k)
    try: c.update(k)
    except TimeoutError: break
    if len(k) > n: ev.append((time.time() - t0, len(k[-1]) / 1024))
groups = []
for t, s in ev:
    if groups and t - groups[-1][-1][0] < .35: groups[-1].append((t, s))
    else: groups.append([(t, s)])
for g in groups[:6]: print(f'{label}: at {g[0][0]:5.2f} s: ' + ' '.join(f'{s:.0f}' for t, s in g) + f' KB, sharp after {1000 * (g[-1][0] - g[0][0]):.0f} ms')
if len(sys.argv) > 5:
    subprocess.run(sys.argv[5], shell=True)
    open('/run/user/1000/vnctest/' + label + '.h264', 'wb').write(b''.join(k))
