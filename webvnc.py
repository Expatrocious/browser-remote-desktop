#!/usr/bin/env python3
"""Browser remote desktop: noVNC behind a password login, bridged to wayvnc.

- Listens on 127.0.0.1:6080 only. Reach it from other devices through
  `tailscale serve` (your devices) or `tailscale funnel` (public HTTPS).
- Password: scrypt hash in ~/.config/remote-desktop/password.scrypt
  (change with `remote-desktop-password`).
- 5 wrong passwords lock logins for 15 minutes. Sessions last 12 hours.
- /websockify pipes the browser's WebSocket to wayvnc's private unix socket.
"""
import asyncio, base64, hashlib, hmac, html, json, os, re, secrets, shutil, time
from pathlib import Path
from aiohttp import web, WSMsgType

HOST, PORT = "127.0.0.1", int(os.environ.get("RD_PORT", "6080"))
NOVNC = Path(os.environ.get("RD_NOVNC") or next((str(d) for d in (Path(__file__).resolve().parent / "novnc",
    Path("/usr/local/share/novnc"), Path("/usr/share/novnc"), Path("/usr/share/webapps/novnc")) if (d / "core/rfb.js").exists()),
    "/usr/local/share/novnc"))
CONF = Path.home() / ".config/remote-desktop"
HASH_FILE = Path(os.environ.get("RD_HASH_FILE", str(CONF / "password.scrypt")))
RUNTIME = Path(os.environ.get("XDG_RUNTIME_DIR", f"/run/user/{os.getuid()}")) / "remote-desktop"
VNC_SOCK = Path(os.environ.get("RD_VNC_SOCK", str(RUNTIME / "vnc.sock")))
WAYVNC_CTL = Path(os.environ.get("RD_WAYVNC_CTL", str(RUNTIME / "wayvnc-ctl.sock")))
CLIENT = Path(__file__).resolve().parent / "client"
# helpers that talk to the desktop (the tests swap in fakes)
HYPRCTL = os.environ.get("RD_HYPRCTL", "hyprctl")
QS = os.environ.get("RD_QS", "qs")
BUSCTL = os.environ.get("RD_BUSCTL", "busctl")
SESSION_TTL = 12 * 3600
MAX_FAILS, LOCK_SECS = 5, 15 * 60
COOKIE = "rd_session"

sessions = {}          # token -> expiry
fails = {"count": 0, "locked_until": 0.0}


def check_password(pw: str) -> bool:
    try:
        rec = json.loads(HASH_FILE.read_text())
        salt = base64.b64decode(rec["salt"])
        want = base64.b64decode(rec["hash"])
        got = hashlib.scrypt(pw.encode(), salt=salt, n=rec["n"], r=rec["r"], p=rec["p"],
                             maxmem=256 * 1024 * 1024, dklen=len(want))
        return hmac.compare_digest(got, want)
    except (OSError, ValueError, KeyError):
        return False


def valid_session(request) -> bool:
    tok = request.cookies.get(COOKIE, "")
    exp = sessions.get(tok)
    if not exp:
        return False
    if exp < time.time():
        sessions.pop(tok, None)
        return False
    return True


def is_https(request) -> bool:
    return request.secure or request.headers.get("X-Forwarded-Proto", "") == "https"


LOGIN_PAGE = """<!doctype html><html lang="en"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1, viewport-fit=cover">
<title>Remote desktop</title>%PWA%
<style>%THEME%
:root{color-scheme:dark}
body{margin:0;min-height:100vh;display:grid;place-items:center;background:var(--rd-page);
font:15px/1.4 system-ui,sans-serif;color:var(--rd-text)}
form{width:min(320px,86vw);padding:28px;border-radius:16px;background:rgba(255,255,255,.05);
border:1px solid rgba(255,255,255,.12);display:grid;gap:14px}
h1{font-size:18px;margin:0 0 4px}
input{font:inherit;padding:11px 12px;border-radius:10px;border:1px solid rgba(255,255,255,.18);
background:rgba(0,0,0,.25);color:inherit}
button{font:inherit;padding:11px;border-radius:10px;border:0;background:var(--rd-accent);color:var(--rd-accent-ink);font-weight:600;cursor:pointer}
.msg{color:var(--rd-danger);font-size:13px;min-height:1em}
</style></head><body>
<form method="post" action="/login" autocomplete="on">
<h1>Remote desktop</h1>
<input type="password" name="password" placeholder="Password" autofocus required
 autocomplete="current-password" aria-label="Password">
<div class="msg">%MSG%</div>
<button type="submit">Connect</button>
</form></body></html>"""


def login_page(msg="", status=200):
    page = LOGIN_PAGE.replace("%PWA%", pwa_tags()).replace("%THEME%", theme_css()).replace("%MSG%", html.escape(msg))
    return web.Response(text=page, content_type="text/html", status=status)


# ---------------------------------------------------------------------------
# Colours follow the desktop's Omarchy theme, read on every request so a theme
# change shows on the next page load. Only #rrggbb values are taken, so nothing
# from the file can reach the page except colours.
THEME_COLORS = Path.home() / ".local/state/omarchy/current/theme/colors.toml"
THEME_DEFAULTS = {"background": "#142620", "darker_background": "#0a1713", "foreground": "#dfede5",
                  "accent": "#8bcbb1", "red": "#d88d91"}


def theme_colors():
    colors = dict(THEME_DEFAULTS)
    try:
        for line in THEME_COLORS.read_text(encoding="utf-8").splitlines():
            m = re.match(r'\s*([a-z_]+)\s*=\s*"(#[0-9a-fA-F]{6})"\s*$', line)
            if m:
                colors[m.group(1)] = m.group(2).lower()
    except OSError:
        pass
    return colors


def _rgb(value):
    return ", ".join(str(int(value[i:i + 2], 16)) for i in (1, 3, 5))


def theme_css():
    c = theme_colors()
    page = c.get("darker_background") or c["background"]
    return (":root{"
            f"--rd-page:{page};--rd-bg-rgb:{_rgb(c['background'])};--rd-bg-solid:{c['background']};"
            f"--rd-text:{c['foreground']};--rd-text-rgb:{_rgb(c['foreground'])};"
            f"--rd-accent:{c['accent']};--rd-accent-rgb:{_rgb(c['accent'])};"
            f"--rd-accent-ink:{page};--rd-danger:{c['red']}"
            "}")


@web.middleware
async def security_headers(request, handler):
    resp = await handler(request)
    resp.headers.setdefault("X-Frame-Options", "DENY")
    resp.headers.setdefault("X-Content-Type-Options", "nosniff")
    resp.headers.setdefault("Referrer-Policy", "no-referrer")
    resp.headers.setdefault("Cache-Control", "no-store")
    return resp


async def login_get(request):
    if valid_session(request):
        raise web.HTTPFound("/")
    return login_page()


async def login_post(request):
    now = time.time()
    if fails["locked_until"] > now:
        mins = int((fails["locked_until"] - now) // 60) + 1
        return login_page(f"Too many wrong passwords. Try again in {mins} min.", 429)
    data = await request.post()
    pw = str(data.get("password", ""))[:256]
    ok = await asyncio.get_running_loop().run_in_executor(None, check_password, pw)
    if not ok:
        fails["count"] += 1
        await asyncio.sleep(1)
        if fails["count"] >= MAX_FAILS:
            fails["count"] = 0
            fails["locked_until"] = time.time() + LOCK_SECS
            return login_page("Too many wrong passwords. Locked for 15 min.", 429)
        return login_page("Wrong password.", 401)
    fails["count"] = 0
    tok = secrets.token_urlsafe(32)
    sessions[tok] = time.time() + SESSION_TTL
    resp = web.HTTPFound("/")
    resp.set_cookie(COOKIE, tok, max_age=SESSION_TTL, httponly=True,
                    secure=is_https(request), samesite="Strict", path="/")
    raise resp


async def logout(request):
    sessions.pop(request.cookies.get(COOKIE, ""), None)
    resp = web.HTTPFound("/login")
    resp.del_cookie(COOKIE, path="/")
    raise resp


async def index(request):
    if not valid_session(request):
        raise web.HTTPFound("/login")
    raise web.HTTPFound("/vnc.html?autoconnect=1&reconnect=1&resize=scale&path=websockify")


# Injected into vnc.html: when the login expires (password change, 12 h limit,
# service restart) go back to the login page instead of "connecting" forever.
# Home-screen web app tags (full screen on iPhone when opened from the home screen).
PWA_TAGS = (
    '<link rel="manifest" href="/manifest.webmanifest">'
    '<link rel="apple-touch-icon" href="/apple-touch-icon.png">'
    '<meta name="apple-mobile-web-app-capable" content="yes">'
    '<meta name="mobile-web-app-capable" content="yes">'
    '<meta name="apple-mobile-web-app-title" content="Desktop">'
    '<meta name="apple-mobile-web-app-status-bar-style" content="black-translucent">'
)


def pwa_tags():
    return PWA_TAGS + f'<meta name="theme-color" content="{theme_colors()["background"]}">'
# The Chrome Remote Desktop style client (client/*.js, served under /rd/).
CLIENT_TAGS = ('<link rel="stylesheet" href="/rd/rd.css"><link rel="stylesheet" href="/rd/theme.css">'
               '<script type="module" src="/rd/main.js"></script>')

MANIFEST = {
    "name": "Remote Desktop", "short_name": "Desktop", "start_url": "/", "scope": "/",
    "display": "fullscreen", "display_override": ["fullscreen", "standalone"],
    "orientation": "any", "background_color": "#0b1411", "theme_color": "#14251f",
    "icons": [
        {"src": "/rd-icon-192.png", "sizes": "192x192", "type": "image/png"},
        {"src": "/rd-icon-512.png", "sizes": "512x512", "type": "image/png"},
        {"src": "/rd-icon-512.png", "sizes": "512x512", "type": "image/png", "purpose": "maskable"},
    ],
}
PUBLIC_ICONS = {"apple-touch-icon.png": "icon-180.png", "rd-icon-192.png": "icon-192.png", "rd-icon-512.png": "icon-512.png"}
CLIENT_TYPES = {".js": "application/javascript", ".css": "text/css", ".png": "image/png", ".svg": "image/svg+xml", ".json": "application/json"}


async def manifest(request):
    c = theme_colors()
    data = dict(MANIFEST, background_color=c.get("darker_background") or c["background"], theme_color=c["background"])
    return web.json_response(data, content_type="application/manifest+json",
                             headers={"Cache-Control": "public, max-age=3600"})


async def public_icon(request):
    name = PUBLIC_ICONS.get(request.match_info["name"])
    path = CLIENT / "icons" / name if name else None
    if not path or not path.is_file():
        raise web.HTTPNotFound()
    return web.FileResponse(path, headers={"Cache-Control": "public, max-age=86400"})


async def client_file(request):
    if not valid_session(request):
        raise web.HTTPForbidden()
    rel = request.match_info["path"]
    if rel == "theme.css":
        return web.Response(text=theme_css(), content_type="text/css")
    target = (CLIENT / rel).resolve()
    if CLIENT.resolve() not in target.parents or not target.is_file() or target.suffix not in CLIENT_TYPES:
        raise web.HTTPNotFound()
    return web.Response(body=target.read_bytes(), content_type=CLIENT_TYPES[target.suffix])


async def novnc_package(request):
    # noVNC's UI reads its version from package.json, which is not installed with the web files
    if not valid_session(request):
        raise web.HTTPForbidden()
    return web.json_response({"name": "@novnc/novnc", "version": "1.6.0"})


# ---------------------------------------------------------------------------
# Desktop sound: PipeWire captures what the speakers play (default sink monitor),
# sent as Opus packets (ffmpeg, 20 ms frames) or raw 48 kHz s16 stereo PCM.
AUDIO_CLIENTS = set()
PW_RECORD = ["pw-record", "--raw", "-P", "stream.capture.sink=true", "-P", "node.name=rd-audio-capture",
             "-P", "node.description=Remote desktop sound", "-P", "media.role=Music",
             "--format", "s16", "--rate", "48000", "--channels", "2", "--latency", "20ms", "-"]
FFMPEG_OPUS = ["ffmpeg", "-hide_banner", "-loglevel", "error", "-fflags", "nobuffer",
               "-f", "s16le", "-ar", "48000", "-ac", "2", "-i", "pipe:0",
               "-c:a", "libopus", "-b:a", "128k", "-application", "lowdelay", "-frame_duration", "20",
               "-f", "ogg", "-page_duration", "20000", "-flush_packets", "1", "pipe:1"]


async def ogg_packets(stream):
    """Yield the packets of an Ogg stream (page by page, lacing reassembled)."""
    partial = b""
    while True:
        head = await stream.readexactly(27)
        if head[:4] != b"OggS":
            raise ValueError("lost Ogg sync")
        nseg = head[26]
        table = await stream.readexactly(nseg)
        body = await stream.readexactly(sum(table))
        pos = 0
        for seg in table:
            partial += body[pos:pos + seg]
            pos += seg
            if seg < 255:
                yield partial
                partial = b""


def ws_origin_ok(request) -> bool:
    origin = request.headers.get("Origin", "")
    host = request.headers.get("X-Forwarded-Host") or request.host
    return not origin or origin.split("://", 1)[-1] == host


async def audio_ws(request):
    if not valid_session(request):
        raise web.HTTPForbidden()
    if not ws_origin_ok(request):
        raise web.HTTPForbidden(text="bad origin")
    if len(AUDIO_CLIENTS) >= 4:
        raise web.HTTPServiceUnavailable(text="too many listeners")
    codec = request.query.get("codec", "pcm")
    if codec not in ("opus", "pcm"):
        codec = "pcm"
    ws = web.WebSocketResponse(heartbeat=30, max_msg_size=4096)
    await ws.prepare(request)
    procs = []
    AUDIO_CLIENTS.add(ws)
    try:
        if codec == "opus":
            rfd, wfd = os.pipe()
            try:
                pw = await asyncio.create_subprocess_exec(*PW_RECORD, stdout=wfd, stderr=asyncio.subprocess.DEVNULL)
                procs.append(pw)
                ff = await asyncio.create_subprocess_exec(*FFMPEG_OPUS, stdin=rfd, stdout=asyncio.subprocess.PIPE,
                                                          stderr=asyncio.subprocess.DEVNULL)
                procs.append(ff)
            finally:
                os.close(rfd); os.close(wfd)
        else:
            pw = await asyncio.create_subprocess_exec(*PW_RECORD, stdout=asyncio.subprocess.PIPE,
                                                      stderr=asyncio.subprocess.DEVNULL)
            procs.append(pw)
        await ws.send_str(json.dumps({"codec": codec, "sampleRate": 48000, "channels": 2, "frameMs": 20}))

        async def pump():
            try:
                if codec == "opus":
                    n = 0
                    async for pkt in ogg_packets(procs[-1].stdout):
                        n += 1
                        if n <= 2:            # OpusHead, OpusTags
                            continue
                        await ws.send_bytes(pkt)
                else:
                    while True:
                        await ws.send_bytes(await procs[0].stdout.readexactly(3840))   # 20 ms
            except (asyncio.IncompleteReadError, ConnectionError, ValueError, RuntimeError):
                pass
            finally:
                if not ws.closed:
                    await ws.close(message=b"audio ended")

        task = asyncio.create_task(pump())
        async for _ in ws:            # client messages are ignored; loop ends on close
            pass
        task.cancel()
    except OSError:
        if not ws.closed:
            await ws.close(message=b"audio capture failed")
    finally:
        AUDIO_CLIENTS.discard(ws)
        for p in procs:
            if p.returncode is None:
                try:
                    p.kill()
                except ProcessLookupError:
                    pass
        for p in procs:
            try:
                await asyncio.wait_for(p.wait(), 2)
            except asyncio.TimeoutError:
                pass
    return ws


# ---------------------------------------------------------------------------
# Files: browse the home folder (no hidden files), upload into it, download from it.
HOME = Path.home().resolve()
MAX_UPLOAD = 4 * 1024 ** 3        # per request


def safe_path(rel: str, must_exist=True) -> Path:
    rel = (rel or "").strip().lstrip("/")
    parts = [p for p in rel.split("/") if p not in ("", ".")]
    if any(p == ".." or p.startswith(".") for p in parts):
        raise web.HTTPForbidden(text="hidden or parent paths are not allowed")
    target = HOME.joinpath(*parts).resolve()
    if target != HOME and HOME not in target.parents:
        raise web.HTTPForbidden(text="outside the home folder")
    if must_exist and not target.exists():
        raise web.HTTPNotFound()
    return target


def rel_of(path: Path) -> str:
    return "" if path == HOME else str(path.relative_to(HOME))


def require_write_request(request):
    if not valid_session(request):
        raise web.HTTPForbidden()
    if request.headers.get("X-RD-Request") != "1" or not same_origin(request):
        raise web.HTTPForbidden(text="bad request origin")


async def files_list(request):
    if not valid_session(request):
        raise web.HTTPForbidden()
    d = safe_path(request.query.get("dir", "Downloads"))
    if not d.is_dir():
        raise web.HTTPBadRequest(text="not a folder")
    entries = []
    try:
        for e in d.iterdir():
            if e.name.startswith("."):
                continue
            try:
                st = e.stat()
                real = e.resolve()
            except OSError:
                continue
            if real != HOME and HOME not in real.parents:
                continue                  # symlink pointing outside home
            entries.append({"name": e.name, "dir": e.is_dir(), "size": st.st_size if e.is_file() else None,
                            "mtime": int(st.st_mtime)})
    except PermissionError:
        raise web.HTTPForbidden(text="no access")
    entries.sort(key=lambda x: (not x["dir"], -x["mtime"] if not x["dir"] else 0, x["name"].lower()))
    return web.json_response({"dir": rel_of(d), "parent": None if d == HOME else rel_of(d.parent),
                              "entries": entries[:500], "truncated": len(entries) > 500})


def content_disposition(name: str, inline=False) -> str:
    from urllib.parse import quote
    fallback = "".join(c if 32 <= ord(c) < 127 and c not in '"\\' else "_" for c in name) or "download"
    return f'{"inline" if inline else "attachment"}; filename="{fallback}"; filename*=UTF-8\'\'{quote(name, safe="")}'


async def files_download(request):
    if not valid_session(request):
        raise web.HTTPForbidden()
    f = safe_path(request.query.get("path", ""))
    if not f.is_file():
        raise web.HTTPBadRequest(text="not a file")
    inline = request.query.get("inline") == "1"
    return web.FileResponse(f, headers={"Content-Disposition": content_disposition(f.name, inline),
                                        "Cache-Control": "no-store"})


def clean_filename(name: str) -> str:
    name = name.replace("\\", "/").split("/")[-1]
    name = "".join(c for c in name if ord(c) >= 32 and c not in '<>:"|?*').strip().lstrip(".")
    return (name or "upload")[:200]


def unique_path(folder: Path, name: str) -> Path:
    target = folder / name
    stem, dot, ext = name.rpartition(".")
    if not dot:
        stem, ext = name, ""
    i = 1
    while target.exists():
        target = folder / (f"{stem} ({i}).{ext}" if ext else f"{stem} ({i})")
        i += 1
    return target


async def files_upload(request):
    require_write_request(request)
    folder = safe_path(request.query.get("dir", "Downloads"), must_exist=False)
    folder.mkdir(parents=True, exist_ok=True)
    if not folder.is_dir():
        raise web.HTTPBadRequest(text="not a folder")
    reader = await request.multipart()
    saved, total = [], 0
    while True:
        part = await reader.next()
        if part is None:
            break
        if part.name != "file" or not part.filename:
            continue
        target = unique_path(folder, clean_filename(part.filename))
        tmp = target.with_name("." + target.name + ".part")
        try:
            with open(tmp, "wb") as out:
                while True:
                    chunk = await part.read_chunk(1 << 20)
                    if not chunk:
                        break
                    total += len(chunk)
                    if total > MAX_UPLOAD:
                        raise web.HTTPRequestEntityTooLarge(max_size=MAX_UPLOAD, actual_size=total)
                    out.write(chunk)
            target = unique_path(folder, target.name)    # in case something appeared meanwhile
            os.replace(tmp, target)
        finally:
            if tmp.exists():
                tmp.unlink()
        saved.append(target.name)
    if saved:
        names = ", ".join(saved[:3]) + (f" and {len(saved) - 3} more" if len(saved) > 3 else "")
        try:
            await asyncio.create_subprocess_exec("notify-send", "-a", "Remote desktop", "File received",
                                                 f"{names} in {rel_of(folder) or 'Home'}",
                                                 stdout=asyncio.subprocess.DEVNULL, stderr=asyncio.subprocess.DEVNULL)
        except OSError:
            pass
    return web.json_response({"saved": saved, "dir": rel_of(folder)})


async def wayvncctl(*args):
    proc = await asyncio.create_subprocess_exec(
        "wayvncctl", "-S", str(WAYVNC_CTL), "-j", *args,
        stdout=asyncio.subprocess.PIPE, stderr=asyncio.subprocess.DEVNULL)
    out, _ = await asyncio.wait_for(proc.communicate(), 5)
    if proc.returncode != 0:
        raise OSError(f"wayvncctl {args[0]} failed")
    return json.loads(out or b"null")


def same_origin(request) -> bool:
    origin = request.headers.get("Origin", "")
    host = request.headers.get("X-Forwarded-Host") or request.host
    return bool(origin) and origin.split("://", 1)[-1] == host


async def displays_get(request):
    if not valid_session(request):
        raise web.HTTPForbidden()
    try:
        outs = await wayvncctl("output-list")
    except (OSError, ValueError, asyncio.TimeoutError):
        return web.json_response({"outputs": []}, status=503)
    outputs, current = [], None
    # Privacy screen on (2026-12-03): the real monitors only show the office cover, so offer the
    # private copy of each one (PRIVACY-<monitor>) instead, labelled with the monitor's own name.
    private = privacy_state()["on"]
    real = {str(o.get("name", "")): str(o.get("description", "")) for o in outs or []}
    for o in outs or []:
        name = str(o.get("name", ""))[:64]
        if private != name.startswith("PRIVACY-"):
            continue
        label = name[len("PRIVACY-"):] if private else name
        desc = (f"Private copy of {real.get(label, label)}" if private else str(o.get("description", "")))[:160]
        outputs.append({"name": name, "label": label, "description": desc,
                        "width": int(o.get("width", 0) or 0), "height": int(o.get("height", 0) or 0)})
        if o.get("captured"):
            current = name
    if private:   # left to right, as the monitors stand on the desk
        try:
            xs = {m.get("name"): (m.get("x", 0), m.get("y", 0)) for m in await hypr("monitors")}
            outputs.sort(key=lambda o: xs.get(o["label"], (1 << 30, 0)))
        except HELPER_ERRORS:
            pass
    return web.json_response({"current": current, "outputs": outputs, "privacy": private})


async def displays_set(request):
    if not valid_session(request):
        raise web.HTTPForbidden()
    if request.headers.get("X-RD-Request") != "1" or not same_origin(request):
        raise web.HTTPForbidden(text="bad request origin")
    try:
        name = str((await request.json()).get("name", ""))
        outs = await wayvncctl("output-list")
        names = {str(o.get("name")) for o in outs or []}
        if privacy_state()["on"] and not name.startswith("PRIVACY-"):
            name = "PRIVACY-" + name    # a real monitor shows only the office cover: use its copy
        if name not in names:
            raise web.HTTPBadRequest(text="unknown output")
        await wayvncctl("output-set", name)
    except (OSError, ValueError, asyncio.TimeoutError):
        return web.json_response({"ok": False}, status=503)
    return web.json_response({"ok": True})


# ===== Privacy screen (added 2026-12-03) =====
# ~/.local/bin/privacy-mode hides the desktop from the office (the monitors show a screensaver,
# the keyboard and mouse there stop working) while this remote desktop keeps showing everything.
PRIVACY = os.environ.get("RD_PRIVACY", str(Path.home() / ".local/bin/privacy-mode"))
PRIVACY_STATE = Path(os.environ.get("XDG_RUNTIME_DIR", f"/run/user/{os.getuid()}")) / "privacy-mode/state.json"
PRIVACY_CONFIG = Path.home() / ".config/screensaver/config.json"
PRIVACY_ACTIONS = {
    "on": ("on",),
    "off": ("off", "--lock"),          # locks first: the office screens come back to a lock screen
    "off-unlocked": ("off",),          # for when you are at the computer
    "keep-on": ("keep", "on"),
    "keep-off": ("keep", "off"),
}


def privacy_state():
    try:
        st = json.loads(PRIVACY_STATE.read_text())
    except (OSError, ValueError):
        st = {}
    try:
        keep_pref = bool((json.loads(PRIVACY_CONFIG.read_text()).get("privacy") or {}).get("keep"))
    except (OSError, ValueError, AttributeError):
        keep_pref = False
    on = bool(st.get("on"))
    return {"available": os.access(PRIVACY, os.X_OK), "on": on, "keep": bool(st.get("keep")) if on else keep_pref}


async def privacy_get(request):
    if not valid_session(request):
        raise web.HTTPForbidden()
    return web.json_response(privacy_state())


async def privacy_post(request):
    if not valid_session(request):
        raise web.HTTPForbidden()
    if request.headers.get("X-RD-Request") != "1" or not same_origin(request):
        raise web.HTTPForbidden(text="bad request origin")
    try:
        action = str((await request.json()).get("action", ""))
    except ValueError:
        raise web.HTTPBadRequest(text="bad body")
    args = PRIVACY_ACTIONS.get(action)
    if not args:
        raise web.HTTPBadRequest(text="unknown action")
    try:
        code, out = await run(PRIVACY, *args, env=await session_env(), timeout=45)
    except (OSError, asyncio.TimeoutError):
        return web.json_response({"ok": False, **privacy_state()}, status=503)
    return web.json_response({"ok": code == 0, "code": code, **privacy_state()})


async def run(*args, env=None, capture=True, timeout=3):
    """Run a helper program: (exit code, output). Raises OSError or asyncio.TimeoutError."""
    proc = await asyncio.create_subprocess_exec(
        *args, env=env, stdin=asyncio.subprocess.DEVNULL,
        stdout=asyncio.subprocess.PIPE if capture else asyncio.subprocess.DEVNULL, stderr=asyncio.subprocess.DEVNULL)
    try:
        out, _ = await asyncio.wait_for(proc.communicate(), timeout)
    except asyncio.TimeoutError:
        proc.kill()
        await proc.wait()
        raise
    return proc.returncode, out or b""


# The bridge starts at boot, before the desktop session exists, so its own environment has no
# WAYLAND_DISPLAY or HYPRLAND_INSTANCE_SIGNATURE (12/1: hyprctl answered "HYPRLAND_INSTANCE_SIGNATURE
# not set!", so /cursor never worked). The session puts them in the systemd user manager when it
# starts; helpers get them from there, fresh after a re-login.
SESSION_KEYS = ("WAYLAND_DISPLAY", "HYPRLAND_INSTANCE_SIGNATURE", "DISPLAY", "QT_QPA_PLATFORM",
                "XDG_CURRENT_DESKTOP", "XDG_SESSION_TYPE", "XCURSOR_THEME", "XCURSOR_SIZE")
_session_env = {"at": 0.0, "env": None}


async def session_env():
    now = time.monotonic()
    if _session_env["env"] is None or now - _session_env["at"] > 10:
        env = dict(os.environ)
        try:
            code, out = await run(BUSCTL, "--user", "--json=short", "get-property", "org.freedesktop.systemd1",
                                  "/org/freedesktop/systemd1", "org.freedesktop.systemd1.Manager", "Environment")
            for kv in (json.loads(out).get("data") or []) if code == 0 else []:
                k, _, v = str(kv).partition("=")
                if k in SESSION_KEYS:
                    env[k] = v
        except (OSError, ValueError, AttributeError, asyncio.TimeoutError):
            pass
        _session_env.update(at=now, env=env)
    return _session_env["env"]


async def hypr(what):
    """hyprctl's JSON answer (ValueError when it has none, e.g. no Hyprland session)."""
    _, out = await run(HYPRCTL, "-j", what, env=await session_env())
    return json.loads(out)


async def shared_monitor():
    """hyprctl's record of the monitor wayvnc shares: the captured output, else the first one."""
    mons = await hypr("monitors")
    name = None
    try:
        name = next((o.get("name") for o in await wayvncctl("output-list") or [] if o.get("captured")), None)
    except (OSError, ValueError, AttributeError, asyncio.TimeoutError):
        pass
    return next((m for m in mons if m.get("name") == name), None) or min(mons, key=lambda m: m["id"])


HELPER_ERRORS = (OSError, ValueError, KeyError, TypeError, AttributeError, IndexError, asyncio.TimeoutError)


async def cursor_pos(request):
    """Where the pointer is on the shared screen, in its pixels, so trackpad mode starts there."""
    if not valid_session(request):
        raise web.HTTPForbidden()
    try:
        pos = await hypr("cursorpos")
        m = await shared_monitor()
        s = float(m["scale"])
        return web.json_response({"x": round((pos["x"] - m["x"]) * s), "y": round((pos["y"] - m["y"]) * s)})
    except HELPER_ERRORS:
        return web.json_response({}, status=503)


async def active_window(request):
    """The focused window's place on the shared screen, in its pixels (the phone frames the window
    picked in "show all windows"). Empty when no window there has the focus."""
    if not valid_session(request):
        raise web.HTTPForbidden()
    try:
        w = await hypr("activewindow")
        m = await shared_monitor()
        if not isinstance(w, dict) or not w.get("address") or w.get("monitor") != m.get("id"):
            return web.json_response({})
        s = float(m["scale"])
        (ax, ay), (ww, wh) = w["at"], w["size"]
        return web.json_response({"address": str(w["address"])[:40], "x": round((ax - m["x"]) * s),
                                  "y": round((ay - m["y"]) * s), "w": round(ww * s), "h": round(wh * s)})
    except HELPER_ERRORS:
        return web.json_response({}, status=503)


# ---- show all windows (12/1): the desktop's Mission Control style overview, opened from the phone ----
def overview_qml():
    """The desktop's own overview (the one its shortcut opens) if it has one, else the bundled copy."""
    env = os.environ.get("RD_OVERVIEW_QML")
    for p in [Path(env)] if env else [Path.home() / ".config/show-all-windows/shell.qml",
                                      Path(__file__).resolve().parent / "overview/shell.qml"]:
        if p.is_file():
            return p
    return None


async def overview_is_open(qml):
    _, out = await run(QS, "list", "--json", "-p", str(qml), env=await session_env())
    try:
        found = json.loads(out)
    except ValueError:
        return False                       # 'No running instances for "..."'
    return isinstance(found, list) and len(found) > 0


overview_lock = asyncio.Lock()


async def overview_get(request):
    if not valid_session(request):
        raise web.HTTPForbidden()
    qml = overview_qml()
    if not qml or not shutil.which(QS):
        return web.json_response({"available": False, "open": False})
    try:
        return web.json_response({"available": True, "open": await overview_is_open(qml)})
    except (OSError, asyncio.TimeoutError):
        return web.json_response({"available": False, "open": False})


async def overview_post(request):
    """{"action": "open"} answers once it is up; picking a window (or tapping the backdrop) closes it."""
    require_write_request(request)
    try:
        action = (await request.json()).get("action")
    except (ValueError, AttributeError):
        raise web.HTTPBadRequest(text="bad request body")
    if action not in ("open", "close"):
        raise web.HTTPBadRequest(text="unknown action")
    qml = overview_qml()
    if not qml or not shutil.which(QS):
        return web.json_response({"ok": False, "open": False}, status=503)
    async with overview_lock:
        try:
            env = await session_env()
            if action == "close":
                await run(QS, "kill", "-p", str(qml), env=env)
            elif not await overview_is_open(qml):
                # the same command line as the desktop's own shortcut, so either one closes it;
                # SHOW_ALL_WINDOWS_TOUCH asks for tiles as big as the screen allows (finger-sized)
                await run("setsid", "-f", QS, "-p", str(qml), env={**env, "SHOW_ALL_WINDOWS_TOUCH": "1"}, capture=False)
            for _ in range(30):                         # Quickshell takes a moment to start or quit
                if await overview_is_open(qml) == (action == "open"):
                    break
                await asyncio.sleep(0.1)
            return web.json_response({"ok": True, "open": await overview_is_open(qml)})
        except (OSError, asyncio.TimeoutError):
            return web.json_response({"ok": False, "open": False}, status=503)


async def session_check(request):
    return web.Response(status=204 if valid_session(request) else 401)


async def static(request):
    if not valid_session(request):
        raise web.HTTPFound("/login")
    rel = request.match_info["path"]
    target = (NOVNC / rel).resolve()
    if NOVNC.resolve() not in target.parents or not target.is_file():
        raise web.HTTPNotFound()
    if rel == "vnc.html":
        page = target.read_text()
        page = page.replace('content="width=device-width, initial-scale=1.0, maximum-scale=1.0, user-scalable=no"',
                            'content="width=device-width, initial-scale=1.0, maximum-scale=1.0, user-scalable=no, viewport-fit=cover"', 1)
        page = page.replace("</head>", pwa_tags() + CLIENT_TAGS + "</head>", 1)
        return web.Response(text=page, content_type="text/html")
    return web.FileResponse(target)


async def connect_vnc():
    """Connect to wayvnc; if it is down (e.g. after a re-login), start it and wait for it."""
    try:
        return await asyncio.open_unix_connection(str(VNC_SOCK))
    except OSError:
        if "RD_VNC_SOCK" in os.environ:          # test instance: never touch the real service
            raise
    try:
        proc = await asyncio.create_subprocess_exec("systemctl", "--user", "start", "--no-block", "wayvnc.service",
                                                    stdout=asyncio.subprocess.DEVNULL, stderr=asyncio.subprocess.DEVNULL)
        await asyncio.wait_for(proc.wait(), 5)
    except (OSError, asyncio.TimeoutError):
        pass
    for _ in range(32):                          # up to 8 s
        await asyncio.sleep(0.25)
        try:
            return await asyncio.open_unix_connection(str(VNC_SOCK))
        except OSError:
            continue
    raise OSError("wayvnc did not come up")


async def websockify(request):
    if not valid_session(request):
        raise web.HTTPForbidden()
    origin = request.headers.get("Origin", "")
    host = request.headers.get("X-Forwarded-Host") or request.host
    if origin and origin.split("://", 1)[-1] != host:
        raise web.HTTPForbidden(text="bad origin")
    ws = web.WebSocketResponse(protocols=("binary",), max_msg_size=0, heartbeat=30)
    await ws.prepare(request)
    try:
        reader, writer = await connect_vnc()
    except OSError:
        await ws.close(message=b"VNC server not running")
        return ws

    async def vnc_to_ws():
        try:
            while True:
                chunk = await reader.read(65536)
                if not chunk:
                    break
                await ws.send_bytes(chunk)
        except (ConnectionError, asyncio.CancelledError):
            pass
        finally:
            await ws.close()

    pump = asyncio.create_task(vnc_to_ws())
    try:
        async for msg in ws:
            if msg.type == WSMsgType.BINARY:
                writer.write(msg.data)
                await writer.drain()
            elif msg.type == WSMsgType.TEXT:
                writer.write(msg.data.encode())
                await writer.drain()
            elif msg.type in (WSMsgType.ERROR, WSMsgType.CLOSE):
                break
    except ConnectionError:
        pass
    finally:
        pump.cancel()
        writer.close()
    return ws


async def sweep():
    while True:
        await asyncio.sleep(600)
        now = time.time()
        for t in [t for t, e in sessions.items() if e < now]:
            sessions.pop(t, None)


async def on_start(app):
    app["sweeper"] = asyncio.create_task(sweep())


def main():
    if not HASH_FILE.exists():
        raise SystemExit(f"No password set: run remote-desktop-password ({HASH_FILE} missing)")
    app = web.Application(middlewares=[security_headers], client_max_size=4096)
    app.on_startup.append(on_start)
    app.add_routes([
        web.get("/", index),
        web.get("/login", login_get),
        web.post("/login", login_post),
        web.post("/logout", logout),
        web.get("/websockify", websockify),
        web.get("/session", session_check),
        web.get("/cursor", cursor_pos),
        web.get("/manifest.webmanifest", manifest),
        web.get("/package.json", novnc_package),
        web.get("/{name:apple-touch-icon\\.png|rd-icon-192\\.png|rd-icon-512\\.png}", public_icon),
        web.get("/rd/{path:.+}", client_file),
        web.get("/api/displays", displays_get),
        web.get("/api/window", active_window),
        web.get("/api/overview", overview_get),
        web.post("/api/overview", overview_post),
        web.get("/api/audio", audio_ws),
        web.get("/api/files", files_list),
        web.get("/api/download", files_download),
        web.post("/api/upload", files_upload),
        web.post("/api/displays", displays_set),
        web.get("/api/privacy", privacy_get),
        web.post("/api/privacy", privacy_post),
        web.get("/{path:.+}", static),
    ])
    web.run_app(app, host=HOST, port=PORT, access_log=None, print=None)


if __name__ == "__main__":
    main()
