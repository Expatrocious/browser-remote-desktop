#!/usr/bin/env python3
"""Types a short mixed string through the LIVE wayvnc (the remote desktop's own socket) into a
throwaway Ghostty on empty workspace 99, focus checked before every key, no Return. Reads it back."""
import importlib.util, json, os, socket, struct, subprocess, sys, time
from pathlib import Path

SP = Path(__file__).resolve().parent
OUT = SP / "prod-out.txt"
SOCK = Path(os.environ["XDG_RUNTIME_DIR"]) / "remote-desktop" / "vnc.sock"
KEYMAP = Path.home() / ".local/share/remote-desktop/keymap"
CLASS = "dev.rd.prodtest"
TEXT = "a€£¥•bрсжЖc$5(x)d★é—ё№e"

spec = importlib.util.spec_from_file_location("mk", KEYMAP / "make-keymap.py")
mk = importlib.util.module_from_spec(spec); spec.loader.exec_module(mk)

def hypr(*a):
    return subprocess.run(["hyprctl", *a], capture_output=True, text=True).stdout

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
    OUT.unlink(missing_ok=True)
    hypr("dispatch", 'hl.dsp.focus({ workspace = "99" })'); time.sleep(0.5)
    term = subprocess.Popen(["ghostty", "--gtk-single-instance=false", f"--class={CLASS}", "-e", "sh", "-c", f"cat > {OUT}"],
                            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True)
    s = None
    try:
        for i in range(80):
            time.sleep(0.25)
            if active().get("class") == CLASS:
                break
            if i % 6 == 0 and any(c.get("class") == CLASS for c in json.loads(hypr("clients", "-j") or "[]")):
                hypr("dispatch", f'hl.dsp.focus({{ window = "class:{CLASS}" }})')
        if active().get("class") != CLASS:
            print("ABORT: test window never got focus; nothing typed"); return 2
        s = socket.socket(socket.AF_UNIX); s.connect(str(SOCK)); s.settimeout(5)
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
            print("ABORT: no None security on the live socket", list(types)); return 2
        s.sendall(b"\x01"); assert struct.unpack(">I", rx(4))[0] == 0
        s.sendall(b"\x01"); rx(20); rx(struct.unpack(">I", rx(4))[0])
        time.sleep(0.6)
        kbs = json.loads(hypr("devices", "-j") or "{}").get("keyboards", [])
        print("live wayvnc keyboard:", [(k.get("name"), k.get("layout"), k.get("variant")) for k in kbs if "wayvnc" in (k.get("name") or "")])
        def key(ks, down):
            s.sendall(struct.pack(">BBxxI", 4, 1 if down else 0, ks))
        for ch in TEXT:
            if active().get("class") != CLASS:
                print("ABORT: focus left the test window before", repr(ch)); return 2
            ks = mk.novnc_keysym(ch)
            key(ks, True); time.sleep(0.012); key(ks, False); time.sleep(0.02)
        for _ in range(2):
            if active().get("class") != CLASS:
                print("ABORT before Ctrl+D"); return 2
            key(0xffe3, True); key(0x64, True); time.sleep(0.02); key(0x64, False); key(0xffe3, False); time.sleep(0.2)
        for _ in range(30):
            time.sleep(0.1)
            if term.poll() is not None:
                break
        got = OUT.read_text(encoding="utf-8") if OUT.exists() else ""
        print("sent:", TEXT); print("got: ", got); print("MATCH" if got == TEXT else "MISMATCH")
        return 0 if got == TEXT else 1
    finally:
        if s:
            s.close()
        if term.poll() is None:
            term.terminate()
        time.sleep(0.5)
        if prev_ws:
            hypr("dispatch", f'hl.dsp.focus({{ workspace = "{prev_ws}" }})')
        if prev:
            time.sleep(0.3); hypr("dispatch", f'hl.dsp.focus({{ window = "address:{prev}" }})')

if __name__ == "__main__":
    sys.exit(main())
