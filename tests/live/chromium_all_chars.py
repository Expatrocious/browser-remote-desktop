#!/usr/bin/env python3
"""End-to-end check of the extended remote-desktop keymap on the real desktop:
a second wayvnc (test socket, new keymap) types into a throwaway Ghostty window on a
hidden special workspace; that window runs `cat > OUT`. Keys are only sent while that
window has focus (checked before every chunk). No Return: the text is flushed with
Ctrl+D twice, so nothing could be submitted anywhere else."""
import json, os, socket, struct, subprocess, sys, time
from pathlib import Path

SP = Path(__file__).resolve().parent
OUT = SP / "e2e-chromium-out.txt"
PROFILE = SP / "chromium-test-profile"
PORT = 9444
T = Path(os.environ["XDG_RUNTIME_DIR"]) / "rd-keytest"
KEYMAP = Path.home() / ".local/share/remote-desktop/keymap"
CLASS = None   # set once the window shows up (Chromium names app windows itself)
TEXT = " !\"#$%&'()*+,-./0123456789:;<=>?@ABCDEFGHIJKLMNOPQRSTUVWXYZ[\\]^_`abcdefghijklmnopqrstuvwxyz{|}~€£¥•¢₩₽₹…–—°§¿¡«»‰‹›≠≈±éÉèÈêÊëËáÁàÀâÂäÄãÃåÅæÆçÇíÍìÌîÎïÏñÑóÓòÒôÔöÖõÕøØœŒßúÚùÙûÛüÜÿŸāĀćĆčČēĒėĖęĘīĪįĮłŁńŃōŌśŚšŠūŪźŹżŻžŽАБВГДЕЖЗИЙКЛМНОПРСТУФХЦЧШЩЪЫЬЭЮЯабвгдежзийклмнопрстуфхцчшщъыьэюяЁё№©®™×÷·¶†‡≤≥∞√−πµ½¼¾¹²³ªºЄєІіЇїҐґЎў₺₪₫₦₱₴₸₿₡₲₵₭₮₼₾₣₤₧฿¤←↑→↓✓✗ ¨¬¯´¸ÐÝÞðýþ‼⁄‒―∑∆∂∫∈∅∩∪≡∀∃Ω℃℉⅓⅔⅛⅜⅝⅞⁰⁴⁵⁶⁷⁸⁹ĂăĄąĈĉĊċĎďĐđĔĕĚěĜĝĞğĠġĢģĤĥĦħĨĩĬĭİıĴĵĶķĹĺĻļĽľŅņŇňŊŋŎŏŐőŔŕŖŗŘřŜŝŞşŢţŤťŦŧŨũŬŭŮůŰűŲųŴŵŶŷ↔↕⇐⇒⇔★☆◦‣●○■□♪♫♠♣♥♦¦"   # all printable ASCII + every extra character

sys.path.insert(0, str(KEYMAP))
import importlib.util
spec = importlib.util.spec_from_file_location("mk", KEYMAP / "make-keymap.py")
mk = importlib.util.module_from_spec(spec); spec.loader.exec_module(mk)

def cdp_eval(ws_url, expr):
    """Tiny DevTools client (one Runtime.evaluate) over a raw websocket."""
    import base64, urllib.parse
    u = urllib.parse.urlparse(ws_url)
    c = socket.create_connection((u.hostname, u.port), timeout=5)
    key = base64.b64encode(os.urandom(16)).decode()
    c.sendall((f"GET {u.path} HTTP/1.1\r\nHost: {u.hostname}:{u.port}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n"
               f"Sec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n").encode())
    hdr = b""
    while b"\r\n\r\n" not in hdr:
        hdr += c.recv(1)
    msg = json.dumps({"id": 1, "method": "Runtime.evaluate", "params": {"expression": expr, "returnByValue": True}}).encode()
    mask = os.urandom(4)
    head = bytes([0x81]) + (bytes([0x80 | len(msg)]) if len(msg) < 126 else bytes([0x80 | 126]) + struct.pack(">H", len(msg)))
    c.sendall(head + mask + bytes(b ^ mask[i % 4] for i, b in enumerate(msg)))
    def frame():
        b0, b1 = c.recv(1)[0], c.recv(1)[0]
        n = b1 & 0x7f
        if n == 126: n = struct.unpack(">H", c.recv(2))[0]
        elif n == 127: n = struct.unpack(">Q", c.recv(8))[0]
        data = b""
        while len(data) < n:
            data += c.recv(n - len(data))
        return data
    while True:
        d = json.loads(frame())
        if d.get("id") == 1:
            c.close()
            r = d.get("result", {}).get("result", {})
            if "value" not in r:
                print("evaluate returned:", d)
            return r.get("value")

def hypr(*args):
    return subprocess.run(["hyprctl", *args], capture_output=True, text=True).stdout

def active():
    try:
        return json.loads(hypr("activewindow", "-j") or "{}")
    except json.JSONDecodeError:
        return {}

def mine(c):
    return c.get("pid") == term_pid[0] or "rd-keytest" in (c.get("title") or "")

term_pid = [None]

def main():
    global CLASS
    prev = active().get("address")
    prev_ws = str(json.loads(hypr("activeworkspace", "-j") or "{}").get("id", ""))
    before = {c["address"] for c in json.loads(hypr("clients", "-j") or "[]")}
    if any(str(c.get("workspace", {}).get("id")) == "99" for c in json.loads(hypr("clients", "-j") or "[]")):
        print("ABORT: workspace 99 is not empty"); return 2
    hypr("dispatch", 'hl.dsp.focus({ workspace = "99" })')       # test windows open here, away from yours
    time.sleep(0.5)
    OUT.unlink(missing_ok=True)
    T.mkdir(mode=0o700, exist_ok=True)
    for f in ("vnc.sock", "ctl.sock"):
        (T / f).unlink(missing_ok=True)
    env = dict(os.environ, XKB_CONFIG_EXTRA_PATH=str(KEYMAP / "xkb"))
    wv = subprocess.Popen(["wayvnc", "-C", str(KEYMAP / "wayvnc.conf"), "--unix-socket", "-S", str(T / "ctl.sock"), str(T / "vnc.sock")],
                          env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    try:
        page = "data:text/html,<title>rd-keytest</title><textarea id=t autofocus style='width:96vw;height:90vh'></textarea>"
        term = subprocess.Popen(["chromium", f"--user-data-dir={PROFILE}", "--ozone-platform=wayland", f"--remote-debugging-port={PORT}",
                                 "--no-first-run", "--no-default-browser-check", f"--app={page}"],
                                stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True)
        term_pid[0] = term.pid
        # Chromium may open extra windows for a fresh profile; wait until no new window shows up
        # for 2 s, then use the one whose title is the test page
        stable, last = 0, None
        for _ in range(60):
            time.sleep(0.25)
            new = sorted(c["address"] for c in json.loads(hypr("clients", "-j") or "[]") if c["address"] not in before)
            stable = stable + 1 if new == last and new else 0
            last = new
            if stable >= 8:
                break
        wins = [c for c in json.loads(hypr("clients", "-j") or "[]") if c["address"] not in before]
        print("test browser windows:", [(c["class"][:24], (c.get("title") or "")[:24]) for c in wins])
        page_w = [c for c in wins if "rd-keytest" in (c.get("title") or "")]
        if not page_w:
            print("ABORT: test page window not found; nothing typed"); return 2
        CLASS = page_w[0]["address"]
        hypr("dispatch", f'hl.dsp.focus({{ window = "address:{CLASS}" }})')
        time.sleep(0.4)
        print("chromium test window:", CLASS, "pid", term.pid)
        present = False
        for i in range(80):
            time.sleep(0.25)
            if active().get("address") == CLASS:
                break
            present = any(c.get("address") == CLASS for c in json.loads(hypr("clients", "-j") or "[]"))
            if present and i % 6 == 0:
                print("window there but not focused; focusing it:", hypr("dispatch", f'hl.dsp.focus({{ window = "address:{CLASS}" }})').strip())
        if active().get("address") != CLASS:
            print("ABORT: test window never got focus; nothing typed. focused:", active().get("class"),
                  "| window present:", present, "| ghostty running:", term.poll() is None)
            return 2
        for _ in range(40):
            if (T / "vnc.sock").exists():
                break
            time.sleep(0.1)
        s = socket.socket(socket.AF_UNIX); s.connect(str(T / "vnc.sock")); s.settimeout(5)
        def rx(n):
            b = b""
            while len(b) < n:
                c = s.recv(n - len(b))
                if not c: raise EOFError
                b += c
            return b
        rx(12); s.sendall(b"RFB 003.008\n")
        types = rx(rx(1)[0])
        if 1 not in types:
            print("ABORT: no None security type", list(types)); return 2
        s.sendall(b"\x01"); assert struct.unpack(">I", rx(4))[0] == 0
        s.sendall(b"\x01")
        rx(20); rx(struct.unpack(">I", rx(4))[0])
        time.sleep(0.6)                       # wayvnc sets up the client's virtual keyboard
        def key(ks, down):
            s.sendall(struct.pack(">BBxxI", 4, 1 if down else 0, ks))
        def tidy():
            """Close the test browser's other windows (its policy-installed extension opens a sign-in
            page late) and give the test page focus again. Never touches a window outside the test."""
            for c in json.loads(hypr("clients", "-j") or "[]"):
                if c["address"] not in before and c["address"] != CLASS:
                    hypr("dispatch", f'hl.dsp.window.close({{ window = "address:{c["address"]}" }})')
            if active().get("address") != CLASS:
                time.sleep(0.3)
                hypr("dispatch", f'hl.dsp.focus({{ window = "address:{CLASS}" }})')
                time.sleep(0.3)
        chunks = [TEXT[i:i + 6] for i in range(0, len(TEXT), 6)]
        for chunk in chunks:
            a = active().get("address")
            if a != CLASS:
                if a in before or a is None:
                    print("ABORT mid-way: focus on a window outside the test:", active().get("class"), a); return 2
                tidy()
                if active().get("address") != CLASS:
                    print("ABORT mid-way: could not get the test page back"); return 2
            for ch in chunk:
                if active().get("address") != CLASS:
                    print("ABORT: focus left the test page before", repr(ch)); return 2
                ks = mk.novnc_keysym(ch)
                key(ks, True); time.sleep(0.012); key(ks, False); time.sleep(0.02)
        if active().get("address") != CLASS:
            print("ABORT before Ctrl+D: focus moved"); return 2
        time.sleep(0.5)
        import urllib.request, base64
        tabs = json.load(urllib.request.urlopen(f"http://127.0.0.1:{PORT}/json"))
        pages = [t for t in tabs if t.get("type") == "page" and ("rd-keytest" in t.get("title", "") or t.get("url", "").startswith("data:"))]
        print("devtools targets:", [(t.get("type"), t.get("title", "")[:20], t.get("url", "")[:30]) for t in tabs])
        ws_url = pages[0]["webSocketDebuggerUrl"]
        got = cdp_eval(ws_url, "document.getElementById('t').value")
        OUT.write_text(got, encoding="utf-8")
        s.close()
        got = OUT.read_text(encoding="utf-8")
        print("sent:", TEXT)
        print("got: ", got)
        bad = [(a, b) for a, b in zip(TEXT, got or "") if a != b]
        print("MATCH" if got == TEXT else f"MISMATCH (first differences: {bad[:8]}, lengths {len(TEXT)} vs {len(got or '')})")
        return 0 if got == TEXT else 1
    finally:
        wv.terminate()
        try:
            out, _ = wv.communicate(timeout=3)
        except subprocess.TimeoutExpired:
            wv.kill(); out = ""
        errs = [l for l in (out or "").splitlines() if "ERROR" in l or "Failed" in l or "keyboard" in l.lower()]
        print("test wayvnc log lines of interest:", errs[:6] or "none")
        try:
            if term.poll() is None:
                term.terminate()
                term.wait(timeout=5)
        except Exception:
            pass
        import shutil
        shutil.rmtree(PROFILE, ignore_errors=True)
        time.sleep(0.5)
        if prev_ws:
            hypr("dispatch", f'hl.dsp.focus({{ workspace = "{prev_ws}" }})')
        if prev:
            time.sleep(0.3)
            hypr("dispatch", f'hl.dsp.focus({{ window = "address:{prev}" }})')
        for f in ("vnc.sock", "ctl.sock"):
            (T / f).unlink(missing_ok=True)

if __name__ == "__main__":
    sys.exit(main())
