#!/usr/bin/env python3
"""Minimal RFB 3.8 server for testing the browser client without touching the real desktop.

usage: fake_rfb.py SOCKET LOGFILE CLIPFILE
 - 1920x1080, security None, acks QEMU extended keys (-258) and extended mouse buttons (-316)
 - the picture names its own pixels: red = x % 256, green = y % 256, blue = (x // 256) * 16 + y // 256,
   so a test can read back which desktop pixel was drawn where
 - logs every client input message as a JSON line in LOGFILE
 - when CLIPFILE appears, sends its text as ServerCutText and deletes it
"""
import asyncio, json, os, struct, sys

SOCK, LOG, CLIP = sys.argv[1:4]
W, H = 1920, 1080


def picture():
    # noVNC asks for RGBX bytes (red first)
    frame = bytearray(W * H * 4)
    red = bytes(x % 256 for x in range(W))
    blue = [bytes((x // 256) * 16 + k for x in range(W)) for k in range(H // 256 + 1)]
    for y in range(H):
        o = y * W * 4
        frame[o:o + W * 4:4] = red
        frame[o + 1:o + W * 4:4] = bytes([y % 256]) * W
        frame[o + 2:o + W * 4:4] = blue[y // 256]
    return bytes(frame)


def log(obj):
    with open(LOG, "a") as f:
        f.write(json.dumps(obj) + "\n")


async def handle(reader, writer):
    async def rx(n):
        return await reader.readexactly(n)
    try:
        writer.write(b"RFB 003.008\n"); await writer.drain()
        await rx(12)
        writer.write(bytes([1, 1])); await writer.drain()          # one security type: None
        await rx(1)
        writer.write(struct.pack(">I", 0))                          # SecurityResult OK
        await rx(1)                                                  # ClientInit
        name = b"FakeVNC"
        writer.write(struct.pack(">HH", W, H) + struct.pack(">BBBBHHHBBBxxx", 32, 24, 0, 1, 255, 255, 255, 16, 8, 0)
                     + struct.pack(">I", len(name)) + name)
        await writer.drain()
        log({"t": "connected"})
        sent_full = False
        pending_reply = [False]
        acked = False

        async def clip_watch():
            while True:
                await asyncio.sleep(0.2)
                if os.path.exists(CLIP):
                    try:
                        text = open(CLIP, encoding="utf-8").read()
                        os.unlink(CLIP)
                    except OSError:
                        continue
                    data = text.encode("latin-1", "replace")
                    writer.write(struct.pack(">BxxxI", 3, len(data)) + data)
                    await writer.drain()
        watcher = asyncio.create_task(clip_watch())

        while True:
            mt = (await rx(1))[0]
            if mt == 0:                                   # SetPixelFormat
                await rx(19)
            elif mt == 2:                                 # SetEncodings
                _, n = struct.unpack(">BH", await rx(3))
                encs = list(struct.unpack(">" + "i" * n, await rx(4 * n)))
                log({"t": "encodings", "encs": encs})
                if not acked:
                    acked = True
                    rects = [e for e in (-258, -316) if e in encs]
                    if rects:
                        msg = struct.pack(">BxH", 0, len(rects))
                        for e in rects:
                            msg += struct.pack(">HHHHi", 0, 0, 0, 0, e)
                        writer.write(msg); await writer.drain()
            elif mt == 3:                                 # FramebufferUpdateRequest
                inc, x, y, w, h = struct.unpack(">BHHHH", await rx(9))
                if not sent_full:
                    sent_full = True
                    # the whole screen as one raw rect
                    writer.write(struct.pack(">BxH", 0, 1) + struct.pack(">HHHHi", 0, 0, W, H, 0) + picture())
                    await writer.drain()
                elif not pending_reply[0]:
                    # answer incremental requests later without blocking the reader
                    pending_reply[0] = True
                    async def reply():
                        await asyncio.sleep(0.25)
                        pending_reply[0] = False
                        writer.write(struct.pack(">BxH", 0, 0)); await writer.drain()
                    asyncio.create_task(reply())
            elif mt == 4:                                 # KeyEvent
                down, key = struct.unpack(">BxxI", await rx(7))
                log({"t": "key", "down": bool(down), "keysym": key})
            elif mt == 5:                                 # PointerEvent (maybe extended)
                mask, x, y = struct.unpack(">BHH", await rx(5))
                if mask & 0x80:
                    hi = (await rx(1))[0]
                    full = (mask & 0x7f) | (hi << 7)
                    log({"t": "ptr", "mask": full, "x": x, "y": y, "ext": True})
                else:
                    log({"t": "ptr", "mask": mask, "x": x, "y": y})
            elif mt == 6:                                 # ClientCutText
                _, ln = struct.unpack(">3sI", await rx(7))
                if ln & 0x80000000:
                    ln = (-ln) & 0xffffffff if False else (0x100000000 - ln)
                    data = await rx(ln)
                    log({"t": "cut-ext", "len": ln})
                else:
                    data = await rx(ln)
                    log({"t": "cut", "text": data.decode("latin-1")})
            elif mt == 255:                               # QEMU
                sub = (await rx(1))[0]
                if sub == 0:
                    down, keysym, keycode = struct.unpack(">HII", await rx(10))
                    log({"t": "qkey", "down": bool(down), "keysym": keysym, "keycode": keycode})
                else:
                    log({"t": "qemu-unknown", "sub": sub}); break
            elif mt == 248:                               # ClientFence
                _, flags, ln = struct.unpack(">3sIB", await rx(8)); await rx(ln)
            elif mt == 150:                               # EnableContinuousUpdates
                await rx(9)
            elif mt == 251:                               # SetDesktopSize
                _, w, h, n, _ = struct.unpack(">BHHBB", await rx(7)); await rx(16 * n)
            else:
                log({"t": "unknown", "mt": mt}); break
    except (asyncio.IncompleteReadError, ConnectionError):
        pass
    finally:
        try:
            watcher.cancel()
        except NameError:
            pass
        log({"t": "closed"})
        writer.close()


async def main():
    if os.path.exists(SOCK):
        os.unlink(SOCK)
    server = await asyncio.start_unix_server(handle, path=SOCK)
    async with server:
        await server.serve_forever()

asyncio.run(main())
