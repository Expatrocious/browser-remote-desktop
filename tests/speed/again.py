# connects N times one after the other: does every connection get pictures while the screen keeps changing?
import sys, time, struct, rfb
path, n, sec, h264, cont = sys.argv[1], int(sys.argv[2]), float(sys.argv[3]), sys.argv[4] != 'still', sys.argv[5:] != ['asked']
for i in range(n):
    c = rfb.C(path, ([50] if h264 else []) + [7, 0, -26, -254, -224, -308, -223, -239, -312, -313]); c.k.settimeout(1.2); t0 = time.time(); c.ask(0); u = 0; gap = 0; last = t0; on = False; kinds = {}
    while time.time() - t0 < sec:
        if cont and c.cont and not on: c.k.sendall(struct.pack('>BBHHHH', 150, 1, 0, 0, c.w, c.h)); on = True
        elif not on and u: c.ask(1)
        try: k = c.update()
        except TimeoutError: break
        u += 1; kinds.update(k); gap = max(gap, time.time() - last); last = time.time()
    c.k.close(); print(f'connection {i + 1}: {u} pictures in {time.time() - t0:.1f} s, longest wait {max(gap, time.time() - last) * 1000:.0f} ms' + ('   <-- STOPPED' if time.time() - last > 1.1 else ''), kinds)
