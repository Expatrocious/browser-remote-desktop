#!/usr/bin/env python3
"""End-to-end check of the extended remote-desktop keymap on the real desktop:
a second wayvnc (test socket, new keymap) types into a throwaway Ghostty window on a
hidden special workspace; that window runs `cat > OUT`. Keys are only sent while that
window has focus (checked before every chunk). No Return: the text is flushed with
Ctrl+D twice, so nothing could be submitted anywhere else."""
import json, os, socket, struct, subprocess, sys, time
from pathlib import Path

SP = Path(__file__).resolve().parent
OUT = SP / "e2e-out.txt"
T = Path(os.environ["XDG_RUNTIME_DIR"]) / "rd-keytest"
KEYMAP = Path.home() / ".local/share/remote-desktop/keymap"
CLASS = "dev.rd.keytest"
TEXT = " !\"#$%&'()*+,-./0123456789:;<=>?@ABCDEFGHIJKLMNOPQRSTUVWXYZ[\\]^_`abcdefghijklmnopqrstuvwxyz{|}~€£¥•¢₩₽₹…–—°§¿¡«»‰‹›≠≈±éÉèÈêÊëËáÁàÀâÂäÄãÃåÅæÆçÇíÍìÌîÎïÏñÑóÓòÒôÔöÖõÕøØœŒßúÚùÙûÛüÜÿŸāĀćĆčČēĒėĖęĘīĪįĮłŁńŃōŌśŚšŠūŪźŹżŻžŽАБВГДЕЖЗИЙКЛМНОПРСТУФХЦЧШЩЪЫЬЭЮЯабвгдежзийклмнопрстуфхцчшщъыьэюяЁё№©®™×÷·¶†‡≤≥∞√−πµ½¼¾¹²³ªºЄєІіЇїҐґЎў₺₪₫₦₱₴₸₿₡₲₵₭₮₼₾₣₤₧฿¤←↑→↓✓✗ ¨¬¯´¸ÐÝÞðýþ‼⁄‒―∑∆∂∫∈∅∩∪≡∀∃Ω℃℉⅓⅔⅛⅜⅝⅞⁰⁴⁵⁶⁷⁸⁹ĂăĄąĈĉĊċĎďĐđĔĕĚěĜĝĞğĠġĢģĤĥĦħĨĩĬĭİıĴĵĶķĹĺĻļĽľŅņŇňŊŋŎŏŐőŔŕŖŗŘřŜŝŞşŢţŤťŦŧŨũŬŭŮůŰűŲųŴŵŶŷ↔↕⇐⇒⇔★☆◦‣●○■□♪♫♠♣♥♦¦"   # all printable ASCII + every extra character

sys.path.insert(0, str(KEYMAP))
import importlib.util
spec = importlib.util.spec_from_file_location("mk", KEYMAP / "make-keymap.py")
mk = importlib.util.module_from_spec(spec); spec.loader.exec_module(mk)

def hypr(*args):
    return subprocess.run(["hyprctl", *args], capture_output=True, text=True).stdout

def active():
    try:
        return json.loads(hypr("activewindow", "-j") or "{}")
    except json.JSONDecodeError:
        return {}

def main():
    prev = active().get("address")
    prev_ws = str(json.loads(hypr("activeworkspace", "-j") or "{}").get("id", ""))
    if any(str(c.get("workspace", {}).get("id")) == "99" for c in json.loads(hypr("clients", "-j") or "[]")):
        print("ABORT: workspace 99 is not empty"); return 2
    hypr("dispatch", 'hl.dsp.focus({ workspace = "99" })')       # the test window opens here, away from yours
    time.sleep(0.5)
    OUT.unlink(missing_ok=True)
    T.mkdir(mode=0o700, exist_ok=True)
    for f in ("vnc.sock", "ctl.sock"):
        (T / f).unlink(missing_ok=True)
    env = dict(os.environ, XKB_CONFIG_EXTRA_PATH=str(KEYMAP / "xkb"))
    wv = subprocess.Popen(["wayvnc", "-C", str(KEYMAP / "wayvnc.conf"), "--unix-socket", "-S", str(T / "ctl.sock"), str(T / "vnc.sock")],
                          env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    try:
        term = subprocess.Popen(["ghostty", "--gtk-single-instance=false", f"--class={CLASS}", "-e", "sh", "-c", f"cat > {OUT}"],
                                stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True)
        present = False
        for i in range(80):
            time.sleep(0.25)
            if active().get("class") == CLASS:
                break
            present = any(c.get("class") == CLASS for c in json.loads(hypr("clients", "-j") or "[]"))
            if present and i % 6 == 0:
                print("window there but not focused; focusing it:", hypr("dispatch", f'hl.dsp.focus({{ window = "class:{CLASS}" }})').strip())
        if active().get("class") != CLASS:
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
        chunks = [TEXT[i:i + 20] for i in range(0, len(TEXT), 20)]
        for chunk in chunks:
            if active().get("class") != CLASS:
                print("ABORT mid-way: focus moved to", active().get("class")); return 2
            for ch in chunk:
                if active().get("class") != CLASS:
                    print("ABORT: focus left the test window before", repr(ch)); return 2
                ks = mk.novnc_keysym(ch)
                key(ks, True); time.sleep(0.012); key(ks, False); time.sleep(0.02)
            key(0xffe3, True); key(0x64, True); time.sleep(0.02); key(0x64, False); key(0xffe3, False); time.sleep(0.1)   # flush this chunk
        if active().get("class") != CLASS:
            print("ABORT before Ctrl+D: focus moved"); return 2
        for _ in range(2):                    # Ctrl+D twice: flush the line, then end of input
            key(0xffe3, True); key(0x64, True); time.sleep(0.02); key(0x64, False); key(0xffe3, False); time.sleep(0.15)
        for _ in range(40):
            time.sleep(0.1)
            if not any(c.get("class") == CLASS for c in json.loads(hypr("clients", "-j") or "[]")):
                break
        s.close()
        got = OUT.read_text(encoding="utf-8") if OUT.exists() else None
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
        except NameError:
            pass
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
