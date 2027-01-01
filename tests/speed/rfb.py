# A small VNC client for measuring: reads every picture and throws it away. Sends no keys and no mouse.
import socket, struct


class C:
    def __init__(s, path, encs):
        s.k = socket.socket(socket.AF_UNIX); s.k.settimeout(8.0); s.k.connect(path); s.b = b''; s.n = 0
        s.rd(12); s.k.sendall(b'RFB 003.008\n'); t = s.rd(s.rd(1)[0]); assert 1 in t, ('auth types', list(t))
        s.k.sendall(b'\x01'); assert s.rd(4) == b'\0\0\0\0'
        s.k.sendall(b'\x01'); s.w, s.h = struct.unpack('>HH', s.rd(4)); s.rd(16); s.rd(struct.unpack('>I', s.rd(4))[0])
        s.k.sendall(struct.pack('>BxxxBBBBHHHBBBxxx', 0, 32, 24, 0, 1, 255, 255, 255, 0, 8, 16)); s.cont = False; s.encodings(encs)

    def encodings(s, encs): s.k.sendall(struct.pack('>BxH', 2, len(encs)) + b''.join(struct.pack('>i', e) for e in encs))

    def rd(s, n):
        while len(s.b) < n:
            d = s.k.recv(1 << 20)
            if not d: raise EOFError
            s.b += d; s.n += len(d)
        r, s.b = s.b[:n], s.b[n:]; return r

    def ask(s, inc): s.k.sendall(struct.pack('>BBHHHH', 3, inc, 0, 0, s.w, s.h))

    def clen(s):
        n = 0
        for i in range(3):
            c = s.rd(1)[0]; n |= (c & (0x7f if i < 2 else 0xff)) << (7 * i)
            if i < 2 and not c & 0x80: break
        return n

    def tight(s, w, h):
        c = s.rd(1)[0] >> 4
        if c == 8: s.rd(3)
        elif c in (9, 10): s.rd(s.clen())
        else:
            f = s.rd(1)[0] if c & 4 else 0; bpl = w * 3
            if f == 1: n = s.rd(1)[0] + 1; s.rd(n * 3); bpl = (w + 7) // 8 if n == 2 else w
            z = bpl * h; s.rd(z if z < 12 else s.clen())

    def update(s, keep=None):
        while 1:
            t = s.rd(1)[0]
            if t == 0: break
            elif t == 2: pass
            elif t == 3: s.rd(3); s.rd(struct.unpack('>I', s.rd(4))[0])
            elif t == 150: s.cont = True
            elif t == 248:
                s.rd(3); fl = struct.unpack('>I', s.rd(4))[0]; p = s.rd(s.rd(1)[0])
                if fl & 0x80000000: s.k.sendall(struct.pack('>BxxxIB', 248, fl & 3, len(p)) + p)
            else: raise Exception('message %d' % t)
        s.rd(1); n = struct.unpack('>H', s.rd(2))[0]; kinds = {}; i = 0
        while i < n:
            x, y, w, h, e = struct.unpack('>HHHHi', s.rd(12)); i += 1; kinds[e] = kinds.get(e, 0) + 1
            if e == -224: break
            if e == 7: s.tight(w, h)
            elif e == 50:
                l, f = struct.unpack('>II', s.rd(8)); d = s.rd(l)
                if keep is not None: keep.append(d)
            elif e == 0: s.rd(w * h * 4)
            elif e == -308: k = s.rd(4)[0]; s.rd(16 * k); s.w, s.h = w, h
            elif e == -223: s.w, s.h = w, h
            elif e == -239: s.rd(w * h * 4 + (w + 7) // 8 * h)
            else: raise Exception('encoding %d' % e)
        return kinds
