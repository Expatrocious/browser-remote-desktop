# Browser Remote Desktop for Wayland Linux

More self-hosted builds that replace paid subscriptions, plus my exact stack: [expatrocious.github.io](https://expatrocious.github.io)

Control your real Linux desktop from any browser, including Safari on an iPhone, with no app to install and no account to sign up for. It runs on your own computer and stays private on your own network.

It was built for [Omarchy](https://omarchy.org) (Hyprland) and works on other wlroots-based Wayland compositors such as Sway.

## Why it exists

The usual tools don't cover a modern Linux desktop:

- **Chrome Remote Desktop** on Linux supports X11 only, so it can't show an existing Wayland session like Hyprland. It also needs a Google account.
- **Parsec** can't host on Linux at all ([Parsec's own help page](https://support.parsec.app/hc/en-us/articles/32381494397332-Parsec-App-for-Linux)).

This project puts a small, password-protected web server in front of [wayvnc](https://github.com/any1/wayvnc), which shares the Wayland desktop, and a phone-friendly client built on [noVNC](https://github.com/novnc/noVNC).

## Features

- **Your real desktop, live**, in any modern browser. On an iPhone it can be added to the home screen and runs full screen.
- **A phone-first client:** trackpad and direct-touch modes, pinch to zoom, an arrow pad, an extra-keys bar above the phone keyboard, and a side menu (a tab on the right edge) modelled on Chrome Remote Desktop's: session options, input controls, send keys, clipboard, displays, picture quality and stats.
- **Sharp at every zoom level:** the client draws only the part of the desktop that is on screen, at the screen's own resolution. (iPhone Safari blurs a very large scaled page layer, so zooming in by scaling the whole desktop turned it pixelated.) A pinch zooms where your fingers are, and the pointer comes along.
- **Show all windows**, like Mission Control on a Mac: swipe up with four fingers, or tap the first button in the menu. Every window shows as a live thumbnail; tap one and the phone zooms to it, ready to use. On Hyprland with [Quickshell](https://quickshell.org) (`qs`) installed.
- **The whole iPhone keyboard types:** currency symbols, accented letters and Cyrillic. On Hyprland, a generated keyboard layout covers every character the iPhone's English and Russian keyboards can type, and each start re-checks it against your shortcuts, so typing never fires one. On other compositors it uses plain US and offers to paste anything else.
- **Sound** from the computer, streamed as Opus (PipeWire and ffmpeg).
- **The real cursor shape** on the phone's pointer and a mouse's pointer: resize arrows on window edges, the text bar, the hand over links (Hyprland with an Xcursor theme, and `grim`).
- **Files:** browse, upload to and download from your home folder.
- **Clipboard both ways.** "Send and paste" puts your text on the desktop's clipboard and pastes it with Super+V (Omarchy's paste for every app, terminals included). Ctrl+Shift+V and Ctrl+V are one tap away in the menu for other desktops.
- **Private by default:** it listens on 127.0.0.1 only. Reach it from your own devices with Tailscale (`remote-desktop-publish private`), or make the login page public on purpose (`remote-desktop-publish public`).
- **A careful login:** scrypt-hashed password, 15-minute lockout after 5 wrong tries, 12-hour sessions.
- **Theme colours** follow your Omarchy theme when there is one, on every screen: the sign-in page, the menu, and the connecting and disconnected screens (noVNC's own grey bars and logo are restyled).
- **Smooth, quiet motion:** the menu slides in and its sections ease open, switches and buttons respond to a press, and drawn icons look the same on every phone. All of it turns off when the system's Reduce Motion setting is on.
- **Tested:** an end-to-end suite drives the client in headless Chromium against a fake VNC server, so it never touches your desktop.

## Requirements

- A wlroots-based Wayland compositor (Hyprland, Sway, River, Wayfire, labwc and similar). GNOME and KDE use their own screen-sharing systems, which wayvnc doesn't support.
- `wayvnc`, Python 3 with `aiohttp` (Arch: `python-aiohttp`; Debian/Ubuntu: `python3-aiohttp`; Fedora: `python3-aiohttp`), `curl`, `tar`, systemd user services.
- Optional: `pw-record` (PipeWire) and `ffmpeg` for sound, `xkbcli` (libxkbcommon tools) for the extra keyboard characters, `qs` (Quickshell) for Show all windows, `grim` for the cursor shapes, and [Tailscale](https://tailscale.com) to reach it from your phone.

Arch or Omarchy example:

```bash
sudo pacman -S wayvnc python-aiohttp ffmpeg libxkbcommon
```

## Install

```bash
git clone https://github.com/Expatrocious/browser-remote-desktop.git
cd browser-remote-desktop
./install.sh
```

The installer copies everything to `~/.local/share/remote-desktop`, downloads noVNC 1.6.0 (checksum-verified), adds the `remote-desktop-password` and `remote-desktop-publish` commands to `~/.local/bin`, installs two systemd user services (`wayvnc.service` and `webvnc.service`) and creates a random password in `~/.config/remote-desktop/initial-password.txt`. Running it again updates an existing install and keeps your password.

Then:

```bash
remote-desktop-password          # optional: choose your own password
remote-desktop-publish private   # reach it from your devices over Tailscale
```

Open the `https://` address it prints on your phone and sign in. On an iPhone, use Share > Add to Home Screen.

## Commands

| Command | What it does |
|---|---|
| `remote-desktop-password` | Set a new password (at least 12 characters); logs out open sessions |
| `remote-desktop-publish private` | Only devices signed in to your Tailscale can reach it |
| `remote-desktop-publish public` | Anyone with the link can reach the login page (Tailscale Funnel) |
| `remote-desktop-publish off` | Nobody but this computer |
| `remote-desktop-publish status` | Show the current address |

## How it works

```
phone browser ──HTTPS──> tailscale serve ──> webvnc.py (127.0.0.1:6080) ──> wayvnc (private unix socket) ──> your Wayland desktop
```

- `webvnc.py` (aiohttp) serves the login page, noVNC and the client, and pipes the browser's WebSocket to wayvnc's unix socket. It also streams sound, works out the cursor's shape (Hyprland shares named cursors as a blank image, so the bridge compares two tiny screenshots around the pointer, with and without the cursor, against the cursor theme) and handles files.
- `start-wayvnc` starts wayvnc with the generated keyboard layout, or plain US if the layout can't be checked or compiled. If the computer has a graphics chip it may use, wayvnc also gets `--gpu`.
- **Video instead of pictures:** with `--gpu`, wayvnc sends the screen as H.264 video to browsers that can play it. A full change of a 4K screen was 1.6 MB of JPEGs and is 0.2 MB of video; over a line 80 ms away it arrives after 134 ms instead of 358 (50 Mbit/s), or 209 ms instead of 973 (15 Mbit/s). `client/video.js` tells the browser the colours, watches that pictures come out, and goes back to still pictures on a device whose decoder fails twice. The menu has a switch for it under Picture quality.
- `neatvnc/build.sh` builds a repaired copy of neatvnc 1.0.3, the library wayvnc sends pictures with. The original can stop sending for good on a fast line ([fixed by its author](https://github.com/any1/neatvnc/pull/204) after 1.0.3) and brightens dark colours in video. The copy also sends big changes light first (about half the size) and sharpens whatever has held still for a tenth of a second, a quarter of the screen at a time. `start-wayvnc` uses it only while your system has that same version; without it, 1.0.3 and older send still pictures.
- **Opening the page:** `vnc.html` names all modules up front and gives every file an address with its version, so the browser keeps them until they change. Opening it again over a line 120 ms away takes 0.55 s instead of 2.45.
- `keymap/make-keymap.py` builds and checks that layout (Hyprland only).
- `overview/shell.qml` is the Show all windows overview, a small Quickshell program. If your desktop has an overview of its own, put a program (or a link to one) at `~/.config/remote-desktop/overview`: it is called with `open`, `close` or `state`, and `state` prints `open` or `closed`. The phone then opens yours. A Quickshell overview at `~/.config/show-all-windows/shell.qml` is used as well.
- `client/` is the browser client: noVNC's modules with a phone-first interface layered on top. noVNC styles every button, select and slider on the page (a minimum width of 8em, a grey overlay, a 125 px clipped slider); `client/rd.css` undoes that for the client's own controls at the same specificity, so its class rules decide.
- The bridge starts at boot, before your desktop session exists, so it reads the session's variables (`WAYLAND_DISPLAY`, `HYPRLAND_INSTANCE_SIGNATURE`) from the systemd user manager whenever it talks to the desktop.

## Security notes

- The bridge listens on 127.0.0.1 only. Nothing is reachable from the network until you publish it.
- With `private`, only devices on your tailnet can open the page, and traffic is encrypted by Tailscale.
- With `public`, anyone can reach the login page. Use a strong password, or stay private.
- Whoever signs in controls your desktop and can read and write files in your home folder. Treat the password like your computer's password.

## Tests

```bash
tests/run.sh
```

This needs `chromium` and noVNC installed (the installer's copy, or a system package). It starts a fake VNC server (its picture encodes each pixel's own position, so the tests can check what is drawn where), stand-ins for `hyprctl`, Quickshell and the session's variables, a throwaway bridge on 127.0.0.1:6091 and a headless Chromium, and never touches your real desktop. `tests/live/` holds optional keyboard tests that type into throwaway windows on a real Hyprland desktop; read its README first.

## Uninstall

```bash
remote-desktop-publish off   # if you published it
./uninstall.sh               # add --purge to delete the password too
```

## License

MIT, see [LICENSE](LICENSE). noVNC (MPL-2.0) and wayvnc (ISC) are separate projects used as dependencies; see [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).

Built with AI: Claude wrote the code, and it was designed and tested on a real Omarchy desktop.
