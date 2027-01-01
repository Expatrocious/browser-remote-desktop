# a pretend line in front of a VNC socket: line.py <in socket> <out socket> <one-way delay ms> <Mbit/s>
import asyncio, os, sys, time
src, out, delay, rate = sys.argv[1], sys.argv[2], float(sys.argv[3]) / 1000, float(sys.argv[4]) * 125000
async def way(r, w, rate):
    free = 0.0; q = asyncio.Queue(64)
    async def send():
        while True:
            at, d = await q.get(); await asyncio.sleep(max(0, at - time.monotonic())); w.write(d)
    t = asyncio.create_task(send())
    try:
        while d := await r.read(8192):
            free = max(free, time.monotonic()) + len(d) / rate; await q.put((free + delay, d))
            await asyncio.sleep(max(0, free - time.monotonic() - .01))
    finally: t.cancel(); w.close()
async def link(r, w):
    a, b = await asyncio.open_unix_connection(src); await asyncio.gather(way(r, b, 1.25e6), way(a, w, rate), return_exceptions=True)
async def main():
    if os.path.exists(out): os.unlink(out)
    async with await asyncio.start_unix_server(link, out): await asyncio.sleep(1e6)
asyncio.run(main())
