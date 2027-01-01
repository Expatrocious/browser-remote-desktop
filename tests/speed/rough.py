# rough treatment: connects again and again, changes the quality, asks for whole pictures and hangs up at any moment (also in the middle of a picture)
import sys, time, random, struct, rfb
path, sec = sys.argv[1], float(sys.argv[2]); random.seed(7); t0 = time.time(); n = u = 0; bad = []
while time.time() - t0 < sec:
    try:
        c = rfb.C(path, [50, 7, 0, -224, -308, -223, -239, -312, -313, -32 + random.randint(0, 9)]); c.k.settimeout(3); c.ask(0); on = False; end = time.time() + random.choice([0, .02, .1, .15, .3, .8]); n += 1
        while time.time() < end:
            if c.cont and not on: c.k.sendall(struct.pack('>BBHHHH', 150, 1, 0, 0, c.w, c.h)); on = True
            if random.random() < .1: c.encodings([50, 7, 0, -224, -308, -223, -239, -312, -313, -32 + random.randint(0, 9)])
            if random.random() < .1 or not on: c.ask(random.random() < .5)
            c.update(); u += 1
        c.k.close()
    except TimeoutError: bad.append('no picture for 3 s')
    except (EOFError, ConnectionError) as e: bad.append(repr(e)); time.sleep(.2)
    if len(bad) > 5: break
print(f'rough: {n} connections, {u} pictures, trouble: {len(bad)} {bad[:3]}')
