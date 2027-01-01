#!/bin/bash
# Installs the browser remote desktop for the current user. No sudo needed once the
# dependencies below are installed. Safe to run again: it backs up an existing install,
# keeps your password, and never touches your Tailscale settings.
#
#   ./install.sh
#
# Afterwards: remote-desktop-publish private   (reach it from your phone over Tailscale)
set -euo pipefail

SRC="$(cd "$(dirname "$0")" && pwd)"
DEST="$HOME/.local/share/remote-desktop"
BIN="$HOME/.local/bin"
UNITS="$HOME/.config/systemd/user"
NOVNC_VER="1.6.0"
NOVNC_SHA256="5066103959ef4e9b10f37e5a148627360dd8414e4cf8a7db92bdbd022e728aaa"

missing=0
need() { command -v "$1" >/dev/null 2>&1 || { echo "Missing: $1 ($2)"; missing=1; }; }
need python3 "Python 3"
need wayvnc "wayvnc, the VNC server for wlroots Wayland compositors such as Hyprland and Sway"
need curl "curl"
need tar "tar"
need systemctl "systemd user services"
if command -v python3 >/dev/null 2>&1 && ! python3 -I -c 'import aiohttp' 2>/dev/null; then
  echo "Missing: aiohttp for the system Python (Arch: python-aiohttp, Debian/Ubuntu: python3-aiohttp, Fedora: python3-aiohttp)"
  missing=1
fi
[ "$missing" = 0 ] || { echo "Install the missing packages, then run ./install.sh again."; exit 1; }

optional() { command -v "$1" >/dev/null 2>&1 || echo "Optional, not found: $1 ($2)"; }
optional pw-record "sound from the computer (PipeWire)"
optional ffmpeg "sound from the computer"
optional xkbcli "the extra keyboard characters (libxkbcommon tools)"
optional tailscale "reaching the remote desktop from your phone"
optional qs "Show all windows (Quickshell, Hyprland)"

if [ -e "$DEST/webvnc.py" ]; then
  backup="$DEST.backup-$(date +%Y%m%d-%H%M%S)"
  cp -a "$DEST" "$backup"
  echo "Existing install backed up to $backup"
fi

mkdir -p "$DEST/keymap"
cp -r "$SRC/webvnc.py" "$SRC/start-wayvnc" "$SRC/client" "$SRC/overview" "$DEST/"
cp "$SRC/keymap/make-keymap.py" "$DEST/keymap/"
chmod 755 "$DEST/start-wayvnc"

if [ ! -f "$DEST/novnc/core/rfb.js" ]; then
  tmp="$(mktemp -d)"
  trap 'rm -rf "$tmp"' EXIT
  echo "Downloading noVNC $NOVNC_VER..."
  curl -fsSL -o "$tmp/novnc.tar.gz" "https://github.com/novnc/noVNC/archive/refs/tags/v$NOVNC_VER.tar.gz"
  echo "$NOVNC_SHA256  $tmp/novnc.tar.gz" | sha256sum -c --quiet - || { echo "noVNC download failed its checksum; nothing was installed from it."; exit 1; }
  mkdir -p "$DEST/novnc"
  tar -xzf "$tmp/novnc.tar.gz" -C "$DEST/novnc" --strip-components=1
fi

# The screen as video needs a repaired copy of one library (see neatvnc/build.sh). Without it: still pictures.
if [ ! -f "$DEST/lib/neatvnc-1.0.3/libneatvnc.so.1" ] && [[ "$(readlink -f /usr/lib/libneatvnc.so.1 2>/dev/null)" == *.so.1.0.3 ]]; then
  "$SRC/neatvnc/build.sh" || echo "The repaired neatvnc was not built; the remote desktop sends still pictures."
fi

mkdir -p "$BIN" "$UNITS"
install -m 755 "$SRC/bin/remote-desktop-password" "$SRC/bin/remote-desktop-publish" "$BIN/"
install -m 644 "$SRC/systemd/webvnc.service" "$SRC/systemd/wayvnc.service" "$UNITS/"
systemctl --user daemon-reload

if [ ! -f "$HOME/.config/remote-desktop/password.scrypt" ]; then
  "$BIN/remote-desktop-password" --generate
fi

# restart, not just start: after an update the running bridge must load the new code
systemctl --user enable webvnc.service
systemctl --user restart webvnc.service
systemctl --user enable wayvnc.service
if [ -n "${WAYLAND_DISPLAY:-}" ]; then
  systemctl --user restart wayvnc.service || true
fi

cat <<EOF

Installed. The remote desktop listens on http://127.0.0.1:6080 (this computer only).

Next steps:
  1. Sign in with the password in ~/.config/remote-desktop/initial-password.txt,
     or set your own: remote-desktop-password
  2. Reach it from your phone or another computer (Tailscale signed in on both):
       remote-desktop-publish private
     Then open the https address it prints. On an iPhone, use Safari's Share >
     Add to Home Screen for a full-screen app.

If wayvnc doesn't start, your compositor may not activate graphical-session.target;
add "systemctl --user start wayvnc.service" to its autostart.
EOF
