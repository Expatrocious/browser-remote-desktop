#!/usr/bin/env python3
"""End-to-end tests for the CRD-style client against fake_rfb.py (never the real desktop)."""
import asyncio, json, os, sys
from pathlib import Path
import aiohttp

HERE = os.path.dirname(os.path.abspath(__file__))
WORK = os.environ.get("RD_FAKE_DIR", HERE)
LOG = os.path.join(WORK, "rfb.log")
CLIP = os.path.join(WORK, "clip.txt")
BASE = "http://127.0.0.1:" + os.environ.get("RD_TEST_PORT", "6091")
DEBUG = "http://127.0.0.1:" + os.environ.get("RD_TEST_DEBUG", "9333")
PASSWORD = "crd-test-pass-1"
IPHONE_UA = ("Mozilla/5.0 (iPhone; CPU iPhone OS 26_1 like Mac OS X) AppleWebKit/605.1.15 "
             "(KHTML, like Gecko) Version/26.1 Mobile/15E148 Safari/604.1")

results = []
skipped = []
# The full keyboard layout is generated per machine (keymap/make-keymap.py, Hyprland only) when wayvnc
# starts; a fresh checkout ships the plain-US default, so the tests that need the layout are skipped.
HAS_LAYOUT = "new Set()" not in (Path(__file__).resolve().parent.parent / "client/keymap-extras.js").read_text()


def skip(name, why):
    skipped.append(name)
    print("SKIP " + name + "  -- " + why)


def check(name, ok, detail=""):
    results.append((name, bool(ok), detail))
    print(("PASS " if ok else "FAIL ") + name + (("  -- " + detail) if detail and not ok else ""))


def log_lines():
    try:
        return [json.loads(l) for l in open(LOG)]
    except FileNotFoundError:
        return []


class CDP:
    def __init__(self, ws):
        self.ws, self.n, self.errors, self.pending = ws, 0, [], {}

    async def reader(self):
        async for msg in self.ws:
            d = json.loads(msg.data)
            if "id" in d and d["id"] in self.pending:
                self.pending.pop(d["id"]).set_result(d)
            elif d.get("method") == "Runtime.exceptionThrown":
                self.errors.append(d["params"]["exceptionDetails"].get("exception", {}).get("description", "exception"))
            elif d.get("method") == "Runtime.consoleAPICalled" and d["params"]["type"] == "error":
                self.errors.append(" ".join(str(a.get("value", a.get("description", ""))) for a in d["params"]["args"]))

    async def call(self, method, **params):
        self.n += 1
        fut = asyncio.get_running_loop().create_future()
        self.pending[self.n] = fut
        await self.ws.send_json({"id": self.n, "method": method, "params": params})
        d = await asyncio.wait_for(fut, 20)
        if "error" in d:
            raise RuntimeError(f"{method}: {d['error']}")
        return d.get("result", {})

    async def js(self, expr):
        r = await self.call("Runtime.evaluate", expression=expr, returnByValue=True, awaitPromise=True)
        if "exceptionDetails" in r:
            raise RuntimeError("JS: " + r["exceptionDetails"].get("text", "") + " " + str(r["exceptionDetails"].get("exception", {}).get("description", "")))
        return r.get("result", {}).get("value")

    async def touch(self, kind, pts):
        await self.call("Input.dispatchTouchEvent", type=kind,
                        touchPoints=[{"x": x, "y": y, "id": i, "radiusX": 4, "radiusY": 4} for i, (x, y) in enumerate(pts)])

    async def swipe(self, pts0, dx, dy, steps=10, delay=0.02):
        await self.touch("touchStart", pts0)
        for i in range(1, steps + 1):
            await self.touch("touchMove", [(x + dx * i / steps, y + dy * i / steps) for x, y in pts0])
            await asyncio.sleep(delay)
        await self.touch("touchEnd", [])

    async def tap(self, pts, hold=0.05):
        await self.touch("touchStart", pts)
        await asyncio.sleep(hold)
        await self.touch("touchEnd", [])

    # synthetic multi-touch built in the page (headless Chromium's CDP emulation drops
    # touchstart/touchend for extra fingers; real phones send them all)
    async def jtouch(self, kind, active, changed):
        await self.js("""(() => { const L = document.getElementById('rd-layer');
          const mk = ([id, x, y]) => new Touch({identifier: id, target: L, clientX: x, clientY: y, radiusX: 4, radiusY: 4});
          const t = %s.map(mk), c = %s.map(mk);
          L.dispatchEvent(new TouchEvent(%s, {touches: t, targetTouches: t, changedTouches: c, cancelable: true, bubbles: true}));
          return true; })()""" % (json.dumps(active), json.dumps(changed), json.dumps(kind)))

    async def jtap(self, pts, hold=0.06):
        fingers = [[i + 10, x, y] for i, (x, y) in enumerate(pts)]
        await self.jtouch("touchstart", fingers, fingers)
        await asyncio.sleep(hold)
        await self.jtouch("touchend", [], fingers)

    async def jswipe(self, pts, dx, dy, steps=10, delay=0.02, spread=0):
        fingers = [[i + 10, x, y] for i, (x, y) in enumerate(pts)]
        await self.jtouch("touchstart", fingers, fingers)
        cur = fingers
        for k in range(1, steps + 1):
            cur = [[f[0], f[1] + dx * k / steps + (spread * k / steps) * (1 if i else -1), f[2] + dy * k / steps] for i, f in enumerate(fingers)]
            await self.jtouch("touchmove", cur, cur)
            await asyncio.sleep(delay)
        await self.jtouch("touchend", [], cur)

    async def mouse(self, kind, x, y, button="none", buttons=0, **kw):
        await self.call("Input.dispatchMouseEvent", type=kind, x=x, y=y, button=button, buttons=buttons,
                        clickCount=1 if kind in ("mousePressed", "mouseReleased") else 0, pointerType="mouse", **kw)

    async def key(self, key, code, vk, text=None, modifiers=0):
        await self.call("Input.dispatchKeyEvent", type="keyDown" if text else "rawKeyDown", key=key, code=code,
                        windowsVirtualKeyCode=vk, text=text or "", modifiers=modifiers)
        await self.call("Input.dispatchKeyEvent", type="keyUp", key=key, code=code, windowsVirtualKeyCode=vk, modifiers=modifiers)


def since(mark, t=None):
    out = log_lines()[mark:]
    return [e for e in out if t is None or e["t"] in (t if isinstance(t, tuple) else (t,))]


async def settle(s=0.35):
    await asyncio.sleep(s)


def masks(evts):
    return [e["mask"] for e in evts]


async def phone_tests(cdp):
    await cdp.call("Emulation.setUserAgentOverride", userAgent=IPHONE_UA, platform="iPhone")
    await cdp.call("Emulation.setDeviceMetricsOverride", width=390, height=844, deviceScaleFactor=3, mobile=True)
    await cdp.call("Emulation.setTouchEmulationEnabled", enabled=True, maxTouchPoints=5)
    await cdp.call("Page.navigate", url=BASE + "/login")
    await asyncio.sleep(1.2)
    await cdp.js(f"(() => {{ const i = document.querySelector('input[name=password]'); if (i) {{ i.value = {json.dumps(PASSWORD)}; document.querySelector('form').submit(); }} return true; }})()")
    ok = False
    for _ in range(40):
        await asyncio.sleep(0.4)
        try:
            ok = await cdp.js("!!(window.__rd && __rd.connected() && document.getElementById('rd-layer').classList.contains('on'))")
        except RuntimeError:
            ok = False
        if ok:
            break
    await cdp.call("Page.bringToFront")   # headless Chromium can leave the tab hidden after navigating (no frames, touch never acked)
    check("phone: page connects and input layer is on", ok)
    if not ok:
        return
    await settle(0.8)
    check("phone: noVNC control bar hidden", await cdp.js("getComputedStyle(document.getElementById('noVNC_control_bar_anchor')).display") == "none")
    check("phone: edge tab present", await cdp.js("!!document.getElementById('rd-handle')"))
    check("phone: PWA manifest linked", await cdp.js("!!document.querySelector('link[rel=manifest]')"))
    check("phone: viewport-fit=cover", "viewport-fit=cover" in (await cdp.js("document.querySelector('meta[name=viewport]').content")))
    check("phone: trackpad mode default", await cdp.js("__rd.mode()") == "trackpad")
    c0 = await cdp.js("[__rd.cursor.x, __rd.cursor.y]")
    check("phone: cursor starts where the desktop's pointer is (bridge reads the session's variables)", c0 == [900, 600], str(c0))
    await cdp.js("__rd.cursor.x = 960; __rd.cursor.y = 540; __rd.renderCursor(); true")

    # 1. swipe right moves the cursor (no buttons)
    m = len(log_lines())
    await cdp.swipe([(150, 400)], 80, 0)
    await settle()
    ev = since(m, "ptr")
    check("trackpad: swipe moves pointer right, no buttons", ev and all(e["mask"] == 0 for e in ev) and ev[-1]["x"] > 960, str(ev[-3:]))
    cur = (ev[-1]["x"], ev[-1]["y"]) if ev else (0, 0)

    # 2. tap = left click
    m = len(log_lines())
    await cdp.tap([(200, 420)])
    await settle()
    check("trackpad: tap = left click at cursor", masks(since(m, "ptr")) == [1, 0] and since(m, "ptr")[0]["x"] == cur[0], str(since(m, "ptr")))

    # 3. two-finger tap = right click
    m = len(log_lines())
    await cdp.jtap([(180, 420), (230, 420)])
    await settle()
    check("trackpad: 2-finger tap = right click", masks(since(m, "ptr")) == [4, 0], str(since(m, "ptr")))

    # 4. three-finger tap = middle click
    m = len(log_lines())
    await cdp.jtap([(150, 420), (200, 420), (250, 420)])
    await settle()
    check("trackpad: 3-finger tap = middle click", masks(since(m, "ptr")) == [2, 0], str(since(m, "ptr")))

    # 5. touch and hold until the gray circle, then drag
    m = len(log_lines())
    await cdp.touch("touchStart", [(200, 500)])
    await asyncio.sleep(0.7)
    ring_on = await cdp.js("document.getElementById('rd-press-ring').classList.contains('on')")
    for i in range(1, 11):
        await cdp.touch("touchMove", [(200 + 6 * i, 500)])
        await asyncio.sleep(0.03)
    await cdp.touch("touchEnd", [])
    await settle()
    ev = since(m, "ptr")
    held = [e for e in ev if e["mask"] == 1]
    check("trackpad: hold shows gray circle", ring_on)
    check("trackpad: hold-then-drag keeps left button down while moving", len(held) >= 3 and held[-1]["x"] > held[0]["x"] and ev[-1]["mask"] == 0, str(ev[:2] + ev[-2:]))

    # 6. two-finger swipe up = scroll down (content follows fingers)
    m = len(log_lines())
    await cdp.jswipe([(170, 500), (230, 500)], 0, -120, steps=12)
    await settle()
    ms = masks(since(m, "ptr"))
    check("trackpad: 2-finger swipe up scrolls down (button 5)", ms.count(16) >= 2 and 8 not in ms, str(ms))

    # 7. pinch zooms the view
    await cdp.jswipe([(170, 420), (220, 420)], 0, 0, steps=15, spread=90)
    await settle()
    z = await cdp.js("__rd.view.zoom")
    check("trackpad: pinch zooms in", z and z > 2, f"zoom={z}")
    await cdp.js("__rd.fitScreen(); true")

    # 8. three-finger swipe down opens the session menu
    await cdp.jswipe([(140, 300), (195, 300), (250, 300)], 0, 120, steps=10)
    await settle()
    check("gesture: 3-finger swipe down opens menu", await cdp.js("document.getElementById('rd-panel').classList.contains('on')"))

    # 9. Send keys: Super + Space
    m = len(log_lines())
    await cdp.js("""(() => { for (const d of document.querySelectorAll('#rd-panel details')) d.open = true;
      const b = [...document.querySelectorAll('.rd-key')].find(b => b.textContent.startsWith('Omarchy menu')); b.click(); return true; })()""")
    await settle()
    ks = [(e["keysym"], e["down"]) for e in since(m, ("qkey", "key"))]
    check("send keys: Super+Space sends Super down, space, release in reverse",
          ks == [(0xffeb, True), (0x20, True), (0x20, False), (0xffeb, False)], str(ks))
    m = len(log_lines())
    await cdp.js("[...document.querySelectorAll('.rd-wsbtn')].find(b => b.getAttribute('aria-label') === 'Go to workspace 2').click(); true")
    await settle()
    ks = [(e["keysym"], e["down"]) for e in since(m, ("qkey", "key"))]
    check("send keys: workspace 2 = Super + 2", ks == [(0xffeb, True), (0x32, True), (0x32, False), (0xffeb, False)], str(ks))
    m = len(log_lines())
    await cdp.js("[...document.querySelectorAll('.rd-wsbtn')].find(b => b.getAttribute('aria-label') === 'Move window to workspace 3').click(); true")
    await settle()
    ev = [(e["t"], e["keysym"], e["down"], e.get("code")) for e in since(m, ("qkey", "key"))]
    check("send keys: move window to 3 = Super + Shift + 3 (by key position)", [(k, d) for _, k, d, _ in ev] == [(0xffeb, True), (0xffe1, True), (0x33, True), (0x33, False), (0xffe1, False), (0xffeb, False)] and all(t == "qkey" for t, *_ in ev), str(ev))
    m = len(log_lines())
    await cdp.js("[...document.querySelectorAll('.rd-key')].find(b => b.textContent.startsWith('System menu')).click(); true")
    await settle()
    ks = [(e["keysym"], e["down"]) for e in since(m, ("qkey", "key"))]
    check("send keys: System menu = Super + Esc", ks == [(0xffeb, True), (0xff1b, True), (0xff1b, False), (0xffeb, False)], str(ks))
    n = await cdp.js("document.querySelectorAll('#rd-panel .rd-key').length")
    check("send keys: 22 shortcuts + 10 workspace buttons", n == 32, str(n))

    # 10. clipboard desktop -> phone
    with open(CLIP, "w") as f:
        f.write("hello from desktop")
    await asyncio.sleep(1.2)
    got = await cdp.js("document.querySelector('#rd-panel textarea[readonly]').value")
    dbg = await cdp.js("({state: __rd.rfb && __rd.rfb._rfbConnectionState, ui: document.getElementById('noVNC_clipboard_text') && document.getElementById('noVNC_clipboard_text').value})")
    check("clipboard: desktop text appears in the menu", got == "hello from desktop", f"got={got!r} clipfile_left={os.path.exists(CLIP)} page={dbg} log_tail={[e['t'] for e in log_lines()[-4:]]}")
    check("clipboard: offer toast shown", await cdp.js("document.getElementById('rd-toast').classList.contains('on') && document.getElementById('rd-toast').textContent.includes('Desktop copied')"))

    # 11. clipboard phone -> desktop
    m = len(log_lines())
    await cdp.js("""(() => { const t = [...document.querySelectorAll('#rd-panel textarea')].find(t => !t.readOnly); t.value = 'text from phone';
      [...document.querySelectorAll('#rd-panel .rd-btn')].find(b => b.textContent === 'Send').click(); return true; })()""")
    await settle()
    cuts = since(m, ("cut", "cut-ext"))
    check("clipboard: Send puts text on desktop clipboard", any(c.get("text") == "text from phone" or c["t"] == "cut-ext" for c in cuts), str(cuts))

    # 12. displays API
    d = await cdp.js("fetch('/api/displays').then(r => r.json())")
    check("displays: API lists outputs", isinstance(d, dict) and isinstance(d.get("outputs"), list) and len(d["outputs"]) >= 1, str(d))
    st = await cdp.js("fetch('/api/displays', {method: 'POST', headers: {'Content-Type': 'application/json'}, body: '{\"name\": \"HDMI-A-1\"}'}).then(r => r.status)")
    check("displays: POST without CSRF header refused", st == 403, f"status={st}")
    st = await cdp.js("fetch('/api/displays', {method: 'POST', headers: {'Content-Type': 'application/json', 'X-RD-Request': '1'}, body: '{\"name\": \"NOPE-9\"}'}).then(r => r.status)")
    check("displays: unknown output refused", st == 400, f"status={st}")

    # 13. switch to touch mode in the menu, close it
    await cdp.js("""(() => { [...document.querySelectorAll('#rd-panel .rd-seg button')].find(b => b.textContent === 'Touch').click();
      document.querySelector('#rd-panel header .rd-icon-btn').click(); return true; })()""")
    await settle()
    check("menu: mode switched to touch and menu closed", await cdp.js("__rd.mode() === 'touch' && !document.getElementById('rd-panel').classList.contains('on')"))

    # 14. touch mode tap clicks exactly there
    exp = await cdp.js("(() => { const p = __rd.clientToFb(120, 380); return [Math.round(p.x), Math.round(p.y)]; })()")
    m = len(log_lines())
    await cdp.tap([(120, 380)])
    await settle()
    ev = since(m, "ptr")
    clicks = [e for e in ev if e["mask"] in (1, 0)]
    near = all(abs(e["x"] - exp[0]) <= 2 and abs(e["y"] - exp[1]) <= 2 for e in ev)
    check("touch: tap clicks at the touched point", masks(ev)[-2:] == [1, 0] and near, f"exp={exp} got={ev}")

    # 15. touch mode hold = right click
    m = len(log_lines())
    await cdp.tap([(160, 380)], hold=0.75)
    await settle()
    check("touch: touch-and-hold = right click", 4 in masks(since(m, "ptr")) and 1 not in masks(since(m, "ptr")), str(since(m, "ptr")))

    # 16. touch mode drag = left-drag from the point
    m = len(log_lines())
    await cdp.swipe([(100, 300)], 90, 40, steps=10)
    await settle()
    ev = since(m, "ptr")
    check("touch: drag = left button held while moving", [e for e in ev if e["mask"] == 1] and ev[-1]["mask"] == 0 and max(e["x"] for e in ev) > ev[0]["x"], str(ev[:2] + ev[-2:]))

    # 17. hardware keyboard: 'a' reaches the desktop (focus kept on the canvas)
    focused = await cdp.js("document.activeElement === __rd.rfb._canvas")
    check("keyboard: canvas has focus after touch input", focused)
    m = len(log_lines())
    await cdp.key("a", "KeyA", 65, text="a")
    await settle()
    ks = [(e["keysym"], e["down"]) for e in since(m, ("qkey", "key"))]
    check("keyboard: 'a' typed on a hardware keyboard", ks == [(0x61, True), (0x61, False)], str(ks))

    # 18. Cmd (Meta) maps to Super even with noVNC's iOS key shuffle
    m = len(log_lines())
    await cdp.call("Input.dispatchKeyEvent", type="rawKeyDown", key="Meta", code="MetaLeft", windowsVirtualKeyCode=91, modifiers=4)
    await cdp.call("Input.dispatchKeyEvent", type="keyUp", key="Meta", code="MetaLeft", windowsVirtualKeyCode=91, modifiers=0)
    await settle()
    q = since(m, ("qkey", "key"))
    check("keyboard: left Cmd sends Super (not Alt)", q and q[0]["keysym"] == 0xffeb and all(e["keysym"] != 0xffe9 for e in q), str(q))

    # 19. focus fallback: keys still arrive when the canvas lost focus
    await cdp.js("document.activeElement && document.activeElement.blur(); true")
    m = len(log_lines())
    await cdp.key("b", "KeyB", 66, text="b")
    await settle()
    ks = [(e["keysym"], e["down"]) for e in since(m, ("qkey", "key"))]
    check("keyboard: fallback forwards keys typed while nothing is focused", ks == [(0x62, True), (0x62, False)], str(ks))

    # 20. sticky Ctrl from the extra keys bar applies to the next key only
    await cdp.js("__rd.setSticky('Control', 1); __rd.focusRemote(); true")
    m = len(log_lines())
    await cdp.key("c", "KeyC", 67, text="c")
    await cdp.key("d", "KeyD", 68, text="d")
    await settle()
    ks = [(e["keysym"], e["down"]) for e in since(m, ("qkey", "key"))]
    check("keyboard: sticky Ctrl wraps only the next key",
          ks == [(0xffe3, True), (0x63, True), (0x63, False), (0xffe3, False), (0x64, True), (0x64, False)], str(ks))

    # 21. key mapping: map left Cmd to Ctrl
    await cdp.js("__rd.settings.set('keymap', {MetaLeft: 'Control'}); true")
    m = len(log_lines())
    await cdp.call("Input.dispatchKeyEvent", type="rawKeyDown", key="Meta", code="MetaLeft", windowsVirtualKeyCode=91, modifiers=4)
    await cdp.call("Input.dispatchKeyEvent", type="keyUp", key="Meta", code="MetaLeft", windowsVirtualKeyCode=91)
    await settle()
    q = since(m, ("qkey", "key"))
    check("keyboard: key mapping Cmd -> Ctrl applies", q and q[0]["keysym"] == 0xffe3, str(q))
    await cdp.js("__rd.settings.set('keymap', {}); true")

    # 22. browser back gesture does not leave the session
    await cdp.js("history.back(); true")
    await asyncio.sleep(0.8)
    check("history: back stays in the session", await cdp.js("location.pathname") == "/vnc.html")

    check("phone: no JavaScript errors", not cdp.errors, " | ".join(cdp.errors[:5]))


async def keyboard_bar_tests(cdp):
    """11/23: the extra keys bar only shows while its switch is on; the phone keyboard
    sends exactly what was typed (iOS once turned '!' into a backslash)."""
    await cdp.js("__rd.setZoom(1); __rd.closePanel(); __rd.setMode('trackpad'); __rd.settings.set('keysbar', false); true")
    await settle()
    # A. switch off: opening the phone keyboard does not bring the bar
    await cdp.js("__rd.showKeyboard(); true")
    await settle()
    st = await cdp.js("[document.getElementById('rd-keys').classList.contains('on'), document.activeElement && document.activeElement.id]")
    check("keys bar: off stays hidden while the phone keyboard is open", st == [False, "noVNC_keyboardinput"], str(st))
    # B. switch on (from the menu): shown; with the keyboard open; and gone again when off
    await cdp.js("""(() => { __rd.openPanel(); for (const d of document.querySelectorAll('#rd-panel details')) d.open = true;
      const row = [...document.querySelectorAll('#rd-panel .rd-row')].find(r => r.textContent.startsWith('Extra keys bar'));
      row.querySelector('input[type=checkbox]').click(); return true; })()""")
    await settle()
    hidden_with_panel = await cdp.js("!document.getElementById('rd-keys').classList.contains('on')")
    await cdp.js("__rd.closePanel(); true")
    await settle()
    on_closed = await cdp.js("document.getElementById('rd-keys').classList.contains('on')")
    await cdp.js("__rd.showKeyboard(); true")
    await settle()
    on_open = await cdp.js("[document.getElementById('rd-keys').classList.contains('on'), document.querySelector('#rd-keys .kb').getAttribute('aria-label')]")
    check("keys bar: switched on in the menu -> shown once the menu closes", hidden_with_panel and on_closed, f"{hidden_with_panel} {on_closed}")
    check("keys bar: shown with the keyboard open, its button hides the keyboard", on_open == [True, "Hide keyboard"], str(on_open))
    pad = await cdp.js("getComputedStyle(document.getElementById('rd-keys')).paddingBottom")
    check("keys bar: no extra bottom padding unless it sits at the very bottom", pad in ("6px",) or not await cdp.js("document.getElementById('rd-keys').classList.contains('lifted')"), pad)
    # C. typing on the phone keyboard sends exactly the characters
    for text, want in (("!", [0x21]), ("Hi! ?", [0x48, 0x69, 0x21, 0x20, 0x3f]), ("\\", [0x5c]), ("@#$%", [0x40, 0x23, 0x24, 0x25])):
        await cdp.js("document.getElementById('noVNC_keyboardinput').focus(); true")
        m = len(log_lines())
        await cdp.call("Input.insertText", text=text)
        await settle()
        ks = [(e["keysym"], e["down"]) for e in since(m, ("qkey", "key"))]
        exp = [x for k in want for x in ((k, True), (k, False))]
        check(f"phone keyboard: {text!r} sends exactly {text!r}", ks == exp, str(ks))
    val = await cdp.js("document.getElementById('noVNC_keyboardinput').value")
    check("phone keyboard: hidden text box left untouched (nothing to mis-compare)", val == "_" * 99, repr(val[-10:]))
    m = len(log_lines())
    await cdp.call("Input.dispatchKeyEvent", type="rawKeyDown", key="Backspace", code="Backspace", windowsVirtualKeyCode=8)
    await cdp.call("Input.dispatchKeyEvent", type="keyUp", key="Backspace", code="Backspace", windowsVirtualKeyCode=8)
    await settle()
    ks = [(e["keysym"], e["down"]) for e in since(m, ("qkey", "key"))]
    check("phone keyboard: backspace sends one BackSpace", ks == [(0xff08, True), (0xff08, False)], str(ks))
    m = len(log_lines())
    await cdp.call("Input.dispatchKeyEvent", type="keyDown", key="Enter", code="Enter", windowsVirtualKeyCode=13, text="\r")
    await cdp.call("Input.dispatchKeyEvent", type="keyUp", key="Enter", code="Enter", windowsVirtualKeyCode=13)
    await settle()
    ks = [(e["keysym"], e["down"]) for e in since(m, ("qkey", "key"))]
    check("phone keyboard: return sends one Return", ks == [(0xff0d, True), (0xff0d, False)], str(ks))
    attrs = await cdp.js("(() => { const b = document.getElementById('noVNC_keyboardinput'); return [b.getAttribute('autocorrect'), b.getAttribute('autocapitalize'), getComputedStyle(b).fontSize]; })()")
    check("phone keyboard: autocorrect off, 16px (no iOS zoom)", attrs == ["off", "off", "16px"], str(attrs))
    # D. real touch taps on the extra keys bar work (12/7 fix: cancelling touchstart used to kill click on iPhone)
    async def bar_btn(label):
        return await cdp.js(f"""(() => {{
          const bar = document.getElementById('rd-keys');
          const b = [...bar.querySelectorAll('button')].find(x => x.textContent.trim() === {label!r} || x.getAttribute('aria-label') === {label!r});
          if (!b) return null;
          b.scrollIntoView({{ inline: 'center', behavior: 'instant' }});
          const r = b.getBoundingClientRect();
          return [Math.round(r.left + r.width / 2), Math.round(r.top + r.height / 2)];
        }})()""")
    await cdp.js("document.getElementById('noVNC_keyboardinput').focus(); true")
    await settle()
    # 1) Touch-tap Esc: sends Escape down+up AND keeps the phone keyboard focused
    p_esc = await bar_btn("Esc")
    m = len(log_lines())
    await cdp.tap([p_esc], hold=0.05)
    await settle()
    ks = [(e["keysym"], e["down"]) for e in since(m, ("qkey", "key"))]
    focused_after = await cdp.js("document.activeElement && document.activeElement.id")
    check("keys bar: touch-tapping Esc sends Escape (once) and keeps keyboard open",
          ks == [(0xff1b, True), (0xff1b, False)] and focused_after == "noVNC_keyboardinput",
          f"ks={ks} active={focused_after}")
    # 2) Touch-tap Tab
    p_tab = await bar_btn("Tab")
    m = len(log_lines())
    await cdp.tap([p_tab], hold=0.05)
    await settle()
    ks = [(e["keysym"], e["down"]) for e in since(m, ("qkey", "key"))]
    check("keys bar: touch-tapping Tab sends Tab", ks == [(0xff09, True), (0xff09, False)], str(ks))
    # 3) Touch-tap Ctrl (sticky one-shot) then type 'c' -> Ctrl+C, then sticky clears
    p_ctrl = await bar_btn("Ctrl")
    await cdp.tap([p_ctrl], hold=0.05)
    await settle()
    ctrl_on = await cdp.js("__rd.sticky.Control === 1 && [...document.querySelectorAll('#rd-keys button.mod')][0].classList.contains('on')")
    m = len(log_lines())
    await cdp.call("Input.insertText", text="c")
    await settle()
    ks = [(e["keysym"], e["down"]) for e in since(m, ("qkey", "key"))]
    ctrl_cleared = await cdp.js("__rd.sticky.Control === 0")
    check("keys bar: touch-tapping Ctrl wraps next typed key and clears",
          ctrl_on and ctrl_cleared and ks[:1] == [(0xffe3, True)] and (0x63, True) in ks and ks[-1] == (0xffe3, False),
          f"on={ctrl_on} cleared={ctrl_cleared} ks={ks}")
    # 4) Double touch-tap Shift -> locked (2), tap again -> off (0)
    p_shift = await bar_btn("⇧ Shift")
    await cdp.tap([p_shift], hold=0.04)
    await asyncio.sleep(0.08)
    await cdp.tap([p_shift], hold=0.04)
    await settle()
    shift_locked = await cdp.js("__rd.sticky.Shift === 2")
    await cdp.tap([p_shift], hold=0.04)
    await settle()
    shift_off = await cdp.js("__rd.sticky.Shift === 0")
    check("keys bar: double touch-tap locks Shift, next tap clears it", shift_locked and shift_off, f"locked={shift_locked} off={shift_off}")
    # 5) Touch-tap arrow button on the bar
    p_right = await bar_btn("Right arrow")
    m = len(log_lines())
    await cdp.tap([p_right], hold=0.05)
    await settle()
    ks = [(e["keysym"], e["down"]) for e in since(m, ("qkey", "key"))]
    check("keys bar: touch-tapping → sends Right arrow", ks == [(0xff53, True), (0xff53, False)], str(ks))
    # 6) Horizontal swipe across the bar does NOT accidentally fire a key
    p_esc2 = await bar_btn("Esc")
    m = len(log_lines())
    await cdp.swipe([p_esc2], 60, 0, steps=6)
    await settle()
    ks = [(e["keysym"], e["down"]) for e in since(m, ("qkey", "key"))]
    check("keys bar: horizontal swipe across buttons does not fire a key", ks == [], str(ks))
    # 7) Touch-tap keyboard toggle button hides then shows the keyboard
    p_kb = await cdp.js("""(() => { const b = document.querySelector('#rd-keys .kb'); b.scrollIntoView({ inline: 'end', behavior: 'instant' }); const r = b.getBoundingClientRect(); return [Math.round(r.left + r.width/2), Math.round(r.top + r.height/2)]; })()""")
    await cdp.tap([p_kb], hold=0.05)
    await settle(0.25)
    kb_hid = await cdp.js("document.activeElement && document.activeElement.id !== 'noVNC_keyboardinput'")
    await cdp.tap([p_kb], hold=0.05)
    await settle(0.25)
    kb_show = await cdp.js("document.activeElement && document.activeElement.id === 'noVNC_keyboardinput'")
    check("keys bar: touch-tapping keyboard button toggles keyboard off and on", kb_hid and kb_show, f"hid={kb_hid} show={kb_show}")
    # D2. sticky Shift from the bar still applies to the next typed character
    await cdp.js("__rd.setSticky('Shift', 1); document.getElementById('noVNC_keyboardinput').focus(); true")
    m = len(log_lines())
    await cdp.call("Input.insertText", text="a")
    await settle()
    ks = [(e["keysym"], e["down"]) for e in since(m, ("qkey", "key"))]
    check("phone keyboard: sticky Shift wraps the next typed character", ks[:1] == [(0xffe1, True)] and (0x61, True) in ks and ks[-1] == (0xffe1, False), str(ks))
    # E. switching the bar off hides it even with the keyboard open
    await cdp.js("__rd.settings.set('keysbar', false); true")
    await settle()
    check("keys bar: switched off -> hidden at once", not await cdp.js("document.getElementById('rd-keys').classList.contains('on')"))
    await cdp.js("__rd.hideKeyboard(); true")
    await settle()


# Safari on iOS makes up KeyboardEvent.code / keyCode for taps on the on-screen keyboard
# from the character (WebKit: WebEvent.mm takes windowsKeyCodeForCharCode of
# charactersIgnoringModifiers, PlatformEventFactoryIOS.mm turns that into code), so a
# shifted symbol gets its unshifted key and no Shift: '!' -> Digit1, '?' -> Slash.
def webkit_guess(ch):
    if ch.isascii() and ch.isalpha():
        return "Key" + ch.upper(), ord(ch.upper())
    for d, s in zip("0123456789", ")!@#$%^&*("):
        if ch in (d, s):
            return "Digit" + d, 0x30 + int(d)
    for chars, code, vk in ((";:", "Semicolon", 186), ("=+", "Equal", 187), (",<", "Comma", 188), ("-_", "Minus", 189),
                            (".>", "Period", 190), ("/?", "Slash", 191), ("`~", "Backquote", 192), ("[{", "BracketLeft", 219),
                            ("\\|", "Backslash", 220), ("]}", "BracketRight", 221), ("'\"", "Quote", 222)):
        if ch in chars:
            return code, vk
    if ch == " ":
        return "Space", 32
    return "", 0          # no key for it at all (e.g. the euro sign): no code, keyCode 0


async def ios_tap(cdp, ch, code=None, vk=None, modifiers=0):
    """One tap on the iPhone's on-screen keyboard as Safari reports it: a keydown carrying the
    guessed key, then (unless the keydown is cancelled) the text goes in, then keyup."""
    g = webkit_guess(ch)
    code = g[0] if code is None else code
    vk = g[1] if vk is None else vk
    await cdp.call("Input.dispatchKeyEvent", type="keyDown", key=ch, code=code, windowsVirtualKeyCode=vk,
                   text=ch, unmodifiedText=ch, modifiers=modifiers)
    await cdp.call("Input.dispatchKeyEvent", type="keyUp", key=ch, code=code, windowsVirtualKeyCode=vk, modifiers=modifiers)


async def ios_keyboard_tests(cdp):
    """11/24, user report: on the iPhone keyboard's 123 page '!' typed '/' (11/23: a backslash);
    the #+= page worked. noVNC sent Safari's guessed key position (QEMU extended key event)
    and wayvnc types the position, ignoring the character. The 11/23 tests typed with
    Input.insertText, which has no keydown, so they never saw it."""
    await cdp.js("__rd.setZoom(1); __rd.closePanel(); __rd.setMode('trackpad'); __rd.settings.set('keysbar', false);"
                 " ['Control', 'Alt', 'Super', 'Shift'].forEach(n => __rd.setSticky(n, 0)); true")
    await cdp.js("__rd.showKeyboard(); document.getElementById('noVNC_keyboardinput').focus(); true")
    await settle()

    async def keysym(cp):
        return await cdp.js(f"import('/core/input/keysymdef.js').then(m => m.default.lookup({cp}))")

    def sent(m):
        return [(e["t"], e["keysym"], e["down"]) for e in since(m, ("qkey", "key"))]

    # A. every key on the 123 and #+= pages (and letters, space): the character, never a key position
    bad = []
    for ch in "1234567890-/:;()$&@\".,?!'" + "[]{}#%^*+=_\\|~<>" + "aZ ":
        m = len(log_lines())
        await ios_tap(cdp, ch)
        await settle(0.12)
        ks = await keysym(ord(ch))
        if sent(m) != [("key", ks, True), ("key", ks, False)]:
            bad.append(f"{ch!r}: {sent(m)}")
    check("iPhone keyboard: every 123 / #+= key types its own character, not Safari's guessed key", not bad, "; ".join(bad[:6]))
    # 11/24: the desktop's keyboard now has € £ ¥ •, accents, Cyrillic... (keymap-extras.js lists them):
    # they go out as characters like the rest, from a keydown + text the way iOS sends them
    bad = []
    for ch in "€£¥•éÉжЖёЁ№—…«»½★":
        m = len(log_lines())
        r = await cdp.js("""((ch) => { const b = document.getElementById('noVNC_keyboardinput');
          const k = new KeyboardEvent('keydown', {key: ch, code: '', keyCode: 0, bubbles: true, cancelable: true});
          b.dispatchEvent(k);
          const i = new InputEvent('beforeinput', {inputType: 'insertText', data: ch, bubbles: true, cancelable: true});
          b.dispatchEvent(i);
          b.dispatchEvent(new KeyboardEvent('keyup', {key: ch, code: '', keyCode: 0, bubbles: true, cancelable: true}));
          return [k.defaultPrevented, i.defaultPrevented]; })(%s)""" % json.dumps(ch))
        await settle(0.12)
        ks = await keysym(ord(ch))
        if sent(m) != [("key", ks, True), ("key", ks, False)] or r != [False, True]:
            bad.append(f"{ch!r}: sent={sent(m)} cancelled={r}")
    if HAS_LAYOUT:
        check("iPhone keyboard: € £ ¥ •, accents and Cyrillic are typed as characters", not bad, "; ".join(bad[:6]))
        listed = await cdp.js("import('/rd/keymap-extras.js').then(m => [m.EXTRAS.size, ['€', '£', '¥', '•', 'ж', '😀'].map(c => m.EXTRAS.has(c))])")
        check("keyboard: the desktop's extra characters are listed for the client (emoji are not)",
              listed and listed[0] > 300 and listed[1] == [True, True, True, True, True, False], str(listed))
    else:
        for n in ("iPhone keyboard: € £ ¥ •, accents and Cyrillic are typed as characters",
                  "keyboard: the desktop's extra characters are listed for the client (emoji are not)"):
            skip(n, "no generated keyboard layout here (plain US); it is built on Hyprland when wayvnc starts")
    # what the desktop's keyboard does not have (emoji, other scripts): nothing is sent, a toast offers to paste
    # (synthetic events in the page: for non-ASCII keys Chromium's CDP fires no keydown, and it
    # drops multi-code-point key text such as the heart emoji entirely)
    bad = []
    for ch in ("中", "😀", "❤️"):     # the last: a heart emoji, two code points
        m = len(log_lines())
        r = await cdp.js("""((ch) => { const b = document.getElementById('noVNC_keyboardinput');
          const k = new KeyboardEvent('keydown', {key: ch, code: '', keyCode: 0, bubbles: true, cancelable: true});
          b.dispatchEvent(k);
          const i = new InputEvent('beforeinput', {inputType: 'insertText', data: ch, bubbles: true, cancelable: true});
          b.dispatchEvent(i);
          b.dispatchEvent(new KeyboardEvent('keyup', {key: ch, code: '', keyCode: 0, bubbles: true, cancelable: true}));
          return [k.defaultPrevented, i.defaultPrevented, document.getElementById('rd-toast').textContent,
                  !!document.querySelector('#rd-toast.on button')]; })(%s)""" % json.dumps(ch))
        await settle(0.12)
        # noVNC never saw the keydown (it would have cancelled it and sent a keysym the PC can't type)
        if sent(m) or r[0] or not r[1] or ch not in (r[2] or "") or not r[3]:
            bad.append(f"{ch!r}: sent={sent(m)} keydown/beforeinput cancelled={r[:2]} toast={r[2:]}")
    check("iPhone keyboard: emoji and other scripts type nothing and offer to paste instead", not bad, "; ".join(bad))
    m = len(log_lines())
    await cdp.js("document.querySelector('#rd-toast button').click(); true")
    await settle(1.0)        # the paste waits about two round trips (at least 300 ms) for the clipboard
    cuts = since(m, ("cut", "cut-ext"))
    keys = [(k, d) for _, k, d in sent(m)]
    check("iPhone keyboard: 'Paste it' puts it on the PC clipboard, then Super+V (Omarchy's universal paste)",
          len(cuts) == 1 and keys == [(0xffeb, True), (0x76, True), (0x76, False), (0xffeb, False)], f"{cuts} {keys}")
    # B. the two reports: '!' arriving as the slash key (11/24) or the backslash key (11/23), with or without Shift
    for code, vk, mods in (("Slash", 191, 0), ("Backslash", 220, 0), ("Digit1", 49, 0), ("Digit1", 49, 8)):
        m = len(log_lines())
        await ios_tap(cdp, "!", code, vk, mods)
        await settle(0.12)
        check(f"iPhone keyboard: '!' reported as {code}{' + Shift' if mods else ''} still types '!'",
              sent(m) == [("key", 0x21, True), ("key", 0x21, False)], str(sent(m)))
    val = await cdp.js("document.getElementById('noVNC_keyboardinput').value")
    check("iPhone keyboard: hidden text box left untouched", val == "_" * 99, repr(val[-10:]))
    # C. curly quotes from Smart Punctuation arrive as the straight ones a keyboard types
    for ch, want in (("’", 0x27), ("“", 0x22)):
        m = len(log_lines())
        await ios_tap(cdp, ch)
        await settle(0.12)
        check(f"iPhone keyboard: curly {ch} types a straight quote", sent(m) == [("key", want, True), ("key", want, False)], str(sent(m)))
    # D. named keys still work: Backspace and Return, one each
    m = len(log_lines())
    await cdp.call("Input.dispatchKeyEvent", type="rawKeyDown", key="Backspace", code="Backspace", windowsVirtualKeyCode=8)
    await cdp.call("Input.dispatchKeyEvent", type="keyUp", key="Backspace", code="Backspace", windowsVirtualKeyCode=8)
    await cdp.call("Input.dispatchKeyEvent", type="keyDown", key="Enter", code="Enter", windowsVirtualKeyCode=13, text="\r")
    await cdp.call("Input.dispatchKeyEvent", type="keyUp", key="Enter", code="Enter", windowsVirtualKeyCode=13)
    await settle()
    got = [(k, d) for _, k, d in sent(m)]
    check("iPhone keyboard: Backspace and Return still send one each", got == [(0xff08, True), (0xff08, False), (0xff0d, True), (0xff0d, False)], str(got))
    # E. a hardware keyboard's shortcut (Ctrl+C) with the text box focused still goes by physical key
    m = len(log_lines())
    await cdp.call("Input.dispatchKeyEvent", type="rawKeyDown", key="Control", code="ControlLeft", windowsVirtualKeyCode=17, modifiers=2)
    await cdp.call("Input.dispatchKeyEvent", type="rawKeyDown", key="c", code="KeyC", windowsVirtualKeyCode=67, modifiers=2)
    await cdp.call("Input.dispatchKeyEvent", type="keyUp", key="c", code="KeyC", windowsVirtualKeyCode=67, modifiers=2)
    await cdp.call("Input.dispatchKeyEvent", type="keyUp", key="Control", code="ControlLeft", windowsVirtualKeyCode=17)
    await settle()
    got = [(e["t"], e["keysym"], e["down"], e.get("keycode")) for e in since(m, ("qkey", "key"))]
    check("keyboard: Ctrl+C from a hardware keyboard still goes by physical key",
          got == [("qkey", 0xffe3, True, 0x1d), ("qkey", 0x63, True, 0x2e), ("qkey", 0x63, False, 0x2e), ("qkey", 0xffe3, False, 0x1d)], str(got))
    # F. sticky modifiers from the extra keys bar make a shortcut by key position (wayvnc would drop them otherwise)
    await cdp.js("__rd.setSticky('Control', 1); __rd.setSticky('Shift', 1); true")
    m = len(log_lines())
    await ios_tap(cdp, "v")
    await settle()
    got = sent(m)
    check("sticky Ctrl + Shift, then 'v' on the phone keyboard: Ctrl+Shift+V",
          got == [("qkey", 0xffe3, True), ("qkey", 0xffe1, True), ("qkey", 0x76, True), ("qkey", 0x76, False), ("qkey", 0xffe1, False), ("qkey", 0xffe3, False)], str(got))
    await cdp.js("__rd.setSticky('Control', 1); true")
    m = len(log_lines())
    await ios_tap(cdp, "!")
    await settle()
    evts = since(m, ("qkey", "key"))
    got = [(e["t"], e["keysym"], e["down"]) for e in evts]
    bang = [e.get("keycode") for e in evts if e["keysym"] == 0x21]
    check("sticky Ctrl, then '!': Ctrl+Shift+1, like a keyboard",
          got == [("qkey", 0xffe1, True), ("qkey", 0xffe3, True), ("qkey", 0x21, True), ("qkey", 0x21, False), ("qkey", 0xffe3, False), ("qkey", 0xffe1, False)]
          and bang == [0x02, 0x02], f"{got} keycodes={bang}")
    st = await cdp.js("JSON.stringify(__rd.sticky)")
    check("sticky: one-shot modifiers clear after the shortcut", st == json.dumps({"Control": 0, "Alt": 0, "Shift": 0, "Super": 0}, separators=(",", ":")), st)
    # G. a paste into the box is typed; undo gestures leave the box alone
    m = len(log_lines())
    r = await cdp.js("""(() => { const b = document.getElementById('noVNC_keyboardinput');
      const p = new InputEvent('beforeinput', {inputType: 'insertFromPaste', data: 'ok?', cancelable: true, bubbles: true});
      const u = new InputEvent('beforeinput', {inputType: 'historyUndo', cancelable: true, bubbles: true});
      b.dispatchEvent(p); b.dispatchEvent(u); return [p.defaultPrevented, u.defaultPrevented]; })()""")
    await settle()
    got = [k for _, k, d in sent(m) if d]
    check("iPhone keyboard: pasted text is typed, an undo gesture sends nothing", r == [True, True] and got == [0x6f, 0x6b, 0x3f], f"{r} {got}")
    await cdp.js("__rd.hideKeyboard(); true")
    await settle()


async def tab_tests(cdp):
    """11/24, user report: the orange tab on the right is really small and hard to press."""
    await cdp.js("__rd.setZoom(1); __rd.closePanel(); __rd.settings.set('tabY', 0.5); __rd.settings.set('keysbar', false); __rd.settings.set('arrows', false); true")
    await settle(0.5)
    geo_js = """(() => { const h = document.getElementById('rd-handle'), g = h.querySelector('.grip');
      const r = h.getBoundingClientRect(), q = g.getBoundingClientRect();
      return {h: [r.left, r.top, r.width, r.height, r.right], g: [q.left, q.top, q.width, q.height, q.right], vw: innerWidth}; })()"""
    await cdp.js("document.getElementById('rd-handle').classList.remove('peek'); true")
    await asyncio.sleep(0.4)
    geo = await cdp.js(geo_js)
    h, g, vw = geo["h"], geo["g"], geo["vw"]
    check("tab: pill is 12 x 84 px at the right edge", round(g[2]) == 12 and round(g[3]) == 84 and abs(g[4] - vw) < 1, str(geo))
    check("tab: touch area 48 x 152 px reaching the screen edge", round(h[2]) == 48 and round(h[3]) == 152 and abs(h[4] - vw) < 1, str(geo))
    # a tap whose finger wobbles 10 px still opens the menu (it used to count as a drag past 6 px)
    x, y = g[0] + g[2] / 2, g[1] + g[3] / 2
    await cdp.touch("touchStart", [(x, y)])
    await cdp.touch("touchMove", [(x + 3, y + 5)])
    await cdp.touch("touchMove", [(x + 2, y + 10)])
    await asyncio.sleep(0.05)
    await cdp.touch("touchEnd", [])
    await asyncio.sleep(0.7)
    check("tab: a tap that wobbles a little still opens the menu", await cdp.js("document.getElementById('rd-panel').classList.contains('on')"))
    await cdp.js("__rd.closePanel(); true")
    await settle(0.6)
    # a clear drag moves it and leaves the menu shut
    m = len(log_lines())
    await cdp.swipe([(x, y)], 0, -80, steps=8)
    await settle(0.5)
    st = await cdp.js("[document.getElementById('rd-panel').classList.contains('on'), __rd.settings.get('tabY', 0.5)]")
    check("tab: dragging it up moves it and does not open the menu", st[0] is False and st[1] < 0.45, str(st))
    check("tab: touching it sends nothing to the desktop", not since(m, ("ptr", "qkey", "key")), str(since(m)[:4]))
    await cdp.js("__rd.settings.set('tabY', 0.5); true")
    # landscape iPhone with a safe area on both sides (a user screenshot: the pill sits ~60 px in from the edge)
    try:
        await cdp.call("Emulation.setSafeAreaInsetsOverride", insets={"top": 0, "left": 62, "right": 62, "bottom": 21})
        insets = True
    except RuntimeError as e:
        insets = False
        print("note: no safe-area emulation in this Chromium:", e)
    await cdp.call("Emulation.setDeviceMetricsOverride", width=912, height=420, deviceScaleFactor=3, mobile=True,
                   screenOrientation={"type": "landscapePrimary", "angle": 90})
    await settle(1.0)
    await cdp.js("document.getElementById('rd-handle').classList.remove('peek'); __rd.closePanel(); true")
    await asyncio.sleep(0.4)
    geo = await cdp.js(geo_js)
    h, g, vw = geo["h"], geo["g"], geo["vw"]
    if insets:
        check("tab (landscape): pill stays inside the safe area, touch area covers the strip to the edge",
              abs(g[4] - (vw - 62)) < 1 and abs(h[4] - vw) < 1 and round(h[2]) == 48 + 62, str(geo))
    for label, px in (("in the strip right of the pill", vw - 20), ("just left of the pill", g[0] - 25)):
        m = len(log_lines())
        await cdp.tap([(px, g[1] + g[3] / 2)], hold=0.06)
        await asyncio.sleep(0.7)
        ok = await cdp.js("document.getElementById('rd-panel').classList.contains('on')")
        check(f"tab (landscape): a tap {label} opens the menu and clicks nothing", ok and not since(m, "ptr"), f"x={px} {since(m, 'ptr')[:2]}")
        await cdp.js("__rd.closePanel(); true")
        await settle(0.6)
    if insets:
        await cdp.call("Emulation.setSafeAreaInsetsOverride", insets={})
    await cdp.call("Emulation.setDeviceMetricsOverride", width=390, height=844, deviceScaleFactor=3, mobile=True)
    await settle(1.0)


async def arrow_pad_tests(cdp):
    """11/23 (user requests): an arrow keys pad from the menu that shows and goes away, and an
    edge tab that is easier to hit."""
    await cdp.js("__rd.setZoom(1); __rd.closePanel(); __rd.hideKeyboard(); __rd.settings.set('keysbar', false); __rd.settings.set('arrows', false); __rd.settings.set('arrowsPos', null); true")
    await settle()
    vis = lambda: cdp.js("document.getElementById('rd-arrows').classList.contains('on')")
    check("arrows: off by default (hidden)", not await vis())
    # A. switch it on from the menu: hidden while the menu is open, shown once it closes
    await cdp.js("""(() => { __rd.openPanel(); for (const d of document.querySelectorAll('#rd-panel details')) d.open = true;
      const row = [...document.querySelectorAll('#rd-panel .rd-row')].find(r => r.textContent.startsWith('Arrow keys'));
      row.querySelector('input[type=checkbox]').click(); return true; })()""")
    await settle()
    with_panel = await vis()
    await cdp.js("__rd.closePanel(); true")
    await settle()
    check("arrows: switched on in the menu -> shown once the menu closes", (not with_panel) and await vis(), f"with panel: {with_panel}")
    r = await cdp.js("(() => { const r = document.getElementById('rd-arrows').getBoundingClientRect(); return [r.left, r.top, r.right, r.bottom, innerWidth, innerHeight]; })()")
    check("arrows: sits in the bottom-right corner, fully on screen", r[0] >= 0 and r[1] >= 0 and r[4] - 30 <= r[2] <= r[4] and r[5] - 30 <= r[3] <= r[5], str(r))
    sz = await cdp.js("[...document.querySelectorAll('#rd-arrows .key')].map(b => { const r = b.getBoundingClientRect(); return Math.min(r.width, r.height); })")
    check("arrows: four keys, each at least 48 px", len(sz) == 4 and min(sz) >= 48, str(sz))
    ov = await cdp.js("""(() => { const bs = [...document.querySelectorAll('#rd-arrows > button')].map(b => b.getBoundingClientRect());
      let n = 0; for (let i = 0; i < bs.length; i++) for (let j = i + 1; j < bs.length; j++) {
        const a = bs[i], b = bs[j]; if (a.left < b.right - 1 && b.left < a.right - 1 && a.top < b.bottom - 1 && b.top < a.bottom - 1) n++; }
      const p = document.getElementById('rd-arrows').getBoundingClientRect();
      const inside = bs.every(b => b.left >= p.left && b.right <= p.right + 0.5 && b.top >= p.top && b.bottom <= p.bottom + 0.5);
      return [n, inside, bs.length]; })()""")
    check("arrows: no buttons overlap, all inside the pad", ov == [0, True, 6], str(ov))
    center = lambda sel: cdp.js(f"(() => {{ const r = document.querySelector({json.dumps(sel)}).getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2]; }})()")
    # B. hold Up: one press while the finger is down (the desktop repeats it), released on lift
    up = await center('#rd-arrows .up')
    m = len(log_lines())
    await cdp.touch("touchStart", [up])
    await asyncio.sleep(0.7)
    during = [(e["keysym"], e["down"]) for e in since(m, ("qkey", "key"))]
    lit = await cdp.js("(() => { const b = document.querySelector('#rd-arrows .up'); return b.classList.contains('held') && getComputedStyle(b).gridArea.startsWith('up'); })()")
    await cdp.touch("touchEnd", [])
    await settle()
    after = [(e["keysym"], e["down"]) for e in since(m, ("qkey", "key"))]
    check("arrows: holding Up keeps exactly one Up pressed (desktop does the repeat)", during == [(0xff52, True)] and lit, f"{during} lit={lit}")
    check("arrows: lifting the finger releases Up", after == [(0xff52, True), (0xff52, False)], str(after))
    check("arrows: taps never reach the desktop as clicks", not since(m, "ptr") or all(e["mask"] == 0 for e in since(m, "ptr")), str(since(m, "ptr"))[:200])
    # C. each key sends its own arrow
    for name, ks in (("left", 0xff51), ("down", 0xff54), ("right", 0xff53)):
        p = await center(f'#rd-arrows .{name}')
        m = len(log_lines())
        await cdp.tap([p], hold=0.06)
        await settle()
        got = [(e["keysym"], e["down"]) for e in since(m, ("qkey", "key"))]
        check(f"arrows: {name} sends {name.capitalize()}", got == [(ks, True), (ks, False)], str(got))
    # D. sticky Shift from the extra keys bar wraps an arrow (select text)
    await cdp.js("__rd.setSticky('Shift', 1); true")
    p = await center('#rd-arrows .right')
    m = len(log_lines())
    await cdp.tap([p], hold=0.06)
    await settle()
    got = [(e["keysym"], e["down"]) for e in since(m, ("qkey", "key"))]
    check("arrows: sticky Shift + Right = Shift held around Right", got == [(0xffe1, True), (0xff53, True), (0xff53, False), (0xffe1, False)], str(got))
    # E. phone keyboard stays open while tapping the pad
    await cdp.js("__rd.showKeyboard(); true")
    await settle()
    p = await center('#rd-arrows .left')
    await cdp.tap([p], hold=0.06)
    await settle()
    check("arrows: tapping a key keeps the phone keyboard open", await cdp.js("document.activeElement && document.activeElement.id") == "noVNC_keyboardinput")
    await cdp.js("__rd.hideKeyboard(); true")
    # F. with the extra keys bar on, the pad sits above it
    await cdp.js("__rd.settings.set('keysbar', true); true")
    await settle()
    gap = await cdp.js("document.getElementById('rd-keys').getBoundingClientRect().top - document.getElementById('rd-arrows').getBoundingClientRect().bottom")
    check("arrows: stays above the extra keys bar", gap is not None and gap >= 0, f"gap={gap}")
    await cdp.js("__rd.settings.set('keysbar', false); true")
    await settle()
    # G. drag the grip to move it; the spot is remembered
    g = await center('#rd-arrows .grip')
    r0 = await cdp.js("(() => { const r = document.getElementById('rd-arrows').getBoundingClientRect(); return [r.left, r.top]; })()")
    m = len(log_lines())
    await cdp.swipe([g], -150, -300, steps=12)
    await settle()
    r1 = await cdp.js("(() => { const r = document.getElementById('rd-arrows').getBoundingClientRect(); return [r.left, r.top]; })()")
    pos = await cdp.js("__rd.settings.get('arrowsPos', null)")
    check("arrows: dragging the dots moves the pad", abs((r1[0] - r0[0]) + 150) < 12 and abs((r1[1] - r0[1]) + 300) < 12, f"{r0} -> {r1}")
    check("arrows: new spot saved, and dragging sends no keys", bool(pos) and pos["x"] < 1 and pos["y"] < 1 and not since(m, ("qkey", "key")), f"{pos}")
    await cdp.js("__rd.updateArrows(); true")
    r2 = await cdp.js("(() => { const r = document.getElementById('rd-arrows').getBoundingClientRect(); return [r.left, r.top]; })()")
    check("arrows: keeps its spot when redrawn", abs(r2[0] - r1[0]) <= 1 and abs(r2[1] - r1[1]) <= 1, f"{r1} vs {r2}")
    # H. a held key is released if the page loses focus (never stuck down on the desktop)
    up = await center('#rd-arrows .up')
    m = len(log_lines())
    await cdp.touch("touchStart", [up])
    await asyncio.sleep(0.2)
    await cdp.js("window.dispatchEvent(new Event('blur')); true")
    await settle()
    await cdp.touch("touchEnd", [])
    await settle()
    got = [(e["keysym"], e["down"]) for e in since(m, ("qkey", "key"))]
    check("arrows: losing focus releases a held key (once)", got == [(0xff52, True), (0xff52, False)], str(got))
    # I. its × hides it, turns the switch off and says how to get it back
    x = await center('#rd-arrows .x')
    await cdp.tap([x], hold=0.06)
    await settle()
    st = await cdp.js("[document.getElementById('rd-arrows').classList.contains('on'), __rd.settings.get('arrows', null), document.getElementById('rd-toast').textContent]")
    await cdp.js("__rd.openPanel(); true")
    sw = await cdp.js("[...document.querySelectorAll('#rd-panel .rd-row')].find(r => r.textContent.startsWith('Arrow keys')).querySelector('input').checked")
    await cdp.js("__rd.closePanel(); true")
    await settle()
    check("arrows: its × hides it and switches it off in the menu", st[0] is False and st[1] is False and sw is False and "Input controls" in (st[2] or ""), f"{st} switch={sw}")
    # J. edge tab: a bigger target, and a tap well inside it opens the menu
    hr = await cdp.js("(() => { const r = document.getElementById('rd-handle').getBoundingClientRect(); return [r.left, r.top, r.width, r.height]; })()")
    check("tab: touch area 48 x 152 px (not noVNC's 128 px wide buttons)", 47 <= hr[2] <= 49 and 151 <= hr[3] <= 153, str(hr))
    await cdp.tap([(hr[0] + 6, hr[1] + 12)], hold=0.06)
    await settle()
    check("tab: a tap near its far corner opens the menu", await cdp.js("document.getElementById('rd-panel').classList.contains('on')"))
    await asyncio.sleep(0.6)
    check("tab: ...and the menu stays open (the tap's own click does not close it)", await cdp.js("document.getElementById('rd-panel').classList.contains('on')"))
    await cdp.js("__rd.closePanel(); true")
    await settle(0.6)
    await cdp.tap([(hr[0] + hr[2] - 3, hr[1] + hr[3] / 2)], hold=0.06)
    await asyncio.sleep(0.7)
    check("tab: a tap on the visible pill opens the menu and it stays open", await cdp.js("document.getElementById('rd-panel').classList.contains('on')"))
    await cdp.tap([(10, 300)], hold=0.06)   # the strip of scrim left of the 92vw panel
    await settle(0.5)
    check("tab: tapping outside the menu still closes it", not await cdp.js("document.getElementById('rd-panel').classList.contains('on')"))
    await cdp.js("__rd.closePanel(); __rd.settings.set('arrowsPos', null); true")
    await settle()


async def mouse_tests(cdp):
    cdp.errors.clear()
    await cdp.call("Emulation.setTouchEmulationEnabled", enabled=False)
    await cdp.call("Emulation.setUserAgentOverride", userAgent="Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/155.0 Safari/537.36")
    await cdp.call("Emulation.setDeviceMetricsOverride", width=1280, height=800, deviceScaleFactor=1, mobile=False)
    await cdp.call("Page.navigate", url=BASE + "/")
    ok = False
    for _ in range(40):
        await asyncio.sleep(0.4)
        try:
            ok = await cdp.js("!!(window.__rd && __rd.connected())")
        except RuntimeError:
            ok = False
        if ok:
            break
    await cdp.call("Page.bringToFront")
    check("mouse: page reconnects", ok)
    if not ok:
        return
    await settle(0.8)
    exp = await cdp.js("(() => { const p = __rd.clientToFb(640, 400); return [Math.round(p.x), Math.round(p.y)]; })()")
    m = len(log_lines())
    await cdp.mouse("mouseMoved", 640, 400)
    await settle()
    ev = since(m, "ptr")
    check("mouse: hover move lands exactly under the pointer", ev and abs(ev[-1]["x"] - exp[0]) <= 1 and abs(ev[-1]["y"] - exp[1]) <= 1 and ev[-1]["mask"] == 0, f"exp={exp} got={ev[-2:]}")
    check("mouse: local trackpad cursor hidden while a mouse is used", await cdp.js("!document.getElementById('rd-cursor').classList.contains('on') && document.getElementById('rd-layer').classList.contains('mouse')"))

    for name, btn, bits, want in [("left", "left", 1, 1), ("right", "right", 2, 4), ("middle", "middle", 4, 2)]:
        m = len(log_lines())
        await cdp.mouse("mousePressed", 640, 400, button=btn, buttons=bits)
        await cdp.mouse("mouseReleased", 640, 400, button=btn, buttons=0)
        await settle()
        check(f"mouse: {name} click", masks(since(m, "ptr"))[-2:] == [want, 0], str(since(m, "ptr")))

    m = len(log_lines())
    await cdp.mouse("mousePressed", 640, 400, button="back", buttons=8)
    await cdp.mouse("mouseReleased", 640, 400, button="back", buttons=0)
    await settle()
    ev = since(m, "ptr")
    check("mouse: back button sent as extended button 8", any(e["mask"] == 128 and e.get("ext") for e in ev), str(ev))
    check("mouse: back button does not navigate", await cdp.js("location.pathname") == "/vnc.html")

    m = len(log_lines())
    await cdp.mouse("mouseWheel", 640, 400, deltaX=0, deltaY=120)
    await settle()
    ms = masks(since(m, "ptr"))
    check("mouse: wheel down = button 5 steps", ms.count(16) == 2, str(ms))
    m = len(log_lines())
    await cdp.mouse("mouseWheel", 640, 400, deltaX=0, deltaY=-60)
    await settle()
    ms = masks(since(m, "ptr"))
    check("mouse: wheel up = button 4", ms.count(8) == 1, str(ms))

    m = len(log_lines())
    await cdp.mouse("mousePressed", 500, 300, button="left", buttons=1)
    for i in range(1, 6):
        await cdp.mouse("mouseMoved", 500 + 20 * i, 300, button="left", buttons=1)
        await asyncio.sleep(0.03)
    await cdp.mouse("mouseReleased", 600, 300, button="left", buttons=0)
    await settle()
    ev = since(m, "ptr")
    check("mouse: drag holds the left button while moving", len([e for e in ev if e["mask"] == 1]) >= 3 and ev[-1]["mask"] == 0, str(ev[:2] + ev[-2:]))
    # Extra keys bar also works via real mouse clicks (without sending clicks to the desktop)
    await cdp.js("__rd.settings.set('keysbar', true); true")
    await settle()
    p_esc = await cdp.js("""(() => { const b = [...document.querySelectorAll('#rd-keys button')].find(x => x.textContent === 'Esc');
      const r = b.getBoundingClientRect(); return [Math.round(r.left + r.width/2), Math.round(r.top + r.height/2)]; })()""")
    m = len(log_lines())
    await cdp.mouse("mousePressed", p_esc[0], p_esc[1], button="left", buttons=1)
    await cdp.mouse("mouseReleased", p_esc[0], p_esc[1], button="left", buttons=0)
    await settle()
    ks = [(e["keysym"], e["down"]) for e in since(m, ("qkey", "key"))]
    check("mouse: clicking Esc on the extra keys bar sends Escape once", ks == [(0xff1b, True), (0xff1b, False)], str(ks))
    await cdp.js("__rd.settings.set('keysbar', false); true")
    await settle()
    check("mouse: no JavaScript errors", not cdp.errors, " | ".join(cdp.errors[:5]))


async def extra_phone_tests(cdp):
    """Edge swipe, zoom bar/minimap on the phone (runs after phone_tests, touch mode reset)."""
    await cdp.js("__rd.setMode('trackpad'); __rd.setZoom(1); __rd.closePanel(); true")
    await settle()
    # swipe in from the right edge opens the menu, sends no click
    m = len(log_lines())
    await cdp.jswipe([(386, 400)], -80, 0, steps=8)
    await settle()
    ok = await cdp.js("document.getElementById('rd-panel').classList.contains('on')")
    check("edge: swipe in from the right edge opens the menu", ok)
    check("edge: edge swipe sends no button press", all(e["mask"] == 0 for e in since(m, "ptr")), str(since(m, "ptr")))
    await cdp.js("__rd.closePanel(); true")
    await settle()
    # tab is slim when idle
    w = await cdp.js("(() => { const h = document.getElementById('rd-handle'); h.classList.remove('peek'); return Math.round(h.querySelector('.grip').getBoundingClientRect().width); })()")
    await asyncio.sleep(0.3)
    w = await cdp.js("Math.round(document.querySelector('#rd-handle .grip').getBoundingClientRect().width)")
    check("tab: idle tab is a slim pill (12 px)", w == 12, f"width={w}")
    # zoom to 3x -> zoom bar and minimap appear
    await cdp.js("__rd.zoomTo(3); true")
    await settle(0.8)
    st = await cdp.js("({bar: document.getElementById('rd-zoombar').classList.contains('on'), map: document.getElementById('rd-minimap').classList.contains('on'), pct: document.querySelector('#rd-zoombar .pct').textContent})")
    check("zoom: zoom bar and overview map shown when zoomed", st["bar"] and st["map"] and st["pct"] == "300%", str(st))
    # drag on the minimap moves the view
    r = await cdp.js("(() => { const r = document.querySelector('#rd-minimap canvas').getBoundingClientRect(); return [r.left, r.top, r.width, r.height]; })()")
    before = await cdp.js("[__rd.view.panX, __rd.view.panY]")
    x, y = r[0] + r[2] * 0.9, r[1] + r[3] * 0.85
    await cdp.js(f"""(() => {{ const m = document.getElementById('rd-minimap');
      const ev = (t, x, y) => m.dispatchEvent(new PointerEvent(t, {{pointerId: 7, pointerType: 'touch', clientX: x, clientY: y, bubbles: true, cancelable: true}}));
      ev('pointerdown', {x}, {y}); ev('pointermove', {x - 5}, {y - 2}); ev('pointerup', {x - 5}, {y - 2}); return true; }})()""")
    await settle()
    after = await cdp.js("[__rd.view.panX, __rd.view.panY]")
    vis = await cdp.js("(() => { const p = __rd.clientToFb(innerWidth / 2, innerHeight / 2); return [p.x, p.y]; })()")
    check("zoom: dragging the overview map moves the view there", after != before and vis[0] > 1920 * 0.7, f"before={before} after={after} center={vis}")
    # idle: the overview map disappears completely (not just dimmed) and lets taps through
    await asyncio.sleep(4.2)
    st = await cdp.js("""(() => { const m = document.getElementById('rd-minimap'), cs = getComputedStyle(m);
      const r = m.getBoundingClientRect(); const hit = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
      return {gone: m.classList.contains('gone'), vis: cs.visibility, op: cs.opacity, pe: cs.pointerEvents, hitMap: !!(hit && m.contains(hit)),
              bar: document.getElementById('rd-zoombar').classList.contains('on')}; })()""")
    check("zoom: overview map disappears when you stop zooming", st["gone"] and st["vis"] == "hidden" and st["op"] == "0" and st["pe"] == "none", str(st))
    check("zoom: hidden map does not block taps on the desktop", not st["hitMap"], str(st))
    check("zoom: zoom bar stays while zoomed in", st["bar"], str(st))
    # zooming again brings it back
    await cdp.js("__rd.zoomTo(3.2); true")
    await settle(0.6)
    st = await cdp.js("(() => { const m = document.getElementById('rd-minimap'), cs = getComputedStyle(m); return {gone: m.classList.contains('gone'), vis: cs.visibility, op: cs.opacity}; })()")
    check("zoom: overview map comes back when you zoom again", not st["gone"] and st["vis"] == "visible" and st["op"] == "1", str(st))
    await cdp.js("__rd.zoomTo(3); true")
    # zoom bar buttons
    await cdp.js("document.querySelector('#rd-zoombar [data-a=out]').click(); true")
    await settle()
    z = await cdp.js("__rd.view.zoom")
    check("zoom: zoom-out button steps down", z and 2.4 < z < 2.6, f"zoom={z}")
    await cdp.js("document.querySelector('#rd-zoombar [data-a=fit]').click(); true")
    await settle()
    check("zoom: fit button returns to the whole screen", await cdp.js("__rd.view.zoom") == 1)
    await cdp.js("document.querySelector('#rd-zoombar [data-a=fit]').click(); true") if False else None
    await cdp.js("__rd.zoomToggle(); true")
    await settle()
    z = await cdp.js("__rd.view.zoom")
    check("zoom: toggle goes back to the last zoom level", z and 2.4 < z < 2.6, f"zoom={z}")
    await cdp.js("__rd.setZoom(1); true")
    mz, az = await cdp.js("[__rd.maxZoom(), __rd.actualZoom()]")
    check("zoom: max zoom goes past actual size on a phone", mz and mz >= az * 1.4, f"max={mz} actual={az}")


async def bugfix_phone_tests(cdp):
    """Bug check 11/22: staggered finger lift, touchcancel, quiet re-measure."""
    await cdp.js("__rd.setZoom(1); __rd.closePanel(); __rd.setMode('touch'); true")
    await settle()
    # A. touch mode: pinch, lift one finger first, the other slides -> no click/drag
    m = len(log_lines())
    a, b = [10, 170, 420], [11, 220, 420]
    await cdp.jtouch("touchstart", [a, b], [a, b])
    for k in range(1, 9):
        a2, b2 = [10, 170 - 6 * k, 420], [11, 220 + 6 * k, 420]
        await cdp.jtouch("touchmove", [a2, b2], [a2, b2]); await asyncio.sleep(0.02)
    await cdp.jtouch("touchend", [a2], [b2])
    for k in range(1, 6):
        a3 = [10, a2[1] + 8 * k, 430]
        await cdp.jtouch("touchmove", [a3], [a3]); await asyncio.sleep(0.02)
    await cdp.jtouch("touchend", [], [a3])
    await settle()
    ev = since(m, "ptr")
    check("bugfix: staggered lift after a pinch sends no click or drag (touch mode)", all(e["mask"] == 0 for e in ev), str(masks(ev)))
    await cdp.js("__rd.setZoom(1); __rd.setMode('trackpad'); true")
    await settle()
    # B. a cancelled tap never clicks
    m = len(log_lines())
    f = [[10, 200, 500]]
    await cdp.jtouch("touchstart", f, f); await asyncio.sleep(0.05)
    await cdp.jtouch("touchcancel", [], f)
    await settle()
    ev = since(m, "ptr")
    check("bugfix: touchcancel does not click", all(e["mask"] == 0 for e in ev), str(masks(ev)))
    # ...but a normal tap still does
    m = len(log_lines())
    await cdp.jtap([(200, 500)])
    await settle()
    check("bugfix: normal tap still clicks", 1 in masks(since(m, "ptr")), str(masks(since(m, "ptr"))))
    # C. a resize / keyboard re-measure does not bring the hidden overview map back
    await cdp.js("__rd.zoomTo(3); true")
    await asyncio.sleep(4.2)
    gone0 = await cdp.js("document.getElementById('rd-minimap').classList.contains('gone')")
    await cdp.js("window.dispatchEvent(new Event('resize')); if (window.visualViewport) visualViewport.dispatchEvent(new Event('resize')); true")
    await settle(0.7)
    gone1 = await cdp.js("document.getElementById('rd-minimap').classList.contains('gone')")
    z = await cdp.js("__rd.view.zoom")
    check("bugfix: resize keeps the overview map hidden (and the zoom)", gone0 and gone1 and 2.9 < z < 3.1, f"before={gone0} after={gone1} zoom={z}")
    await cdp.js("__rd.setZoom(1); true")
    await settle()


async def view_tests(cdp):
    """12/1 user reports: zoom turned pixelated above ~323% in portrait (the view is now drawn at the
    screen's resolution), a pinch jumped (now the point under the fingers stays there), show all
    windows, and "Send and paste" typed ^[[200~ into terminals (now Super+V)."""
    fake = os.environ.get("RD_FAKE_DIR", "")
    await cdp.js("__rd.closePanel(); __rd.setMode('trackpad'); __rd.setZoom(1); __rd.settings.set('smooth', false); true")
    await settle()

    # each fake desktop pixel names itself (fake_rfb.py), so reading the phone's view back says which
    # desktop pixel is drawn where; it must be the one the pointer maths (clientToFb) says
    async def sample(fracs):
        return await cdp.js("""(async (fr) => {
          await new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r)));
          const v = document.getElementById('rd-view'), ctx = v.getContext('2d'), k = v.width / innerWidth;
          const r = __rd.viewRect(), s = r.width / __rd.fb().w;
          const x0 = Math.max(0, r.left) + 2, x1 = Math.min(innerWidth, r.right) - 2, y0 = Math.max(0, r.top) + 2, y1 = Math.min(innerHeight, r.bottom) - 2;
          return fr.map(([a, b]) => {
            const px = Math.floor((x0 + (x1 - x0) * a) * k), py = Math.floor((y0 + (y1 - y0) * b) * k);
            const d = ctx.getImageData(px, py, 1, 1).data, f = __rd.clientToFb((px + 0.5) / k, (py + 0.5) / k);
            const got = [(d[2] >> 4) * 256 + d[0], (d[2] & 15) * 256 + d[1]], want = [Math.floor(f.x), Math.floor(f.y)];
            const tol = 2 + 1 / (s * k);
            return {at: [px, py], got, want, ok: d[3] === 255 && Math.abs(got[0] - want[0]) <= tol && Math.abs(got[1] - want[1]) <= tol};
          }); })(%s)""" % json.dumps(fracs))
    FR = [[0, 0], [0.5, 0.5], [1, 1], [0.27, 0.81], [0.9, 0.1]]

    # zoomed out (shrinking the desktop) the browser scales it itself: sharpest (12/1 later, his report)
    css = """(() => { const v = document.getElementById('rd-view'), c = __rd.rfb._canvas, r = c.getBoundingClientRect(), w = __rd.viewRect();
      return {zoom: __rd.view.zoom, drawing: __rd.usingDraw(), viewShown: getComputedStyle(v).display !== 'none', op: getComputedStyle(c).opacity,
              off: Math.max(Math.abs(r.left - w.left), Math.abs(r.top - w.top), Math.abs(r.width - w.width), Math.abs(r.height - w.height))}; })()"""
    for z in ("1", "1.3"):
        await cdp.js(f"__rd.setZoom({z}, 120, 400); true")
        await settle(0.3)
        st = await cdp.js(css)
        check(f"view: zoom {st['zoom']:.2f} (shrinking): the browser scales the desktop, exactly where the pointer maths puts it",
              not st["drawing"] and not st["viewShown"] and st["op"] == "1" and st["off"] < 0.6, str(st))
    # magnifying: drawn by us at the screen's resolution (iOS blurred the big CSS-scaled layer)
    for z in ("3.23", "6", "__rd.maxZoom()"):
        await cdp.js(f"__rd.setZoom({z}, 120, 400); true")
        await settle(0.3)
        info = await cdp.js("""(() => { const v = document.getElementById('rd-view'), k = Math.min(3, devicePixelRatio);
          return {zoom: __rd.view.zoom, drawing: __rd.usingDraw(), tf: __rd.rfb._canvas.style.transform, op: getComputedStyle(__rd.rfb._canvas).opacity,
                  size: [v.width, v.height], want: [Math.round(innerWidth * k), Math.round(innerHeight * k)]}; })()""")
        rows = await sample(FR)
        check(f"view: zoom {info['zoom']:.2f} (magnifying) is drawn sharp and exact in a screen-sized canvas",
              info["drawing"] and all(r["ok"] for r in rows) and info["tf"] in ("", "none") and info["op"] == "0" and info["size"] == info["want"], f"{info} {rows}")

    # iOS "Request Desktop Website": the page is shown zoomed out (visual viewport scale < 1); the
    # view counts that in its pixel density and a hint says how to switch back
    st = await cdp.js("({webkit: __rd.webkitScalesBest, k: __rd.pixelRatio(), dpr: devicePixelRatio})")
    check("iPhone: WebKit keeps the browser's own scaling while shrinking (12/1), at the screen's density",
          st["webkit"] is True and abs(st["k"] - min(3, st["dpr"])) < 0.01, str(st))
    await cdp.js("__rd.setZoom(1); true")
    await cdp.call("Emulation.setPageScaleFactor", pageScaleFactor=0.5)
    await settle(0.6)
    st = await cdp.js("""(() => { __rd.desktopSiteHint(); const t = document.getElementById('rd-toast');
      return {scale: visualViewport.scale, k: __rd.pixelRatio(), toast: t ? t.textContent : ''}; })()""")
    await cdp.call("Emulation.setPageScaleFactor", pageScaleFactor=1)
    await settle(0.4)
    if st["scale"] < 0.9:
        check("iPhone desktop-website mode: drawing counts the zoomed-out page and the hint names the fix",
              abs(st["k"] - 3 * st["scale"]) < 0.05 and "Request Mobile Website" in st["toast"], str(st))
    else:
        skip("iPhone desktop-website mode", f"this Chromium would not zoom the page out ({st})")

    # pinch: the desktop point under the fingers stays under them, wherever the pointer is
    await cdp.js("__rd.setZoom(1); __rd.cursor.x = 1900; __rd.cursor.y = 1060; __rd.renderCursor(); true")   # pointer on the dock
    await settle()
    p0 = await cdp.js("__rd.clientToFb(120, 360)")
    m = len(log_lines())
    await cdp.jswipe([(90, 360), (150, 360)], 0, 0, steps=12, spread=45)
    await settle()
    st = await cdp.js("(() => { const p = __rd.clientToFb(120, 360), r = __rd.viewRect(); return {zoom: __rd.view.zoom, p: [p.x, p.y], top: r.top, height: r.height, cur: [__rd.cursor.x, __rd.cursor.y]}; })()")
    ev = since(m, "ptr")
    check("pinch: zooms in 2.5x (fingers 60 -> 150 px apart)", 2.3 < st["zoom"] < 2.7, str(st))
    check("pinch: the point under the fingers stays under them (no jump to the pointer)", abs(st["p"][0] - p0["x"]) < 3 and abs(st["p"][1] - p0["y"]) < 3, f"before={p0} after={st}")
    check("pinch: in portrait the view is not snapped to the middle", abs(st["top"] - (844 - st["height"]) / 2) > 40, str(st))
    check("pinch: the pointer comes to where you zoomed", abs(st["cur"][0] - p0["x"]) <= 1 and abs(st["cur"][1] - p0["y"]) <= 1 and ev and ev[-1]["mask"] == 0, f"cursor={st['cur']} ptr={ev[-2:]}")
    check("pinch: sends no clicks", all(e["mask"] == 0 for e in ev), str(masks(ev)))

    # show all windows (the desktop's own overview through the bridge, fake-qs here)
    st = await cdp.js("fetch('/api/overview').then(r => r.json())")
    check("overview: bridge finds it (Quickshell), closed", st == {"available": True, "open": False}, str(st))
    st = await cdp.js("(() => { const b = document.getElementById('rd-show-windows'); return !!b && !b.hidden && b === document.querySelector('#rd-panel .rd-body').firstElementChild; })()")
    check("overview: 'Show all windows' is the first thing in the menu", st)
    st = await cdp.js("""fetch('/api/overview', {method: 'POST', headers: {'Content-Type': 'application/json'}, body: '{"action": "open"}'}).then(r => r.status)""")
    check("overview: opening it without the request header is refused", st == 403, str(st))
    active = os.path.join(fake, "active.json")
    with open(active, "w") as f:
        json.dump({"address": "0x111", "at": [200, 100], "size": [1280, 720], "monitor": 0}, f)
    w = await cdp.js("fetch('/api/window').then(r => r.json())")
    check("overview: focused window reported in desktop pixels", w == {"address": "0x111", "x": 0, "y": 0, "w": 1920, "h": 1080}, str(w))
    flag = os.path.join(fake, "overview")

    async def wait_open():
        for _ in range(30):
            if os.path.exists(flag):
                return open(flag).read().strip()
            await asyncio.sleep(0.1)
        return ""
    await cdp.jswipe([(110, 620), (160, 600), (210, 600), (260, 620)], 0, -150, steps=10)
    qml = await wait_open()
    check("overview: 4-finger swipe up opens it, on the desktop session's display", qml.endswith("overview/shell.qml"), repr(qml))
    await settle(0.5)
    st = await cdp.js("({zoom: __rd.view.zoom, direct: !!__rd.directTap})")
    check("overview: whole desktop shown while it is up", st["zoom"] == 1 and not st["direct"], str(st))
    m = len(log_lines())
    const_cur = await cdp.js("[__rd.cursor.x, __rd.cursor.y]")
    await cdp.tap([(300, 450)])
    await settle()
    ev = since(m, "ptr")
    down = [e for e in ev if e["mask"] == 1]
    check("overview: a tap clicks at the pointer, not under the finger",
          down and abs(down[0]["x"] - const_cur[0]) <= 1 and abs(down[0]["y"] - const_cur[1]) <= 1 and ev[-1]["mask"] == 0,
          f"cursor={const_cur} ptr={ev}")
    with open(active, "w") as f:       # the desktop focuses the picked window and the overview closes
        json.dump({"address": "0x222", "at": [840, 460], "size": [480, 270], "monitor": 0}, f)
    os.unlink(flag)
    await asyncio.sleep(1.2)
    st = await cdp.js("(() => { const p = __rd.fbToClient(1320, 742.5); return {zoom: __rd.view.zoom, c: [p.x, p.y], cur: [__rd.cursor.x, __rd.cursor.y], direct: !!__rd.directTap}; })()")
    check("overview: the picked window fills the phone, centred", st["zoom"] > 2 and abs(st["c"][0] - 195) < 2 and abs(st["c"][1] - 422) < 2 and not st["direct"], str(st))
    check("overview: the pointer moves onto the picked window", abs(st["cur"][0] - 1320) <= 1 and abs(st["cur"][1] - 742.5) <= 1, str(st))
    v1 = await cdp.js("__rd.getView()")
    await cdp.js("__rd.openPanel(); true")
    await settle()
    await cdp.js("document.getElementById('rd-show-windows').click(); true")
    qml = await wait_open()
    await settle(0.4)
    st = await cdp.js("({zoom: __rd.view.zoom, panel: document.getElementById('rd-panel').classList.contains('on')})")
    check("overview: the menu button opens it (menu closes, whole desktop shown)", bool(qml) and st["zoom"] == 1 and not st["panel"], f"{qml!r} {st}")
    lbl = "({pill: !document.getElementById('rd-ov-close').hidden, label: document.querySelector('#rd-show-windows .rd-quick-text span').textContent})"
    st = await cdp.js(lbl)
    check("overview: while it is up, no close pill covers the picture, and the menu button offers to close it", not st["pill"] and st["label"].startswith("Close"), str(st))
    await cdp.js("document.getElementById('rd-show-windows').click(); true")          # tapped again (12/1 later, his ask)
    await asyncio.sleep(1.2)
    v2 = await cdp.js("__rd.getView()")
    st = await cdp.js(lbl)
    check("overview: tapping the button again closes it; the view goes back to where it was",
          not os.path.exists(flag) and abs(v2["zoom"] - v1["zoom"]) < 1e-6 and abs(v2["panX"] - v1["panX"]) < 0.5
          and abs(v2["panY"] - v1["panY"]) < 0.5 and not st["pill"] and st["label"] == "Show all windows", f"before={v1} after={v2} {st}")
    # a desktop with an overview of its own brings a program for it; the bundled one is then left alone
    own, said = os.path.join(fake, "own-overview"), os.path.join(fake, "own-said")
    with open(own, "w") as f:
        f.write("""#!/bin/bash
S="$RD_FAKE_DIR/own-open"; [[ ${WAYLAND_DISPLAY:-} == wayland-rd-test ]] || exit 1
[[ -e $RD_FAKE_DIR/own-broken ]] && exit 1
case $1 in state) [[ -e $S ]] && echo open || echo closed ;; open) echo open >> "$RD_FAKE_DIR/own-said"; touch "$S" ;; close) echo close >> "$RD_FAKE_DIR/own-said"; rm -f "$S" ;; esac
""")
    os.chmod(own, 0o755)
    post = "(a) => fetch('/api/overview', {method: 'POST', headers: {'Content-Type': 'application/json', 'X-RD-Request': '1'}, body: JSON.stringify({action: a})}).then(r => r.json())"
    got = [await cdp.js(f"({post})('open')"), await cdp.js("fetch('/api/overview').then(r => r.json())"), await cdp.js(f"({post})('open')"), await cdp.js(f"({post})('close')")]
    check("overview: the desktop's own one is used where it brings a program for it",
          got == [{"ok": True, "open": True}, {"available": True, "open": True}, {"ok": True, "open": True}, {"ok": True, "open": False}]
          and open(said).read().split() == ["open", "close"] and not os.path.exists(flag), str(got))
    open(os.path.join(fake, "own-broken"), "w").close()
    got = [await cdp.js(f"({post})('open')"), os.path.exists(flag), await cdp.js(f"({post})('close')")]
    check("overview: and when that program fails, the bundled one does it", got == [{"ok": True, "open": True}, True, {"ok": True, "open": False}], str(got))
    os.unlink(own)
    os.unlink(active)
    w = await cdp.js("fetch('/api/window').then(r => r.json())")
    check("overview: no focused window = empty answer", w == {}, str(w))

    # Send and paste: clipboard first, then Super+V (Omarchy's paste for every app, terminals too)
    await cdp.js("__rd.setZoom(1); true")
    m = len(log_lines())
    await cdp.js("""(() => { const t = [...document.querySelectorAll('#rd-panel textarea')].find(t => !t.readOnly); t.value = 'echo pasted';
      [...document.querySelectorAll('#rd-panel .rd-btn')].find(b => b.textContent === 'Send and paste').click(); return true; })()""")
    await asyncio.sleep(1.0)
    ev = since(m)
    ci = next((i for i, e in enumerate(ev) if e["t"] in ("cut", "cut-ext")), None)
    ks = [(e["keysym"], e["down"]) for e in ev[(ci or 0):] if e["t"] in ("qkey", "key")]
    check("paste: Send and paste = desktop clipboard, then Super+V", ci is not None and ks == [(0xffeb, True), (0x76, True), (0x76, False), (0xffeb, False)], f"cut_at={ci} keys={ks}")
    await cdp.js("[...document.querySelectorAll('#rd-panel .rd-seg button')].find(b => b.textContent === 'Ctrl+Shift+V').click(); true")
    m = len(log_lines())
    await cdp.js("__rd.pasteOnDesktop(); true")
    await asyncio.sleep(0.9)
    ks = [(e["keysym"], e["down"]) for e in since(m, ("qkey", "key"))]
    check("paste: 'Paste with' Ctrl+Shift+V", ks == [(0xffe3, True), (0xffe1, True), (0x56, True), (0x56, False), (0xffe1, False), (0xffe3, False)], str(ks))
    await cdp.js("[...document.querySelectorAll('#rd-panel .rd-seg button')].find(b => b.textContent === 'Super+V').click(); __rd.closePanel(); __rd.settings.set('smooth', true); __rd.setZoom(1); true")
    await settle()


async def bugfix_mouse_tests(cdp):
    """Held mouse buttons are released when the window loses focus."""
    await cdp.js("__rd.setZoom(1); true")
    await cdp.mouse("mouseMoved", 600, 400)
    await settle(0.2)
    m = len(log_lines())
    await cdp.mouse("mousePressed", 600, 400, button="left", buttons=1)
    await settle(0.2)
    await cdp.js("window.dispatchEvent(new Event('blur')); true")
    await settle(0.2)
    ev = since(m, "ptr")
    check("bugfix: window blur releases a held mouse button", ev and ev[0]["mask"] == 1 and ev[-1]["mask"] == 0, str(masks(ev)))
    await cdp.mouse("mouseReleased", 600, 400, button="left", buttons=0)
    await settle(0.2)


async def desktop_zoom_tests(cdp):
    """Mouse/Mac style zoom: pinch-wheel, shortcuts, edge panning (desktop viewport)."""
    await cdp.js("__rd.setZoom(1); true")
    await settle()
    # 12/7 (his report: in a desktop browser text looks weird until zoomed in): Chromium shrinks a
    # CSS-scaled canvas with plain bilinear filtering, which drops strokes from text, so outside
    # WebKit the client draws the whole-screen view itself at 'high' quality, smoothing even when
    # "Smooth scaling" is off (that switch is for crisp pixels when magnifying)
    for smooth in ("true", "false"):
        await cdp.js(f"__rd.settings.set('smooth', {smooth}); __rd.setZoom(1); true")
        await settle(0.6)
        st = await cdp.js("""(() => { const v = document.getElementById('rd-view'), c = __rd.rfb._canvas, k = __rd.pixelRatio();
          return {webkit: __rd.webkitScalesBest, shrinking: __rd.shrinking(), drawing: __rd.usingDraw(), shown: getComputedStyle(v).display !== 'none',
                  op: getComputedStyle(c).opacity, size: [v.width, v.height], want: [Math.round(innerWidth * k), Math.round(innerHeight * k)],
                  paint: __rd.lastPaint}; })()""")
        check(f"desktop browser: the whole-screen view is drawn smoothed at high quality (Smooth scaling {'on' if smooth == 'true' else 'off'})",
              not st["webkit"] and st["shrinking"] and st["drawing"] and st["shown"] and st["op"] == "0" and st["size"] == st["want"]
              and st["paint"] and st["paint"]["smooth"] is True and st["paint"]["quality"] == "high", str(st))
    await cdp.js("__rd.setZoom(__rd.actualZoom() * 2, 640, 400); true")
    await settle(0.6)
    st = await cdp.js("({shrinking: __rd.shrinking(), drawing: __rd.usingDraw(), paint: __rd.lastPaint})")
    check("desktop browser: Smooth scaling off still gives crisp pixels when magnifying",
          not st["shrinking"] and st["drawing"] and st["paint"] and st["paint"]["smooth"] is False, str(st))
    await cdp.js("__rd.settings.set('smooth', true); __rd.setZoom(1); true")
    await settle()
    # trackpad pinch = wheel with ctrlKey but no Ctrl key held -> local zoom, nothing sent
    m = len(log_lines())
    for _ in range(6):
        await cdp.call("Input.dispatchMouseEvent", type="mouseWheel", x=640, y=400, deltaX=0, deltaY=-40, modifiers=2, pointerType="mouse")
        await asyncio.sleep(0.03)
    await settle()
    z = await cdp.js("__rd.view.zoom")
    sent = [e for e in since(m, "ptr") if e["mask"] in (8, 16)]
    check("mac: trackpad pinch zooms the view locally", z and z > 1.5, f"zoom={z}")
    check("mac: trackpad pinch is not sent as scroll", not sent, str(sent))
    # real Ctrl + wheel still goes to the desktop
    await cdp.call("Input.dispatchKeyEvent", type="rawKeyDown", key="Control", code="ControlLeft", windowsVirtualKeyCode=17, modifiers=2)
    m = len(log_lines())
    z0 = await cdp.js("__rd.view.zoom")
    await cdp.call("Input.dispatchMouseEvent", type="mouseWheel", x=640, y=400, deltaX=0, deltaY=120, modifiers=2, pointerType="mouse")
    await settle()
    await cdp.call("Input.dispatchKeyEvent", type="keyUp", key="Control", code="ControlLeft", windowsVirtualKeyCode=17)
    await settle()
    check("mac: real Ctrl+scroll goes to the desktop", 16 in masks(since(m, "ptr")) and await cdp.js("__rd.view.zoom") == z0, str(masks(since(m, "ptr"))))
    # Ctrl+Alt+= / Ctrl+Alt+0 are local
    await cdp.js("__rd.setZoom(1); __rd.focusRemote(); true")
    m = len(log_lines())
    await cdp.call("Input.dispatchKeyEvent", type="rawKeyDown", key="=", code="Equal", windowsVirtualKeyCode=187, modifiers=3)
    await cdp.call("Input.dispatchKeyEvent", type="keyUp", key="=", code="Equal", windowsVirtualKeyCode=187, modifiers=3)
    await settle()
    z = await cdp.js("__rd.view.zoom")
    keys = [e for e in since(m, ("qkey", "key")) if e["keysym"] in (0x3d, 0x2b)]
    check("keys: Ctrl+Alt+= zooms in locally", z and z > 1.1, f"zoom={z}")
    check("keys: Ctrl+Alt+= is not sent to the desktop", not keys, str(keys))
    # edge panning: zoom 3x, park the mouse at the left edge, the view slides
    await cdp.js("__rd.zoomTo(3, {x: 640, y: 400}); true")
    await settle()
    p0 = await cdp.js("__rd.view.panX")
    m = len(log_lines())
    await cdp.mouse("mouseMoved", 4, 400)
    await asyncio.sleep(0.8)
    p1 = await cdp.js("__rd.view.panX")
    check("mouse: pushing against the left edge slides the view", p1 > p0 + 50, f"panX {p0} -> {p1}")
    xs = [e["x"] for e in since(m, "ptr")]
    check("mouse: desktop pointer follows while the view slides", len(xs) >= 3 and xs[-1] < xs[0], str(xs[:3] + xs[-3:]))
    await cdp.mouse("mouseMoved", 640, 400)
    await cdp.js("__rd.setZoom(1); true")
    # tab: hover peeks, click opens the menu
    hb = await cdp.js("(() => { const r = document.getElementById('rd-handle').getBoundingClientRect(); return [r.left + r.width - 3, r.top + r.height / 2]; })()")
    await cdp.mouse("mouseMoved", hb[0], hb[1])
    await cdp.mouse("mousePressed", hb[0], hb[1], button="left", buttons=1)
    await cdp.mouse("mouseReleased", hb[0], hb[1], button="left", buttons=0)
    await settle()
    check("tab: clicking the tab opens the menu", await cdp.js("document.getElementById('rd-panel').classList.contains('on')"))
    await cdp.js("__rd.closePanel(); true")


async def file_tests(cdp):
    import shutil
    home = os.path.expanduser("~")
    tdir = os.path.join(home, "Downloads", "rd-test-tmp")
    shutil.rmtree(tdir, ignore_errors=True)
    os.makedirs(tdir)
    os.symlink("/etc", os.path.join(tdir, "etc-link"))
    with open(os.path.join(tdir, "hello é.txt"), "w") as f:
        f.write("hello from the PC")
    try:
        d = await cdp.js("fetch('/api/files?dir=Downloads/rd-test-tmp').then(r => r.json())")
        names = [e["name"] for e in d.get("entries", [])]
        check("files: lists a folder", "hello é.txt" in names, str(d))
        check("files: symlink pointing outside home is hidden", "etc-link" not in names, str(names))
        txt = await cdp.js("fetch('/api/download?path=' + encodeURIComponent('Downloads/rd-test-tmp/hello é.txt')).then(async r => [r.status, r.headers.get('content-disposition'), await r.text()])")
        check("files: download returns the file with a UTF-8 filename", txt[0] == 200 and txt[2] == "hello from the PC" and "filename*=UTF-8''hello%20%C3%A9.txt" in (txt[1] or ""), str(txt))
        for bad in ["../", ".config", "Downloads/../../etc", "Downloads/rd-test-tmp/etc-link"]:
            st = await cdp.js(f"fetch('/api/files?dir=' + encodeURIComponent({json.dumps(bad)})).then(r => r.status)")
            check(f"files: refuses {bad!r}", st in (403, 404), f"status={st}")
        st = await cdp.js("fetch('/api/download?path=' + encodeURIComponent('Downloads/rd-test-tmp/etc-link/hostname')).then(r => r.status)")
        check("files: refuses download through an escaping symlink", st in (403, 404), f"status={st}")
        st = await cdp.js("fetch('/api/download?path=' + encodeURIComponent('.bashrc')).then(r => r.status)")
        check("files: refuses hidden files", st == 403, f"status={st}")
        # upload
        st = await cdp.js("(() => { const f = new FormData(); f.append('file', new Blob(['x']), 'a.txt'); return fetch('/api/upload?dir=Downloads/rd-test-tmp', {method: 'POST', body: f}).then(r => r.status); })()")
        check("files: upload without the request header is refused", st == 403, f"status={st}")
        res = await cdp.js("""(() => { const f = new FormData();
          f.append('file', new Blob(['first']), 'up.txt'); f.append('file', new Blob(['second']), '../evil.txt');
          return fetch('/api/upload?dir=Downloads/rd-test-tmp', {method: 'POST', body: f, headers: {'X-RD-Request': '1'}}).then(r => r.json()); })()""")
        files_now = sorted(os.listdir(tdir))
        check("files: upload saves files, strips path tricks", res.get("saved") == ["up.txt", "evil.txt"] and "evil.txt" in files_now and not os.path.exists(os.path.join(home, "Downloads", "evil.txt")), f"{res} {files_now}")
        res = await cdp.js("""(() => { const f = new FormData(); f.append('file', new Blob(['third']), 'up.txt');
          return fetch('/api/upload?dir=Downloads/rd-test-tmp', {method: 'POST', body: f, headers: {'X-RD-Request': '1'}}).then(r => r.json()); })()""")
        check("files: name collision gets a numbered copy", res.get("saved") == ["up (1).txt"], str(res))
        check("files: no partial files left behind", not [n for n in os.listdir(tdir) if n.endswith(".part")])
    finally:
        shutil.rmtree(tdir, ignore_errors=True)


async def audio_tests(cdp):
    async with aiohttp.ClientSession(cookies=await session_cookies(cdp)) as s:
        for codec in ("pcm", "opus"):
            try:
                async with s.ws_connect(BASE.replace("http", "ws") + f"/api/audio?codec={codec}", headers={"Origin": BASE}) as ws:
                    hdr = await asyncio.wait_for(ws.receive(), 5)
                    sizes = []
                    t_end = asyncio.get_running_loop().time() + 1.5
                    while asyncio.get_running_loop().time() < t_end:
                        m = await asyncio.wait_for(ws.receive(), 3)
                        if m.type == aiohttp.WSMsgType.BINARY:
                            sizes.append(len(m.data))
                    ok = json.loads(hdr.data).get("codec") == codec and len(sizes) >= 30
                    if codec == "pcm":
                        ok = ok and all(n == 3840 for n in sizes)
                    check(f"audio: /api/audio streams {codec} (~50 frames/s)", ok, f"frames={len(sizes)} sizes={sizes[:5]}")
            except Exception as e:
                check(f"audio: /api/audio streams {codec}", False, repr(e))
        try:
            async with s.ws_connect(BASE.replace("http", "ws") + "/api/audio", headers={"Origin": "https://evil.example"}) as ws:
                check("audio: foreign origin refused", False, "accepted")
        except aiohttp.WSServerHandshakeError as e:
            check("audio: foreign origin refused", e.status == 403, str(e.status))
    # in-page player (headless Chrome launched with autoplay allowed)
    await cdp.js("__rd.settings.set('sound', true); __rd.audio.start(); true")
    await asyncio.sleep(2.5)
    st = await cdp.js("({running: __rd.audio.running, codec: __rd.audio.codec, stats: __rd.audioStats || null})")
    check("audio: player runs in the page and buffers sound", st["running"] and st["stats"] and st["stats"]["bufferedMs"] > 30, str(st))
    check("audio: Opus is used when the browser can decode it", st["codec"] == "opus", str(st))
    await audio_heal_tests(cdp)
    await cdp.js("__rd.audio.stop(); __rd.settings.set('sound', false); true")


async def audio_heal_tests(cdp):
    """12/2026: on an iPhone the sound stopped and stayed off until a reload. The player heals itself."""
    async def until(expr, tries=40, delay=0.2):
        for _ in range(tries):
            if await cdp.js(expr):
                return True
            await asyncio.sleep(delay)
        return False
    health = "__rd.audio.health()"
    flowing = "(__rd.audio.running && __rd.audioStats && __rd.audioStats.bufferedMs > 30 && __rd.audio.health().fedAgo < 500)"
    # a stream that goes quiet without closing (a dead connection) is restarted by the watchdog
    h0 = (await cdp.js(health))["heals"]
    await cdp.js("__rd.audio._test.stall(); true")
    ok = await until(f"__rd.audio.health().heals > {h0}", tries=30)
    h = await cdp.js(health)
    check("audio heal: a stream that goes quiet is restarted", ok and h["lastHeal"] == "no sound data", str(h))
    check("audio heal: sound flows again after the restart", await until(flowing, tries=15), str(await cdp.js(health)))
    # the browser pauses the player and its resume() never answers (an iPhone, until a tap)
    await cdp.js("(() => { const c = __rd.audio._test.context(); c.resume = () => new Promise(() => {}); c.suspend(); return true; })()")
    ok = await until("__rd.audio.health().tapNeeded", tries=20)
    toast = await cdp.js("(() => { const t = document.getElementById('rd-toast'); return t && t.classList.contains('on') ? t.textContent : ''; })()")
    check("audio heal: a paused player asks for a tap", ok and "Tap anywhere to turn the sound back on" in (toast or ""), f"tapNeeded={ok} toast={toast!r}")
    await cdp.js("(() => { delete __rd.audio._test.context().resume; document.dispatchEvent(new PointerEvent('pointerup', {bubbles: true})); return true; })()")
    ok = await until("__rd.audio.health().ctx === 'running' && !__rd.audio.health().tapNeeded", tries=20)
    check("audio heal: a tap resumes the sound", ok and await until(flowing, tries=15), str(await cdp.js(health)))
    # start() must never hang on a resume() that never answers (it used to lock the sound off until a reload)
    await cdp.js("(() => { __rd.audio.stop(); __rd.audio._test.context().resume = () => new Promise(() => {}); return true; })()")
    t0 = asyncio.get_running_loop().time()
    await cdp.js("__rd.audio.start().then(() => true)")
    took = asyncio.get_running_loop().time() - t0
    h = await cdp.js(health)
    check("audio heal: start() gives up on a stuck resume() instead of locking up", took < 4 and not h["starting"] and not h["running"] and h["tapNeeded"], f"took={took:.1f}s {h}")
    await cdp.js("(() => { delete __rd.audio._test.context().resume; document.dispatchEvent(new PointerEvent('pointerup', {bubbles: true})); return true; })()")
    check("audio heal: the next tap starts the sound", await until(flowing, tries=25), str(await cdp.js(health)))
    # the page's reports reach the bridge's log
    out = Path(os.environ.get("RD_FAKE_DIR", "/nonexistent"), "webvnc.out")
    log = out.read_text() if out.exists() else ""
    check("audio heal: the bridge logs listeners and the page's reports",
          "audio: listener connected" in log and "audio: page reports event=restarted the stream" in log and "why=no sound data" in log,
          "\n".join(l for l in log.splitlines() if l.startswith("audio:"))[-600:])


def load_bridge():
    """The bridge's own code as a module (for the cursor detector's functions)."""
    import importlib.util
    spec = importlib.util.spec_from_file_location("webvnc_under_test", str(Path(__file__).resolve().parent.parent / "webvnc.py"))
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


def paint_cursor(cand, bare, w, cx, cy):
    """bare (RGB bytes, w wide) with the candidate's drawn cursor laid on it, hotspot at (cx, cy)."""
    nw, nh, xh, yh, px = cand["drawn"]
    out, ox, oy = bytearray(bare), round(cx - xh), round(cy - yh)
    h = len(bare) // (3 * w)
    for y in range(nh):
        for x in range(nw):
            a, r, g, b = px[y * nw + x]
            xx, yy = ox + x, oy + y
            if a <= 0 or not (0 <= xx < w and 0 <= yy < h):
                continue
            j, ia = 3 * (yy * w + xx), 1 - a / 255
            out[j:j + 3] = bytes(min(255, round(c + bare[j + i] * ia)) for i, c in enumerate((r, g, b)))
    return bytes(out)


def background(kind, w, h):
    if kind == "dark":
        return bytes((22, 25, 30)) * (w * h)
    if kind == "light":
        return bytes((246, 246, 246)) * (w * h)
    return bytes(((x * 7 + y * 3) % 256 if c == 0 else (x * 2 + y * 9) % 256 if c == 1 else (x * y) % 256)
                 for y in range(h) for x in range(w) for c in range(3))      # busy


async def cursor_tests(cdp):
    """12/2: the phone's pointer and a mouse's pointer take the desktop's cursor shape (his ask: the
    resize arrows over a window's edge). The bridge works the shape out from two screenshots."""
    wv = load_bridge()
    # 1. the detector tells the theme's cursors apart, on dark, light and busy backgrounds
    cands = wv.load_cursor_theme("default", 24, 1.6)
    W = 83
    right = total = 0
    wrong = []
    for kind in ("dark", "light", "busy"):
        bare = background(kind, W, W)
        for c in cands:
            total += 1
            found = wv.match_cursor(cands, (W, W, bare), (W, W, paint_cursor(c, bare, W, 41.6, 41.6)), 41.6, 41.6)
            same = found is not None and (found is c or found["drawn"][4] == c["drawn"][4])
            right += same
            if not same:
                wrong.append(f"{kind}:{c['msg']['id']}->{found['msg']['id'] if found else None}")
    check("cursor: the detector tells the theme's cursors apart (dark, light, busy)", len(cands) >= 20 and right >= total - 3,
          f"{right}/{total} right, {len(cands)} cursors; wrong: {wrong[:6]}")
    nothing = wv.match_cursor(cands, (W, W, background("dark", W, W)), (W, W, background("dark", W, W)), 41.6, 41.6)
    check("cursor: no cursor showing gives no shape", nothing is None, str(nothing))

    # 2. end to end: fake screenshots around the fake pointer (800,500 on a 1.5x monitor at 200,100)
    fake = Path(os.environ["RD_FAKE_DIR"])
    cands15 = wv.load_cursor_theme("default", 24, 1.5)
    by_name = {n: c for c in cands15 for n in c["names"]}
    want, then = by_name.get("se-resize") or by_name["bottom_right_corner"], by_name["text"]
    W15, cx = 78, (800 - 774) * 1.5
    bare = background("dark", W15, W15)
    def stage(cand):
        (fake / "cursor-bare.ppm").write_bytes(b"P6\n78 78\n255\n" + bare)
        (fake / "cursor-painted.ppm").write_bytes(b"P6\n78 78\n255\n" + paint_cursor(cand, bare, W15, cx, cx))
    stage(want)
    async with aiohttp.ClientSession(cookies=await session_cookies(cdp)) as s:
        try:
            async with s.ws_connect(BASE.replace("http", "ws") + "/api/cursor", headers={"Origin": BASE}) as ws:
                msg = json.loads((await asyncio.wait_for(ws.receive(), 6)).data)
                check("cursor: /api/cursor sends the shape under the pointer", msg.get("id") == want["msg"]["id"]
                      and str(msg.get("png", "")).startswith("data:image/png;base64,") and msg.get("nominal") == 72,
                      f"got {msg.get('id')} nominal={msg.get('nominal')}, want {want['msg']['id']}")
        except Exception as e:
            check("cursor: /api/cursor sends the shape under the pointer", False, repr(e))
        try:
            async with s.ws_connect(BASE.replace("http", "ws") + "/api/cursor", headers={"Origin": "https://evil.example"}):
                check("cursor: foreign origin refused", False, "accepted")
        except aiohttp.WSServerHandshakeError as e:
            check("cursor: foreign origin refused", e.status == 403, str(e.status))
    grim_log = (fake / "grim.log").read_text() if (fake / "grim.log").exists() else ""
    check("cursor: screenshots are a small box around the pointer, with and without the cursor",
          "-g 774,474 52x52 -" in grim_log and "-g 774,474 52x52 -c -" in grim_log, grim_log[-200:])

    # 3. the page: the drawn pointer and a mouse's pointer take the shape, and follow a change
    async def until(expr, tries=40):
        for _ in range(tries):
            if await cdp.js(expr):
                return True
            await asyncio.sleep(0.2)
        return False
    ok = await until(f"!!(__rd.cursorShape() && __rd.cursorShape().id === {json.dumps(want['msg']['id'])})")
    st = await cdp.js("""(() => { const i = document.querySelector('#rd-cursor img'); return {
        img: !!i && i.src.startsWith('data:image/png'), w: i && i.width, shaped: document.getElementById('rd-cursor').classList.contains('shaped'),
        hot: __rd.cursorHot, rule: [...document.styleSheets].some(ss => { try { return [...ss.cssRules].some(r => r.cssText.includes('#rd-layer.mouse') && r.cssText.includes('url(')); } catch (e) { return false; } }) }; })()""")
    check("cursor: the phone's pointer shows the desktop's shape (resize arrow)", ok and st["img"] and st["shaped"] and st["w"] == 24
          and abs(st["hot"]["x"] - want["msg"]["hx"] * 24 / 72) < 0.01, str(st))
    check("cursor: a mouse's pointer gets the same shape", await until("[...document.styleSheets].some(ss => { try { return [...ss.cssRules].some(r => r.cssText.includes('#rd-layer.mouse') && r.cssText.includes('url(')); } catch (e) { return false; } })", 15))
    stage(then)
    ok = await until(f"!!(__rd.cursorShape() && __rd.cursorShape().id === {json.dumps(then['msg']['id'])})", 40)
    check("cursor: a new shape follows when the cursor changes (text bar)", ok, str(await cdp.js("__rd.cursorShape() && __rd.cursorShape().id")))


async def background_pause_tests(cdp):
    """A page left in the background disconnects (no live capture) and reconnects on return."""
    async def wait_for(expr, want, tries=50):
        v = None
        for _ in range(tries):
            await asyncio.sleep(0.2)
            try:
                v = await cdp.js(expr)
            except RuntimeError:
                v = None
            if v == want:
                return True
        return False
    ok = await wait_for("__rd.connected()", True)
    check("background: connected before the test", ok)
    await cdp.js("__rd.settings.set('sound', true); __rd.audio.start(); true")
    sound_before = await wait_for("__rd.audio.running", True)
    # a visible page is never paused, even with a zero delay
    await cdp.js("__rd.settings.set('bgPauseMs', 0); __rd.backgroundCheck(); true")
    await settle(0.6)
    check("background: a visible page stays connected", await cdp.js("__rd.connected()"))
    # hide the page
    await cdp.js("""(() => { window.__hid = true;
      Object.defineProperty(document, 'hidden', {configurable: true, get: () => window.__hid});
      Object.defineProperty(document, 'visibilityState', {configurable: true, get: () => window.__hid ? 'hidden' : 'visible'});
      document.dispatchEvent(new Event('visibilitychange')); return true; })()""")
    await settle(0.2)
    await cdp.js("__rd.backgroundCheck(); true")
    gone = await wait_for("__rd.connected()", False)
    paused = await cdp.js("__rd.pausedInBackground")
    check("background: a hidden page disconnects", gone and paused, f"gone={gone} paused={paused}")
    # it must not reconnect on its own while still hidden
    await asyncio.sleep(1.5)
    check("background: stays disconnected while hidden", not await cdp.js("__rd.connected()"))
    # show it again
    await cdp.js("window.__hid = false; document.dispatchEvent(new Event('visibilitychange')); true")
    back = await wait_for("__rd.connected()", True)
    check("background: reconnects when the page is shown again", back)
    sound_back = await wait_for("__rd.audio.running && !!__rd.audioStats && __rd.audio.health().fedAgo < 500", True)
    check("background: the sound comes back by itself after the reconnect (no tap)", sound_before and sound_back,
          f"before={sound_before} {await cdp.js('__rd.audio.health()')}")
    await cdp.js("__rd.audio.stop(); __rd.settings.set('sound', false); true")
    await cdp.js("delete document.hidden; delete document.visibilityState; __rd.settings.set('bgPauseMs', 60000); true")


async def privacy_tests(cdp):
    """Privacy screen panel controls & /api/privacy + privacy-aware displays response."""
    st = await cdp.js("(async () => (await fetch('/api/privacy', {cache: 'no-store'})).json())()")
    check("privacy: /api/privacy reports available",
          st.get("available") is True and st.get("on") is False, str(st))

    await cdp.js("__rd.openPanel(); true")
    await settle(0.4)
    ui_init = await cdp.js("""(() => {
      const imgs = [...document.querySelectorAll('#rd-panel details')];
      const sec = imgs.find(d => d.querySelector('summary')?.textContent?.trim() === 'Privacy screen');
      if (!sec) return { found: false };
      const btns = [...sec.querySelectorAll('button')].map(b => ({ text: b.textContent.trim(), hidden: b.style.display === 'none' }));
      return { found: true, hidden: sec.hidden, btns };
    })()""")
    check("privacy: panel section visible with Turn on button",
          ui_init.get("found") and not ui_init.get("hidden")
          and any(b["text"] == "Turn on" and not b["hidden"] for b in ui_init.get("btns", []))
          and any(b["text"] == "Turn off without locking" and b["hidden"] for b in ui_init.get("btns", [])),
          str(ui_init))

    await cdp.js("""(() => {
      const sec = [...document.querySelectorAll('#rd-panel details')].find(d => d.querySelector('summary')?.textContent?.trim() === 'Privacy screen');
      sec.querySelector('button.rd-btn.primary').click();
      return true;
    })()""")
    await settle(0.5)
    after_on = await cdp.js("""(async () => {
      const st = await (await fetch('/api/privacy', {cache: 'no-store'})).json();
      const sec = [...document.querySelectorAll('#rd-panel details')].find(d => d.querySelector('summary')?.textContent?.trim() === 'Privacy screen');
      const btns = [...sec.querySelectorAll('button')].map(b => ({ text: b.textContent.trim(), hidden: b.style.display === 'none' }));
      const dataOn = sec.querySelector('[data-on]')?.dataset.on;
      const disp = await (await fetch('/api/displays', {cache: 'no-store'})).json();
      return { st, btns, dataOn, dispPrivacy: disp.privacy };
    })()""")
    check("privacy: Turn on updates state, reveals Turn off without locking, and sets privacy displays flag",
          after_on["st"].get("on") is True and after_on["st"].get("keep") is True
          and after_on["dataOn"] == "1" and after_on["dispPrivacy"] is True
          and any(b["text"] == "Turn off and lock" and not b["hidden"] for b in after_on["btns"])
          and any(b["text"] == "Turn off without locking" and not b["hidden"] for b in after_on["btns"]),
          str(after_on))

    await cdp.js("""(() => {
      const sec = [...document.querySelectorAll('#rd-panel details')].find(d => d.querySelector('summary')?.textContent?.trim() === 'Privacy screen');
      const sw = sec.querySelector('input[type="checkbox"]');
      sw.checked = false;
      sw.dispatchEvent(new Event('change'));
      return true;
    })()""")
    await settle(0.4)
    st_unkept = await cdp.js("(async () => (await fetch('/api/privacy', {cache: 'no-store'})).json())()")
    check("privacy: Keep locked switch updates keep=false",
          st_unkept.get("on") is True and st_unkept.get("keep") is False, str(st_unkept))

    await cdp.js("""(() => {
      const sec = [...document.querySelectorAll('#rd-panel details')].find(d => d.querySelector('summary')?.textContent?.trim() === 'Privacy screen');
      [...sec.querySelectorAll('button')].find(b => b.textContent.trim() === 'Turn off without locking').click();
      return true;
    })()""")
    await settle(0.4)
    st_off_unlocked = await cdp.js("(async () => (await fetch('/api/privacy', {cache: 'no-store'})).json())()")
    check("privacy: Turn off without locking turns privacy off",
          st_off_unlocked.get("on") is False, str(st_off_unlocked))

    # Turn back on, then Turn off and lock
    await cdp.js("""(() => {
      const sec = [...document.querySelectorAll('#rd-panel details')].find(d => d.querySelector('summary')?.textContent?.trim() === 'Privacy screen');
      sec.querySelector('button.rd-btn.primary').click();
      return true;
    })()""")
    await settle(0.4)
    await cdp.js("""(() => {
      const sec = [...document.querySelectorAll('#rd-panel details')].find(d => d.querySelector('summary')?.textContent?.trim() === 'Privacy screen');
      sec.querySelector('button.rd-btn.primary').click();
      return true;
    })()""")
    await settle(0.4)
    st_final = await cdp.js("(async () => (await fetch('/api/privacy', {cache: 'no-store'})).json())()")
    check("privacy: Turn off and lock turns privacy off cleanly",
          st_final.get("on") is False, str(st_final))

    # Reset panel and switch back to checked default
    await cdp.js("""(() => {
      const sec = [...document.querySelectorAll('#rd-panel details')].find(d => d.querySelector('summary')?.textContent?.trim() === 'Privacy screen');
      const sw = sec.querySelector('input[type="checkbox"]');
      sw.checked = true;
      sw.dispatchEvent(new Event('change'));
      return true;
    })()""")
    await settle(0.3)
    await cdp.js("__rd.closePanel(); true")


async def video_tests(cdp):
    """The picture as video: asked for, told its colours, and given up on a browser whose decoder fails."""
    async def wait_for(expr, want=True, tries=40):
        for _ in range(tries):
            await asyncio.sleep(0.15)
            try:
                if await cdp.js(expr) == want:
                    return True
            except RuntimeError:
                pass
        return False
    if not await cdp.js("__rd.video.possible"):
        return skip("video", "this Chromium has no VideoDecoder")
    await cdp.js("__rd.video.set(true); true")
    await settle(0.5)
    await wait_for("__rd.connected()")
    encs = since(0, "encodings")[-1]["encs"]
    if 50 not in encs:
        return skip("video", "this Chromium cannot decode H.264")
    check("video: asked for first, still pictures behind it", encs.index(50) < encs.index(7), str(encs[:6]))
    # the decoder is told the colours, and the page is marked only once a picture has come out
    r = await cdp.js("""(async () => {
      const Real = Object.getPrototypeOf(VideoDecoder), keep = Real.prototype.configure; let seen;
      Real.prototype.configure = function (c) { seen = c; };
      const d = new VideoDecoder({ output() {}, error() {} });
      d.configure({ codec: 'avc1.424033', codedWidth: 64, codedHeight: 64 }); const avc = seen.colorSpace;
      d.configure({ codec: 'vp8' }); const vp8 = seen.colorSpace;
      Real.prototype.configure = keep; d.close();
      return { avc, vp8: vp8 === undefined, cls: document.body.classList.contains('rd-video') }; })()""")
    check("video: the decoder is told the colours of H.264, and of nothing else",
          r["avc"] == {"primaries": "bt709", "transfer": "iec61966-2-1", "matrix": "bt709", "fullRange": False} and r["vp8"], str(r))
    check("video: the page is not marked while still pictures come", r["cls"] is False, str(r))
    broken = """(() => { const d = new VideoDecoder({ output() {}, error() {} });
      d.configure({ codec: 'avc1.424033', codedWidth: 64, codedHeight: 64 });
      d.decode(new EncodedVideoChunk({ type: 'key', timestamp: 0, data: new Uint8Array([0,0,0,1,0x65,1,2,3,4,5,6,7,8]) })); return true; })()"""
    for n, want in ((1, True), (2, False)):
        mark = len(log_lines())
        await cdp.js(broken)
        again = False
        for _ in range(50):
            await asyncio.sleep(0.15)
            e = since(mark, "encodings")
            if e:
                again = True
                break
        back = await wait_for("!!__rd.rfb && __rd.connected()")
        has = again and 50 in e[-1]["encs"]
        check("video: a failing decoder connects again by itself" if want else "video: the second failure goes back to still pictures on this device",
              again and back and has == want and (await cdp.js("__rd.settings.get('video', 'on')")) == ("on" if want else "off"), f"again={again} back={back} has={has}")
    mark = len(log_lines())
    await cdp.js("__rd.video.set(true); true")
    await settle(1.2)
    e = since(mark, "encodings")
    check("video: the switch in the menu brings it back", bool(e) and 50 in e[-1]["encs"] and await wait_for("__rd.connected()"))
    # the bridge must not squeeze the picture a second time
    async with aiohttp.ClientSession(cookie_jar=aiohttp.CookieJar(unsafe=True)) as s:
        await s.post(BASE + "/login", data={"password": PASSWORD})
        async with s.ws_connect(BASE + "/websockify", protocols=("binary",), compress=15) as ws:
            ext = ws._response.headers.get("Sec-WebSocket-Extensions", "")
    check("video: the bridge sends the picture uncompressed", "deflate" not in ext, ext)


async def quick_tests(cdp):
    """12/31: the page keeps its files (versioned addresses, all modules named up front), and bugs found on the way."""
    r = await cdp.js("""(async () => {
      const page = await (await fetch('/vnc.html', { cache: 'no-store' })).text();
      const map = JSON.parse(page.match(/<script type="importmap">(.*?)<\\/script>/)[1]).imports;
      const head = async (u) => { const a = await fetch(u, { cache: 'no-store' }); return [a.status, a.headers.get('cache-control'), a.headers.get('content-encoding')]; };
      return { n: Object.keys(map).length, pre: (page.match(/rel="modulepreload"/g) || []).length, first: page.indexOf('importmap') < page.indexOf('modulepreload'),
        kept: await head(map['/core/rfb.js']), ours: await head(map['/rd/main.js']), old: await head('/rd/main.js?v=old'), plain: await head('/rd/main.js'),
        same: (await import('/core/rfb.js')).default === __rd.RFB && (await import('/app/ui.js')).default === __rd.UI,
        settings: !/fetch\\('\\.\\/(defaults|mandatory)/.test(page) }; })()""")
    check("quick: every module is named up front, with its version", r["n"] > 50 and r["pre"] == r["n"] and r["first"] and r["settings"], str(r))
    check("quick: the browser may keep a file of this version, and no other", "immutable" in r["kept"][1] and "immutable" in r["ours"][1]
          and r["old"][1] == "no-store" and r["plain"][1] == "no-store" and r["kept"][2] == "gzip", str(r))
    check("quick: every module exists only once", r["same"] is True, str(r))
    async with aiohttp.ClientSession() as s:
        a = await s.get(BASE + "/rd/main.js?v=1")
        b = await s.get(BASE + "/core/rfb.js?v=1", allow_redirects=False)
        check("quick: no file without a login", a.status == 403 and b.status == 302, f"{a.status} {b.status}")
    sys.path.insert(0, os.path.dirname(HERE))
    import webvnc as w
    n = w.clean_filename("ж" * 180 + ".pdf")
    check("files: a long Cyrillic name fits and keeps its ending", len(n.encode()) <= 200 and n.endswith("ж.pdf") and w.clean_filename("a.txt") == "a.txt", n)
    # many guesses at the same moment: no more than five are looked at
    asked = []

    class Guess:
        async def post(self):
            return {"password": "wrong"}
    keep, naps = w.check_password, w.asyncio.sleep
    w.check_password = lambda pw: asked.append(pw) or False
    w.asyncio.sleep = lambda t: naps(0)
    try:
        codes = [x.status for x in await asyncio.gather(*(w.login_post(Guess()) for _ in range(30)))]
    finally:
        w.check_password, w.asyncio.sleep = keep, naps
    check("login: thirty guesses at once, five are looked at, the rest are locked out", len(asked) == 5 and codes.count(401) == 4 and codes.count(429) == 26, f"{len(asked)} {codes}")


async def polish_tests(cdp):
    """12/8 polish pass: noVNC's control styles no longer leak into ours, layout fixes, drawn icons,
    toasts that wrap and stay clear of noVNC's status line, the restyled disconnected screen, motion."""
    async def wait_for(expr, want=True, tries=60):
        for _ in range(tries):
            await asyncio.sleep(0.2)
            try:
                if await cdp.js(expr) == want:
                    return True
            except RuntimeError:
                pass
        return False
    await cdp.call("Emulation.setUserAgentOverride", userAgent=IPHONE_UA, platform="iPhone")
    await cdp.call("Emulation.setDeviceMetricsOverride", width=390, height=844, deviceScaleFactor=3, mobile=True)
    await cdp.call("Emulation.setTouchEmulationEnabled", enabled=True, maxTouchPoints=5)
    if not await wait_for("__rd.connected()"):
        await cdp.js("__rd.UI.connect(); true")
    check("polish: connected before the test", await wait_for("__rd.connected()"))
    check("polish: the tab is named after the computer, not 'noVNC'", await cdp.js("document.title") == "127 · Remote desktop",
          await cdp.js("document.title"))
    check("polish: the status dot stops pulsing once connected", await cdp.js(
        "(() => { const d = document.querySelector('#rd-panel .rd-dot'); return d.classList.contains('ok') && !d.classList.contains('busy'); })()"))

    # 1. noVNC's button and slider styles are undone for ours
    await cdp.js("__rd.openPanel(); document.querySelectorAll('#rd-panel details').forEach(d => d.open = true); true")
    await settle(0.5)
    r = await cdp.js("""(() => {
      const p = document.getElementById('rd-panel').getBoundingClientRect();
      const x = document.querySelector('#rd-panel header .rd-icon-btn');
      const xr = x.getBoundingClientRect(), b = getComputedStyle(document.querySelector('#rd-panel .rd-btn'));
      return {xw: Math.round(xr.width), gap: Math.round(p.right - xr.right), svg: !!x.querySelector('svg'), text: x.textContent,
              minw: b.minWidth, bgimg: b.backgroundImage}; })()""")
    check("polish: the menu's close button is a 40 px circle near the corner (was 208 px wide)",
          r["xw"] <= 44 and r["gap"] <= 30 and r["svg"] and r["text"] == "", str(r))
    check("polish: menu buttons have no noVNC minimum width or grey overlay", r["minw"] == "0px" and r["bgimg"] == "none", str(r))
    await cdp.js("__rd.zoomTo(2); true")
    await settle(0.4)
    r = await cdp.js("""(() => {
      const z = document.querySelector('#rd-panel .rd-zoomrow .rd-range'), v = document.querySelector('#rd-panel input[aria-label=Volume]');
      const row = z.closest('.rd-zoomrow').getBoundingClientRect(), zs = getComputedStyle(z);
      return {zw: Math.round(z.getBoundingClientRect().width), row: Math.round(row.width), vw: v ? Math.round(v.getBoundingClientRect().width) : -1,
              clip: zs.clipPath, fill: zs.getPropertyValue('--fill').trim(),
              want: (z.value - z.min) / (z.max - z.min) * 100}; })()""")
    check("polish: the zoom slider fills its row (noVNC fixed it at 125 px)", r["zw"] >= r["row"] - 70 and r["zw"] > 160, str(r))
    check("polish: the volume slider is wider than noVNC's 125 px", r["vw"] > 140, str(r))
    check("polish: sliders are not clipped and fill up to the knob",
          r["clip"] == "none" and r["fill"].endswith("%") and abs(float(r["fill"][:-1]) - r["want"]) < 0.5 and r["want"] > 0, str(r))
    await cdp.js("__rd.setZoom(1); true")

    # 2. the workspace buttons sit right under their label (a 140 px gap opened above the second row)
    r = await cdp.js("""[...document.querySelectorAll('#rd-panel .rd-wsrow')].map(w => {
      const l = w.querySelector('.rd-row-label').getBoundingClientRect(), g = w.querySelector('.rd-ws').getBoundingClientRect();
      return [Math.round(l.height), Math.round(g.top - l.bottom)]; })""")
    check("polish: workspace rows have no gap under their label", len(r) == 2 and all(h < 50 and gap < 16 for h, gap in r), str(r))

    # 3. drawn icons instead of text symbols
    r = await cdp.js("""(() => {
      const files = document.querySelectorAll('#rd-panel .rd-file');
      return {sumChevron: getComputedStyle(document.querySelector('#rd-panel summary'), '::after').content,
              files: files.length, fileIcons: document.querySelectorAll('#rd-panel .rd-file .ico svg').length,
              chev: !!document.querySelector('#rd-handle .chev svg')}; })()""")
    check("polish: section chevrons, file icons and the edge tab are drawn",
          r["sumChevron"] in ('""', "''") and r["chev"] and r["fileIcons"] == r["files"], str(r))

    # 4. Esc closes the key mappings dialog first and leaves the menu open
    await cdp.js("[...document.querySelectorAll('#rd-panel button')].find(b => b.textContent === 'Key mappings…').click(); true")
    await settle(0.3)
    opened = await cdp.js("document.getElementById('rd-dialog').classList.contains('on')")
    sel = await cdp.js("getComputedStyle(document.querySelector('#rd-dialog select')).minWidth")
    await cdp.call("Input.dispatchKeyEvent", type="rawKeyDown", key="Escape", code="Escape", windowsVirtualKeyCode=27)
    await cdp.call("Input.dispatchKeyEvent", type="keyUp", key="Escape", code="Escape", windowsVirtualKeyCode=27)
    await settle(0.3)
    st = await cdp.js("[document.getElementById('rd-dialog').classList.contains('on'), document.getElementById('rd-panel').classList.contains('on')]")
    check("polish: Esc closes the key mappings dialog and leaves the menu open", opened and st == [False, True], f"opened={opened} {st}")
    check("polish: the dialog's menus have their own width, not noVNC's 8em", sel == "130px", sel)

    # 5. the section opens with an animation, and "reduce motion" turns motion off
    help_sec = "[...document.querySelectorAll('#rd-panel details')].find(x => x.querySelector('summary').textContent === 'Help')"
    counts = []
    for _ in range(2):                       # every time, not just the first (a CSS animation only ran once)
        await cdp.js(help_sec + ".open = false; true")
        await settle(0.15)
        await cdp.js(help_sec + ".open = true; true")
        await settle(0.06)
        counts.append(await cdp.js(help_sec + ".querySelector('.rd-section-body').getAnimations().length"))
    check("polish: a section's contents ease in every time it opens", all(c >= 1 for c in counts), str(counts))
    await cdp.call("Emulation.setEmulatedMedia", features=[{"name": "prefers-reduced-motion", "value": "reduce"}])
    await settle(0.2)
    dur = await cdp.js("getComputedStyle(document.getElementById('rd-panel')).transitionDuration")
    await cdp.call("Emulation.setEmulatedMedia", features=[{"name": "prefers-reduced-motion", "value": ""}])
    check("polish: with Reduce Motion on, the menu doesn't slide", dur in ("0.001s", "1e-03s"), dur)
    await cdp.js("__rd.closePanel(); true")
    await settle(0.4)

    # 6. toasts: up to three lines in portrait, and below noVNC's status line when it shows
    await cdp.js("__rd.toast('Privacy screen off. The computer is locked: type your password to unlock.', 4000); true")
    await settle(0.45)
    r = await cdp.js("""(() => { const s = document.querySelector('#rd-toast span');
      return {lines: Math.round(s.getBoundingClientRect().height / parseFloat(getComputedStyle(s).lineHeight)), cut: s.scrollHeight > s.clientHeight + 1}; })()""")
    check("polish: a long toast wraps instead of being cut off in portrait", r["lines"] >= 2 and not r["cut"], str(r))
    await cdp.js("__rd.UI.showStatus('Status line test', 'normal', 3000); __rd.toast('After the status', 3000); true")
    await settle(0.6)
    r = await cdp.js("""(() => { const s = document.getElementById('noVNC_status').getBoundingClientRect(), t = document.getElementById('rd-toast').getBoundingClientRect();
      return {sb: Math.round(s.bottom), tt: Math.round(t.top), sw: Math.round(s.width), vw: innerWidth}; })()""")
    check("polish: noVNC's status line is a small card, and toasts sit below it", r["tt"] >= r["sb"] and r["sw"] < r["vw"] - 20, str(r))
    await cdp.js("__rd.UI.hideStatus(); true")

    # 7a. the sign-in page: icon, no empty gap for the message, a "Connecting…" state
    async with aiohttp.ClientSession() as s:
        page = await (await s.get(BASE + "/login")).text()
    check("polish: sign-in page has its icon, hides the empty message and shows Connecting… while signing in",
          'class="icon"' in page and ".msg:empty{display:none}" in page and "Connecting" in page and "prefers-reduced-motion" in page)

    # 7. the disconnected screen is ours: no noVNC logo, an explanation, a Connect button in the theme
    await cdp.js("__rd.UI.disconnect(); true")
    shown = await wait_for("document.getElementById('noVNC_connect_dlg').classList.contains('noVNC_open')")
    await settle(0.6)
    r = await cdp.js("""(() => { const d = document.getElementById('noVNC_connect_dlg');
      const probe = document.createElement('div'); probe.style.color = 'var(--rd-accent)'; document.body.append(probe);
      const accent = getComputedStyle(probe).color; probe.remove();
      return {logo: getComputedStyle(d.querySelector('.noVNC_logo')).display, title: (d.querySelector('h2') || {}).textContent,
              btn: getComputedStyle(document.getElementById('noVNC_connect_button')).backgroundColor, accent}; })()""")
    check("polish: the disconnected screen explains itself, without noVNC's logo",
          shown and r["logo"] == "none" and r["title"] == "Disconnected" and r["btn"] == r["accent"], str(r))
    await cdp.js("document.getElementById('noVNC_connect_button').click(); true")
    check("polish: Connect on that screen connects again", await wait_for("__rd.connected()"))
    await settle(0.8)


async def session_cookies(cdp):
    r = await cdp.call("Network.getCookies", urls=[BASE])
    return {c["name"]: c["value"] for c in r.get("cookies", [])}


async def main():
    async with aiohttp.ClientSession() as s:
        tabs = [t for t in await (await s.get(DEBUG + "/json")).json() if t["type"] == "page"]
        for extra in tabs[1:]:          # one page only: a second one would race for the fake clipboard
            await s.get(DEBUG + "/json/close/" + extra["id"])
        page = tabs[0]
        async with s.ws_connect(page["webSocketDebuggerUrl"], max_msg_size=0) as ws:
            cdp = CDP(ws)
            reader = asyncio.create_task(cdp.reader())
            await cdp.call("Runtime.enable")
            await cdp.call("Page.enable")
            await cdp.call("Network.enable")
            # Headless Chromium acknowledges a touch only after it draws a frame, and draws none while
            # nothing on the page moves. Until 12/8 noVNC's hidden spinner kept spinning forever, which
            # kept frames coming by accident; the client now stops it while hidden (no wasted work on a
            # phone), so the tests keep a frame loop of their own on every page they load.
            await cdp.call("Page.addScriptToEvaluateOnNewDocument",
                           source="(function tick() { requestAnimationFrame(tick); })();")
            # RD_ONLY=ios_keyboard_tests,tab_tests runs just those groups (after the phone login)
            only = [s for s in os.environ.get("RD_ONLY", "").split(",") if s]
            try:
                await phone_tests(cdp)
                for group in (extra_phone_tests, bugfix_phone_tests, view_tests, keyboard_bar_tests, ios_keyboard_tests,
                              arrow_pad_tests, tab_tests, mouse_tests, bugfix_mouse_tests, desktop_zoom_tests,
                              file_tests, audio_tests, cursor_tests, privacy_tests, background_pause_tests,
                              video_tests, quick_tests, polish_tests):
                    if not only or group.__name__ in only:
                        await cdp.call("Page.bringToFront")
                        await group(cdp)
            finally:
                reader.cancel()
    failed = [r for r in results if not r[1]]
    print(f"\n{len(results) - len(failed)}/{len(results)} passed" + (f", {len(skipped)} skipped" if skipped else ""))
    sys.exit(1 if failed else 0)


if __name__ == '__main__':
    asyncio.run(main())
