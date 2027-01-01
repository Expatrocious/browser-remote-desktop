# the whole way: bridge, a real (headless) Chromium as an iPhone, and the colours of patches.py as the page shows them.
# usage: browser.py <vnc socket> <bridge port> [load]   (load: how long opening the page takes over a line 120 ms away, twice)
import asyncio, aiohttp, os, subprocess, sys, tempfile, time, shutil
sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
from run_tests import CDP, PASSWORD
T = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
C = [(0, 0, 0), (16, 16, 16), (64, 64, 64), (128, 128, 128), (255, 255, 255), (220, 40, 40), (40, 180, 60), (40, 70, 220)]


async def main(sock, port, dbg):
    w = tempfile.mkdtemp(prefix='rd-speed-')
    env = {**os.environ, 'RD_PORT': str(port), 'RD_HASH_FILE': T + '/test.scrypt', 'RD_VNC_SOCK': sock, 'RD_FAKE_DIR': w, 'RD_HYPRCTL': T + '/fake-hyprctl',
           'RD_QS': T + '/fake-qs', 'RD_BUSCTL': T + '/fake-busctl', 'RD_GRIM': T + '/fake-grim', 'RD_PRIVACY': T + '/fake-privacy', 'RD_PRIVACY_STATE': w + '/p.json',
           'RD_PRIVACY_CONFIG': w + '/s.json', 'RD_OVERVIEW': w + '/o'}
    b = subprocess.Popen(['python3', '-I', T + '/../webvnc.py'], env=env, stdout=open(w + '/b', 'w'), stderr=subprocess.STDOUT)
    c = subprocess.Popen(['chromium', '--headless=new', f'--remote-debugging-port={dbg}', f'--user-data-dir={w}/profile', '--no-first-run', 'about:blank'], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    ok = False
    try:
        async with aiohttp.ClientSession() as s:
            for _ in range(40):
                await asyncio.sleep(.25)
                try: tabs = await (await s.get(f'http://127.0.0.1:{dbg}/json')).json(); break
                except aiohttp.ClientError: pass
            async with s.ws_connect([t for t in tabs if t['type'] == 'page'][0]['webSocketDebuggerUrl'], max_msg_size=0) as ws:
                d = CDP(ws); r = asyncio.create_task(d.reader()); base = f'http://127.0.0.1:{port}'
                await d.call('Page.enable'); await d.call('Runtime.enable')
                await d.call('Emulation.setDeviceMetricsOverride', width=844, height=390, deviceScaleFactor=3, mobile=True); await d.call('Emulation.setTouchEmulationEnabled', enabled=True)
                await d.call('Page.navigate', url=base + '/login'); await asyncio.sleep(1)
                await d.js(f"fetch('/login', {{method:'POST', body:new URLSearchParams({{password:'{PASSWORD}'}})}}).then(() => true)")
                async def open_page():
                    await d.call('Page.navigate', url=base + '/vnc.html?autoconnect=1&reconnect=1&resize=scale&path=websockify'); t = time.time()
                    while time.time() - t < 30:
                        await asyncio.sleep(.03)
                        try:
                            if await d.js("!!(window.__rd && __rd.rfb && __rd.connected() && document.querySelector('#noVNC_container canvas').width > 1000)"): break
                        except RuntimeError: pass
                    return time.time() - t
                if sys.argv[3:] == ['load']:
                    await d.call('Network.enable')
                    await d.call('Network.emulateNetworkConditions', offline=False, latency=120, downloadThroughput=2.5e6, uploadThroughput=1e6)
                    for n in ('first time', 'again', 'again'):
                        t = await open_page(); await asyncio.sleep(1)
                        r2 = await d.js("performance.getEntriesByType('resource').filter((e) => !/^ws/.test(e.name)).reduce((a, e) => [a[0] + 1, a[1] + e.transferSize], [0, 0])")
                        print(f'{n:11} desktop there after {t:.2f} s, {r2[0]} files, {r2[1] / 1024:.0f} KB over the line', flush=True)
                    r.cancel(); return True
                await open_page(); await asyncio.sleep(2)
                print('video:', await d.js('__rd.video.running()'), ' filter on the page:', await d.js("getComputedStyle(document.querySelector('#rd-view') || document.body).filter"))
                px = await d.js("""(() => { const c = document.querySelector('#noVNC_container canvas'), g = c.getContext('2d');
                    return [...Array(8).keys()].map((i) => [...g.getImageData((i + .5) * c.width / 8 | 0, c.height / 2 | 0, 1, 1).data].slice(0, 3)); })()""")
                worst = max(abs(a - b) for g, w2 in zip(px, C) for a, b in zip(g, w2)); ok = worst <= 10     # Chromium's own conversion is off by up to 8 in blue
                print('wanted ', C); print('in page', [tuple(p) for p in px], 'worst', worst)
                r.cancel()
    finally:
        c.terminate(); b.terminate(); await asyncio.sleep(.6); shutil.rmtree(w, ignore_errors=True)
    return ok
sys.exit(0 if asyncio.run(main(sys.argv[1], int(sys.argv[2]), int(sys.argv[2]) + 3000)) else 1)
