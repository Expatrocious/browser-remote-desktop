#!/usr/bin/env python3
"""Browser remote desktop: noVNC behind a password login, bridged to wayvnc.

- Listens on 127.0.0.1:6080 only. Reach it from other devices through
  `tailscale serve` (your devices) or `tailscale funnel` (public HTTPS).
- Password: scrypt hash in ~/.config/remote-desktop/password.scrypt
  (change with `remote-desktop-password`).
- 5 wrong passwords lock logins for 15 minutes. Sessions last 12 hours.
- /websockify pipes the browser's WebSocket to wayvnc's private unix socket.
"""
import asyncio, base64, gzip, hashlib, hmac, html, json, math, os, posixpath, re, secrets, shutil, struct, sys, time, zlib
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
login_lock = asyncio.Lock()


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
:root{color-scheme:dark;--out:cubic-bezier(.22,1,.36,1);--ease:cubic-bezier(.2,0,0,1)}
*{box-sizing:border-box}
body{margin:0;min-height:100vh;min-height:100dvh;display:grid;place-items:center;padding:24px;
background:radial-gradient(120% 70% at 50% 0%,rgba(var(--rd-accent-rgb),.12),transparent 62%),var(--rd-page);
font:15px/1.4 system-ui,-apple-system,"Segoe UI",Roboto,sans-serif;color:var(--rd-text)}
form{width:min(340px,100%);padding:30px 26px 26px;border-radius:22px;background:rgba(var(--rd-bg-rgb),.72);
border:1px solid rgba(var(--rd-text-rgb),.12);box-shadow:0 24px 60px rgba(0,0,0,.45);display:grid;gap:14px;
-webkit-backdrop-filter:blur(20px);backdrop-filter:blur(20px);animation:rise .5s var(--out) both}
form:has(.msg:not(:empty)){animation:rise .5s var(--out) both,shake .42s .12s}
.icon{width:56px;height:56px;margin:0 auto 2px;border-radius:16px;display:grid;place-items:center;color:var(--rd-accent-ink);
background:linear-gradient(180deg,rgba(255,255,255,.35),rgba(255,255,255,0) 60%),var(--rd-accent);
box-shadow:inset 0 1px 0 rgba(255,255,255,.5),0 8px 20px rgba(var(--rd-accent-rgb),.28)}
h1{font-size:20px;margin:0;text-align:center;letter-spacing:-.01em}
.sub{margin:-8px 0 4px;text-align:center;color:rgba(var(--rd-text-rgb),.62);font-size:13.5px}
input{font:inherit;font-size:16px;padding:12px 13px;border-radius:12px;border:1px solid rgba(var(--rd-text-rgb),.16);
background:rgba(0,0,0,.25);color:inherit;outline:none;transition:border-color .15s var(--ease),box-shadow .15s var(--ease)}
input::placeholder{color:rgba(var(--rd-text-rgb),.45)}
input:focus{border-color:var(--rd-accent);box-shadow:0 0 0 3px rgba(var(--rd-accent-rgb),.2)}
button{font:inherit;padding:12px;min-height:46px;border-radius:12px;border:0;background:var(--rd-accent);color:var(--rd-accent-ink);font-weight:650;cursor:pointer;
box-shadow:inset 0 1px 0 rgba(255,255,255,.22),0 4px 14px rgba(var(--rd-accent-rgb),.25);
transition:transform .12s var(--ease),filter .15s var(--ease),opacity .15s var(--ease);-webkit-tap-highlight-color:transparent}
button:active{transform:scale(.97);filter:brightness(.92)}
button:focus-visible{outline:2px solid var(--rd-accent);outline-offset:3px}
button:disabled{opacity:.75;cursor:default;transform:none}
button.busy::before{content:"";display:inline-block;width:14px;height:14px;margin:0 8px -2px 0;border-radius:50%;
border:2px solid rgba(0,0,0,.25);border-top-color:var(--rd-accent-ink);animation:spin .8s linear infinite}
@media (hover:hover) and (pointer:fine){button:hover{filter:brightness(1.08)}}
.msg{color:var(--rd-danger);font-size:13px;text-align:center;margin:-4px 0}
.msg:empty{display:none}
@keyframes rise{from{opacity:0;transform:translateY(12px) scale(.98)}}
@keyframes shake{20%{transform:translateX(-7px)}40%{transform:translateX(6px)}60%{transform:translateX(-4px)}80%{transform:translateX(2px)}}
@keyframes spin{to{transform:rotate(360deg)}}
@media (prefers-reduced-motion:reduce){*,*::before{animation-duration:1ms!important;animation-iteration-count:1!important;transition-duration:1ms!important}}
</style></head><body>
<form method="post" action="/login" autocomplete="on">
<div class="icon" aria-hidden="true"><svg viewBox="0 0 24 24" width="28" height="28" fill="none" stroke="currentColor" stroke-width="1.9"
 stroke-linecap="round" stroke-linejoin="round"><rect x="2.5" y="4" width="19" height="13" rx="2.5"/><path d="M8.5 21h7M12 17v4"/>
<path d="M10.2 7.6l4.6 2.9-2 .5 1.1 2-1 .5-1.1-2-1.5 1.3z" fill="currentColor" stroke-width="1"/></svg></div>
<h1>Remote desktop</h1>
<p class="sub">Enter your password to see your desktop</p>
<input type="password" name="password" placeholder="Password" autofocus required
 autocomplete="current-password" aria-label="Password">
<div class="msg" role="alert">%MSG%</div>
<button type="submit">Connect</button>
</form>
<script>
(() => {
  const f = document.querySelector('form'), b = f.querySelector('button');
  f.addEventListener('submit', () => { b.disabled = true; b.classList.add('busy'); b.textContent = 'Connecting\u2026'; });
  addEventListener('pageshow', () => { b.disabled = false; b.classList.remove('busy'); b.textContent = 'Connect'; });
})();
</script></body></html>"""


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
    async with login_lock:        # one at a time, or a hundred guesses sent at once would all be checked
        if fails["locked_until"] > time.time():
            return login_page("Too many wrong passwords. Locked for 15 min.", 429)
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


# ---------------------------------------------------------------------------
# Opening the page quickly from far away. The page is about 100 small files, and a file only asks for
# the next ones once it has arrived: 2.4 s over a line 120 ms away, every time. So vnc.html now names
# all modules up front (modulepreload), and every address carries the file's version (?v=), which lets
# the browser keep the file until it changes here. An import map makes the modules ask for each other
# by these addresses; a browser without import maps works as before.
_assets = {}             # path -> (version, body, gzipped body, modules it imports)
IMPORTS = re.compile(rb"""^\s*(?:import|export)\b[^'"`;()]*?['"](\.{1,2}/[^'"]+|/[^'"]+)['"]""", re.M)
IMMUTABLE = "private, max-age=31536000, immutable"


def asset(path: Path):
    st = path.stat()
    version = f"{st.st_mtime_ns:x}-{st.st_size:x}"
    have = _assets.get(path)
    if not have or have[0] != version:
        body = path.read_bytes()
        have = _assets[path] = (version, body, gzip.compress(body, 6),
                                [m.decode() for m in IMPORTS.findall(body)] if path.suffix == ".js" else [])
    return have


def asset_path(url: str):
    """The file behind an address of the page's own code (/rd/... is the client, the rest noVNC)."""
    base, rel = (CLIENT, url[4:]) if url.startswith("/rd/") else (NOVNC, url.lstrip("/"))
    target = (base / rel).resolve()
    return target if base.resolve() in target.parents and target.is_file() else None


def module_graph(roots):
    """Every module reachable from these addresses, as {address: address with version}."""
    found, todo = {}, list(roots)
    while todo:
        url = todo.pop()
        path = None if url in found else asset_path(url)
        if not path:
            continue
        version, _, _, imports = asset(path)
        found[url] = f"{url}?v={version}"
        todo += [posixpath.normpath(posixpath.join(posixpath.dirname(url), i)) for i in imports]
    return found


def asset_response(request, path: Path, content_type):
    version, body, packed, _ = asset(path)
    keep = request.query.get("v") == version
    headers = {"Cache-Control": IMMUTABLE if keep else "no-store", "Vary": "Accept-Encoding"}
    if "gzip" in request.headers.get("Accept-Encoding", "") and len(packed) < len(body):
        headers["Content-Encoding"], body = "gzip", packed
    return web.Response(body=body, content_type=content_type, headers=headers)


def quick_page(page: str) -> str:
    """vnc.html with versioned addresses, the list of modules, and the two settings files built in."""
    def versioned(m):
        path = asset_path("/" + m.group(2).lstrip("/"))
        return f'{m.group(1)}{m.group(2)}?v={asset(path)[0]}"' if path else m.group(0)
    page = re.sub(r'((?:href|src)=")(/?(?:app|rd|core|vendor)/[^"?]+\.(?:js|css))"', versioned, page)
    for name in ("defaults", "mandatory"):
        try:
            text = json.dumps(json.loads((NOVNC / f"{name}.json").read_text()))
        except (OSError, ValueError):
            continue
        page = page.replace(f"await fetch('./{name}.json')", f"new Response({json.dumps(text)})".replace("<", "\\u003c"), 1)
    graph = module_graph(("/app/ui.js", "/app/error-handler.js", "/core/util/logging.js", "/rd/main.js"))
    head = ('<script type="importmap">' + json.dumps({"imports": graph}) + "</script>"
            + "".join(f'<link rel="modulepreload" href="{u}">' for u in graph.values()))
    return re.sub(r"(<head[^>]*>)", lambda m: m.group(1) + head, page, count=1)


async def client_file(request):
    if not valid_session(request):
        raise web.HTTPForbidden()
    rel = request.match_info["path"]
    if rel == "theme.css":
        return web.Response(text=theme_css(), content_type="text/css")
    target = (CLIENT / rel).resolve()
    if CLIENT.resolve() not in target.parents or not target.is_file() or target.suffix not in CLIENT_TYPES:
        raise web.HTTPNotFound()
    return asset_response(request, target, CLIENT_TYPES[target.suffix])


async def novnc_package(request):
    # noVNC's UI reads its version from package.json, which is not installed with the web files
    if not valid_session(request):
        raise web.HTTPForbidden()
    return web.json_response({"name": "@novnc/novnc", "version": "1.6.0"})


# ---------------------------------------------------------------------------
# Desktop sound: PipeWire captures what the speakers play (default sink monitor),
# sent as Opus packets (ffmpeg, 20 ms frames) or raw 48 kHz s16 stereo PCM.
AUDIO_CLIENTS = {}       # websocket -> when it last took a packet (a phone that vanished without closing goes stale)
AUDIO_MAX = 4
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


def audio_log(msg):
    print("audio: " + msg, flush=True)


def audio_note(raw):
    """The page's short report of what went wrong on its side, as one clean log line (or None)."""
    try:
        d = json.loads(raw)
    except ValueError:
        return None
    if not isinstance(d, dict):
        return None
    clean = lambda v: re.sub(r"[^\w .:=+-]", "", str(v))[:40]
    return " ".join(f"{k}={clean(d[k])}" for k in ("event", "ctx", "why", "heals", "buf", "under", "hidden") if k in d) or None


def ws_origin_ok(request) -> bool:
    origin = request.headers.get("Origin", "")
    host = request.headers.get("X-Forwarded-Host") or request.host
    return not origin or origin.split("://", 1)[-1] == host


async def audio_ws(request):
    if not valid_session(request):
        raise web.HTTPForbidden()
    if not ws_origin_ok(request):
        raise web.HTTPForbidden(text="bad origin")
    if len(AUDIO_CLIENTS) >= AUDIO_MAX:
        # a listener that has taken no packets for a while is a phone that dropped off without
        # closing: let the new listener have its place instead of refusing it
        stale = min(AUDIO_CLIENTS, key=AUDIO_CLIENTS.get)
        if time.monotonic() - AUDIO_CLIENTS[stale] < 3:
            raise web.HTTPServiceUnavailable(text="too many listeners")
        AUDIO_CLIENTS.pop(stale, None)
        asyncio.ensure_future(stale.close(message=b"replaced by a newer listener"))
        audio_log("dropped a stuck listener to make room")
    codec = request.query.get("codec", "pcm")
    if codec not in ("opus", "pcm"):
        codec = "pcm"
    ws = web.WebSocketResponse(heartbeat=10, max_msg_size=4096)     # a dead connection is noticed in ~15 s
    await ws.prepare(request)
    procs = []
    t0 = time.monotonic()
    AUDIO_CLIENTS[ws] = t0
    audio_log(f"listener connected ({codec}), {len(AUDIO_CLIENTS)} listening")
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
                        if ws in AUDIO_CLIENTS:
                            AUDIO_CLIENTS[ws] = time.monotonic()
                else:
                    while True:
                        await ws.send_bytes(await procs[0].stdout.readexactly(3840))   # 20 ms
                        if ws in AUDIO_CLIENTS:
                            AUDIO_CLIENTS[ws] = time.monotonic()
            except (asyncio.IncompleteReadError, ConnectionError, ValueError, RuntimeError):
                pass
            finally:
                if not ws.closed:
                    await ws.close(message=b"audio ended")

        task = asyncio.create_task(pump())
        notes = 0
        async for msg in ws:          # the page only sends short reports of trouble on its side; loop ends on close
            if msg.type == WSMsgType.TEXT and notes < 50:
                line = audio_note(msg.data)
                if line:
                    notes += 1
                    audio_log("page reports " + line)
        task.cancel()
    except OSError:
        if not ws.closed:
            await ws.close(message=b"audio capture failed")
    finally:
        AUDIO_CLIENTS.pop(ws, None)
        audio_log(f"listener left after {time.monotonic() - t0:.0f} s, {len(AUDIO_CLIENTS)} listening")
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
# Cursor shapes (12/2, his ask: the resize arrows over a window's edge, the text bar and the rest, as
# on the PC). The phone draws the pointer itself (trackpad mode) and a mouse's pointer is the
# browser's, so both need the desktop's cursor shape. wayvnc can't send it: Hyprland 0.56 shares a
# blank image for every cursor picked by name (its own resize arrows and most apps' cursors). So the
# bridge works it out: two tiny screenshots around the pointer, with and without the cursor painted,
# and the theme cursor that, laid on the bare one, reproduces the painted one best. Only while a page
# listens on /api/cursor; a shape goes out when it changes.
GRIM = os.environ.get("RD_GRIM", "grim")
CURSOR_CLIENTS = {}          # websocket -> ids of the shapes whose image it already has
CURSOR_DIRS = (Path.home() / ".local/share/icons", Path.home() / ".icons", Path("/usr/share/icons"))
_cursor = {"task": None, "shape": None, "themes": {}, "monitors": (0.0, None)}


def xcursor_images(data):
    """{nominal size: (w, h, xhot, yhot, pixels)} of an Xcursor file: the first frame of each size,
    pixels as premultiplied ARGB integers."""
    if data[:4] != b"Xcur" or len(data) < 16:
        return {}
    out = {}
    for i in range(min(struct.unpack_from("<I", data, 12)[0], 512)):
        if 16 + 12 * i + 12 > len(data):
            break
        kind, size, pos = struct.unpack_from("<III", data, 16 + 12 * i)
        if kind != 0xFFFD0002 or size in out or pos + 36 > len(data):
            continue
        w, h, xh, yh = struct.unpack_from("<IIII", data, pos + 16)
        if not (0 < w <= 256 and 0 < h <= 256) or pos + 36 + 4 * w * h > len(data):
            continue
        out[size] = (w, h, xh, yh, struct.unpack_from(f"<{w * h}I", data, pos + 36))
    return out


def cursor_theme_dir(name, depth=0):
    """The cursors folder of an Xcursor theme, following index.theme's Inherits as libXcursor does."""
    for base in CURSOR_DIRS:
        if (base / name / "cursors").is_dir():
            return base / name / "cursors"
    if depth < 4:
        for base in CURSOR_DIRS:
            try:
                m = re.search(r"^\s*Inherits\s*=\s*(.+)$", (base / name / "index.theme").read_text(errors="replace"), re.M)
            except OSError:
                continue
            for parent in (m.group(1).split(",") if m else []):
                found = parent.strip() and cursor_theme_dir(parent.strip(), depth + 1)
                if found:
                    return found
    return None


def scale_cursor(img, f):
    """A cursor image resampled by f the way a GPU's filtering draws it (area average of the
    premultiplied channels): (w, h, xhot, yhot, [(a, r, g, b)])."""
    w, h, xh, yh, px = img
    nw, nh = max(1, round(w * f)), max(1, round(h * f))
    out = []
    for y in range(nh):
        y0, y1 = y / f, (y + 1) / f
        for x in range(nw):
            x0, x1 = x / f, (x + 1) / f
            a = r = g = b = area = 0.0
            for sy in range(int(y0), min(h, math.ceil(y1))):
                wy = min(y1, sy + 1) - max(y0, sy)
                for sx in range(int(x0), min(w, math.ceil(x1))):
                    k = wy * (min(x1, sx + 1) - max(x0, sx))
                    if k <= 0:
                        continue
                    v = px[sy * w + sx]
                    area += k
                    a += (v >> 24 & 255) * k; r += (v >> 16 & 255) * k; g += (v >> 8 & 255) * k; b += (v & 255) * k
            out.append((a / area, r / area, g / area, b / area) if area else (0.0, 0.0, 0.0, 0.0))
    return nw, nh, xh * f, yh * f, out


def png_rgba(w, h, rgba):
    """A minimal PNG of straight RGBA bytes."""
    def chunk(kind, body):
        return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body))
    raw = b"".join(b"\0" + rgba[y * w * 4:(y + 1) * w * 4] for y in range(h))
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(raw, 9)) + chunk(b"IEND", b""))


def cursor_png(img):
    """A cursor image as a PNG data URL (the pixels un-premultiplied)."""
    w, h, _, _, px = img
    out = bytearray()
    for v in px:
        a = v >> 24 & 255
        out += bytes((min(255, (v >> 16 & 255) * 255 // a), min(255, (v >> 8 & 255) * 255 // a),
                      min(255, (v & 255) * 255 // a), a)) if a else b"\0\0\0\0"
    return "data:image/png;base64," + base64.b64encode(png_rgba(w, h, bytes(out))).decode()


def load_cursor_theme(theme, size, scale):
    """Each distinct cursor of the theme: drawn as Hyprland draws it at this scale (to compare with
    the screen), and a sharp PNG for the page (three times the nominal size)."""
    folder = cursor_theme_dir(theme or "default") or cursor_theme_dir("Adwaita")
    if not folder:
        return []
    files, target = {}, size * scale
    for p in sorted(folder.iterdir()):
        try:
            files.setdefault(p.resolve(), []).append(p.name)
        except OSError:
            pass
    cands = []
    for real, names in files.items():
        try:
            imgs = xcursor_images(real.read_bytes())
        except OSError:
            continue
        if not imgs:
            continue
        # Hyprland loads the smallest size that covers the scaled one and draws it scaled down
        # (12/2: the 48 px arrow drawn at 38.4 px matched the screen, the nearer 36 px one did not)
        pick = min((s for s in imgs if s >= target), default=max(imgs))
        drawn = scale_cursor(imgs[pick], target / imgs[pick][0])
        nw, _, _, _, px = drawn
        opaque = [i for i, p in enumerate(px) if p[0] >= 8]
        if not opaque:
            continue
        box = (min(i % nw for i in opaque), min(i // nw for i in opaque), max(i % nw for i in opaque), max(i // nw for i in opaque))
        nominal = min((s for s in imgs if s >= 3 * size), default=max(imgs))
        show = imgs[nominal]
        cands.append({"names": names, "drawn": drawn, "box": box,
                      "msg": {"id": real.name, "png": cursor_png(show), "w": show[0], "h": show[1],
                              "hx": show[2], "hy": show[3], "nominal": nominal}})
    return cands


def match_cursor(cands, bare, painted, cx, cy, threshold=14):
    """The theme cursor that best reproduces the painted crop when laid on the bare one with its
    hotspot at (cx, cy) (crop pixels). None when nothing differs (no cursor showing) or nothing fits."""
    w, h, B = bare
    P = painted[2]
    diff = {}
    for i in range(w * h):
        j = 3 * i
        v = abs(B[j] - P[j]) + abs(B[j + 1] - P[j + 1]) + abs(B[j + 2] - P[j + 2])
        if v > threshold:
            diff[i] = v
    if not diff:
        return None
    seen = (min(i % w for i in diff) - cx, min(i // w for i in diff) - cy,
            max(i % w for i in diff) - cx, max(i // w for i in diff) - cy)
    total = sum(diff.values())

    def error(c, dx, dy):
        nw, nh, xh, yh, px = c["drawn"]
        ox, oy = round(cx - xh) + dx, round(cy - yh) + dy
        err = total
        for y in range(max(0, -oy), min(nh, h - oy)):
            row, base = y * nw, (oy + y) * w + ox
            for x in range(max(0, -ox), min(nw, w - ox)):
                a, r, g, b = px[row + x]
                if a < 2:
                    continue
                k = base + x
                j, ia = 3 * k, 1 - a / 255
                err += (abs(r + B[j] * ia - P[j]) + abs(g + B[j + 1] * ia - P[j + 1])
                        + abs(b + B[j + 2] * ia - P[j + 2]) - diff.get(k, 0))
        return err

    scored = []
    for c in cands:
        _, _, xh, yh, _ = c["drawn"]
        x0, y0, x1, y1 = c["box"]
        # what shows of the cursor has to fit inside this one's opaque box (slack for filtering)
        if seen[0] < x0 - xh - 3 or seen[1] < y0 - yh - 3 or seen[2] > x1 - xh + 3 or seen[3] > y1 - yh + 3:
            continue
        scored.append((error(c, 0, 0), c))
    if not scored:
        return None
    scored.sort(key=lambda s: s[0])
    # Hyprland may round the cursor's place a pixel the other way: the closest few get nudged
    err, best = min(((min(error(c, dx, dy) for dx in (-1, 0, 1) for dy in (-1, 0, 1)), c) for _, c in scored[:3]),
                    key=lambda s: s[0])
    return best if err < 0.85 * total else None


async def hypr_cursorpos():
    """The pointer's place in the layout, from Hyprland's own socket when it can be reached (cheap
    enough to ask several times a second), else from hyprctl."""
    env = await session_env()
    sig = env.get("HYPRLAND_INSTANCE_SIGNATURE")
    sock = Path(env.get("XDG_RUNTIME_DIR") or f"/run/user/{os.getuid()}", "hypr", sig or "-", ".socket.sock")
    if sig and sock.is_socket():
        try:
            reader, writer = await asyncio.wait_for(asyncio.open_unix_connection(str(sock)), 1)
            try:
                writer.write(b"j/cursorpos")
                await writer.drain()
                d = json.loads(await asyncio.wait_for(reader.read(), 1))
            finally:
                writer.close()
            return d["x"], d["y"]
        except (OSError, ValueError, KeyError, TypeError, asyncio.TimeoutError):
            pass
    d = await hypr("cursorpos")
    return d["x"], d["y"]


async def grab_region(geom, cursor, env):
    """A screenshot of a region of the layout (logical "x,y wxh"), with or without the cursor
    painted: (width, height, RGB bytes)."""
    code, out = await run(GRIM, "-t", "ppm", "-g", geom, *(["-c"] if cursor else []), "-", env=env, timeout=2)
    m = re.match(rb"P6\s+(\d+)\s+(\d+)\s+255\s", out)
    if code != 0 or not m:
        raise ValueError("no screenshot")
    w, h = int(m.group(1)), int(m.group(2))
    data = out[m.end():m.end() + 3 * w * h]
    if len(data) != 3 * w * h:
        raise ValueError("short screenshot")
    return w, h, data


async def cursor_shape_at(pos):
    """The shape of the cursor at pos (layout coordinates), as the message for the page, or None."""
    env = await session_env()
    at, mons = _cursor["monitors"]
    if mons is None or time.monotonic() - at > 10:
        mons = await hypr("monitors")
        _cursor["monitors"] = (time.monotonic(), mons)
    x, y = pos
    box = lambda m: (m["x"], m["y"], m["x"] + m["width"] / float(m["scale"]), m["y"] + m["height"] / float(m["scale"]))
    mon = next((m for m in mons if box(m)[0] <= x < box(m)[2] and box(m)[1] <= y < box(m)[3]), mons[0])
    scale = float(mon["scale"])
    size = int(env.get("XCURSOR_SIZE") or 24)
    key = (env.get("XCURSOR_THEME") or "default", size, scale)
    cands = _cursor["themes"].get(key)
    if cands is None:
        cands = await asyncio.to_thread(load_cursor_theme, *key)
        _cursor["themes"] = {key: cands}
    if not cands:
        return None
    r, (mx0, my0, mx1, my1) = size + 2, box(mon)
    gx, gy = int(max(mx0, round(x) - r)), int(max(my0, round(y) - r))
    gw, gh = int(min(mx1, round(x) + r)) - gx, int(min(my1, round(y) + r)) - gy
    if gw < 4 or gh < 4:
        return None
    geom = f"{gx},{gy} {gw}x{gh}"
    bare = await grab_region(geom, False, env)
    painted = await grab_region(geom, True, env)
    if bare[:2] != painted[:2] or await hypr_cursorpos() != pos:
        return None                        # the pointer moved between the two
    found = await asyncio.to_thread(match_cursor, cands, bare, painted, (x - gx) * scale, (y - gy) * scale)
    return found["msg"] if found else None


async def send_cursor_shape(ws, shape):
    have = CURSOR_CLIENTS.get(ws)
    if have is None or ws.closed:
        return
    msg = shape if shape["id"] not in have else {k: v for k, v in shape.items() if k != "png"}
    have.add(shape["id"])
    try:
        await ws.send_str(json.dumps(msg))
    except (ConnectionError, RuntimeError):
        pass


async def cursor_loop():
    """While a page listens: watch the pointer and work out its shape when it moves (and every few
    seconds while it rests, for shapes that change in place)."""
    last, moved, checked, fails = None, 0.0, -10.0, 0
    try:
        while CURSOR_CLIENTS:
            await asyncio.sleep(0.12)
            try:
                pos = await hypr_cursorpos()
                now = time.monotonic()
                if pos != last:
                    last, moved = pos, now
                if not ((moved > checked and now - checked > 0.18) or now - checked > 3):
                    continue
                checked = now
                shape = await cursor_shape_at(pos)
                fails = 0
            except HELPER_ERRORS:
                fails += 1
                if fails >= 25:           # no Hyprland or no grim here: the page keeps its arrow
                    print("cursor: shapes unavailable (no pointer position or screenshot)", flush=True)
                    return
                continue
            if shape and shape is not _cursor["shape"]:
                _cursor["shape"] = shape
                for ws in list(CURSOR_CLIENTS):
                    await send_cursor_shape(ws, shape)
    finally:
        _cursor["task"] = None


async def cursor_ws(request):
    if not valid_session(request):
        raise web.HTTPForbidden()
    if not ws_origin_ok(request):
        raise web.HTTPForbidden(text="bad origin")
    if len(CURSOR_CLIENTS) >= 8:
        raise web.HTTPServiceUnavailable(text="too many listeners")
    ws = web.WebSocketResponse(heartbeat=20, max_msg_size=1024)
    await ws.prepare(request)
    CURSOR_CLIENTS[ws] = set()
    try:
        if _cursor["shape"]:
            await send_cursor_shape(ws, _cursor["shape"])
        if not _cursor["task"]:
            _cursor["task"] = asyncio.create_task(cursor_loop())
        async for _ in ws:        # nothing comes from the page; the loop ends on close
            pass
    finally:
        CURSOR_CLIENTS.pop(ws, None)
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
    name = name or "upload"
    # a file system allows 255 bytes, and a Cyrillic letter is two: shorten the name, keep the ending
    stem, dot, ext = name.rpartition(".")
    if not dot or len(ext.encode()) > 20:
        stem, dot, ext = name, "", ""
    room = 200 - len((dot + ext).encode())
    return stem.encode()[:room].decode(errors="ignore").rstrip() + dot + ext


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
    try:
        folder.mkdir(parents=True, exist_ok=True)
    except OSError:               # a file with this name, or no access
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
    code, out = await run("wayvncctl", "-S", str(WAYVNC_CTL), "-j", *args, timeout=5)
    if code != 0:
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
    # Privacy screen on: real monitors show the screensaver cover, so offer only
    # the private copy of each monitor (PRIVACY-<monitor>) labelled by its name.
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
    if private:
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
            name = "PRIVACY-" + name
        if name not in names:
            raise web.HTTPBadRequest(text="unknown output")
        await wayvncctl("output-set", name)
    except (OSError, ValueError, AttributeError, asyncio.TimeoutError):
        return web.json_response({"ok": False}, status=503)
    return web.json_response({"ok": True})


PRIVACY_BIN = Path(os.environ.get("RD_PRIVACY", str(Path.home() / ".local/bin/privacy-mode")))
PRIVACY_STATE = Path(os.environ.get("RD_PRIVACY_STATE",
    str(Path(os.environ.get("XDG_RUNTIME_DIR", f"/run/user/{os.getuid()}")) / "privacy-mode/state.json")))
PRIVACY_CONFIG = Path(os.environ.get("RD_PRIVACY_CONFIG", str(Path.home() / ".config/screensaver/config.json")))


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
    keep = bool(st.get("keep")) if on else keep_pref
    return {"available": os.access(PRIVACY_BIN, os.X_OK), "on": on, "keep": keep}


async def privacy_get(request):
    if not valid_session(request):
        raise web.HTTPForbidden()
    return web.json_response(privacy_state())


async def privacy_post(request):
    """Turn the privacy screen on or off. 'keep' stops a disconnect from ending it."""
    if not valid_session(request):
        raise web.HTTPForbidden()
    if request.headers.get("X-RD-Request") != "1" or not same_origin(request):
        raise web.HTTPForbidden(text="bad request origin")
    if not os.access(PRIVACY_BIN, os.X_OK):
        raise web.HTTPNotFound(text="privacy mode is not installed")
    try:
        action = str((await request.json()).get("action", ""))
    except (ValueError, AttributeError):
        raise web.HTTPBadRequest(text="bad body")
    commands = {
        "on": ("on", "--keep"),          # stay on after the phone disconnects
        "on-timed": ("on",),             # end a few minutes after disconnect
        "off": ("off", "--lock"),        # lift the cover but leave the screen locked
        "off-unlocked": ("off",),
        "keep-on": ("keep", "on"),
        "keep-off": ("keep", "off"),
    }
    if action not in commands:
        raise web.HTTPBadRequest(text="unknown action")
    try:
        code, out = await run(str(PRIVACY_BIN), *commands[action], env=await session_env(), timeout=45)
    except (OSError, asyncio.TimeoutError):
        return web.json_response({"ok": False, **privacy_state()}, status=503)
    if code != 0:
        return web.json_response({"ok": False, "error": (out or b"privacy-mode failed").decode(errors="replace").strip()[:200], **privacy_state()}, status=409)
    return web.json_response({"ok": True, **privacy_state()})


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
# A desktop with an overview of its own brings a program that speaks for it (12/28): it is called with "open", "close" or "state", and
# "state" prints open or closed. Without one, or when it fails, the bundled Quickshell overview does the job.
def overview_own():
    p = Path(os.environ.get("RD_OVERVIEW") or Path.home() / ".config/remote-desktop/overview")
    return str(p) if p.is_file() and os.access(p, os.X_OK) else None


def overview_qml():
    env = os.environ.get("RD_OVERVIEW_QML")
    for p in [Path(env)] if env else [Path.home() / ".config/show-all-windows/shell.qml",
                                      Path(__file__).resolve().parent / "overview/shell.qml"]:
        if p.is_file() and shutil.which(QS):
            return str(p)
    return None


async def overview_look():
    """Who shows all windows here, and is it open: (own program or None, QML file or None, open)."""
    env = await session_env()
    own = overview_own()
    if own:
        try:
            code, out = await run(own, "state", env=env)
            if code == 0 and out.strip() in (b"open", b"closed"):
                return own, None, out.strip() == b"open"
        except (OSError, asyncio.TimeoutError):
            pass                           # it can't be asked: the bundled one then
    qml = overview_qml()
    if not qml:
        return None, None, False
    _, out = await run(QS, "list", "--json", "-p", qml, env=env)
    try:
        found = json.loads(out)
    except ValueError:                     # 'No running instances for "..."'
        found = None
    return None, qml, isinstance(found, list) and len(found) > 0


overview_lock = asyncio.Lock()


async def overview_get(request):
    if not valid_session(request):
        raise web.HTTPForbidden()
    try:
        own, qml, is_open = await overview_look()
        return web.json_response({"available": bool(own or qml), "open": is_open})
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
    async with overview_lock:
        try:
            env = await session_env()
            own, qml, is_open = await overview_look()
            if not own and not qml:
                return web.json_response({"ok": False, "open": False}, status=503)
            if is_open != (action == "open"):
                if own:
                    await run(own, action, env=env)
                elif action == "close":
                    await run(QS, "kill", "-p", qml, env=env)
                else:
                    # SHOW_ALL_WINDOWS_TOUCH asks for tiles as big as the screen allows (finger-sized)
                    await run("setsid", "-f", QS, "-p", qml, env={**env, "SHOW_ALL_WINDOWS_TOUCH": "1"}, capture=False)
                for _ in range(30):                     # it takes a moment to start or quit
                    is_open = (await overview_look())[2]
                    if is_open == (action == "open"):
                        break
                    await asyncio.sleep(0.1)
            return web.json_response({"ok": True, "open": is_open})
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
        page = quick_page(page.replace("</head>", pwa_tags() + CLIENT_TAGS + "</head>", 1))
        resp = web.Response(text=page, content_type="text/html")
        resp.enable_compression()
        return resp
    if target.suffix in (".js", ".css"):
        return asset_response(request, target, CLIENT_TYPES[target.suffix])
    if target.suffix in (".svg", ".png", ".woff", ".woff2", ".ttf", ".mp3", ".oga"):
        return web.FileResponse(target, headers={"Cache-Control": "private, max-age=86400"})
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
    # never compressed here: the picture already is, and doing it again cost 26 ms for a full 4K change
    ws = web.WebSocketResponse(protocols=("binary",), max_msg_size=0, heartbeat=30, compress=False)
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
        web.get("/api/cursor", cursor_ws),
        web.get("/api/files", files_list),
        web.get("/api/download", files_download),
        web.post("/api/upload", files_upload),
        web.post("/api/displays", displays_set),
        web.get("/api/privacy", privacy_get),
        web.post("/api/privacy", privacy_post),
        web.get("/{path:.+}", static),
    ])
    # working out the cursor's shape is plain arithmetic in a second thread: with Python's usual 5 ms
    # turns a picture waited 18 ms for it, like this 2.5 ms
    sys.setswitchinterval(0.0003)
    web.run_app(app, host=HOST, port=PORT, access_log=None, print=None)


if __name__ == "__main__":
    main()
