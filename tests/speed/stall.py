# one long connection, the screen changes every 0.41 s: every wait of more than 0.6 s is a freeze
import sys, time, struct, rfb
path, sec, h264 = sys.argv[1], float(sys.argv[2]), sys.argv[3] != 'still'
c = rfb.C(path, ([50] if h264 else []) + [7, 0, -26, -254, -224, -308, -223, -239, -312, -313]); c.k.settimeout(9); t0 = time.time(); c.ask(0); on = False; last = t0; gaps = []; u = 0
try:
    while time.time() - t0 < sec:
        if c.cont and not on: c.k.sendall(struct.pack('>BBHHHH', 150, 1, 0, 0, c.w, c.h)); on = True
        elif not on and u: c.ask(1)
        c.update(); u += 1; n = time.time()
        if n - last > .6: gaps.append(f'{n - last:.1f} s at {last - t0:.0f}')
        last = n
except TimeoutError: gaps.append(f'FOR GOOD at {last - t0:.0f} s')
print(f'{sys.argv[4]:14} {u} pictures in {time.time() - t0:.0f} s, freezes: {len(gaps)} {gaps[:8]}')
