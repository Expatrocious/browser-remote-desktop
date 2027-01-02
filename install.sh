#!/usr/bin/env bash
# Installs the remote desktop for the current user, or brings it up to date. No sudo needed.
#
#   ./install.sh          build this folder's version and install it
#   ./install.sh --back   the version from before the last time again
#
# It looks whether the new version answers. If it does not, the one before comes back by itself. Your password stays,
# and your Tailscale settings are never touched.
set -Eeuo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
bin="$HOME/.local/bin"
units="${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user"
before="${XDG_STATE_HOME:-$HOME/.local/state}/remote-desktop/before"
# Version 1 was made of several programs, and lived here.
old="$HOME/.local/share/remote-desktop"
old_units=(webvnc.service wayvnc.service)
old_commands=(remote-desktop-password remote-desktop-publish)
old_files=(webvnc.py start-wayvnc client novnc keymap overview lib __pycache__)

ours() { systemctl --user "$@" remote-desktop.service; }
theirs() { systemctl --user "$@" "${old_units[@]}"; }
is_old() { [ -e "$1/webvnc.service" ]; }

# Moves those of the named files that are there.
move() {
  local from="$1" to="$2" f; shift 2
  mkdir -p "$to"
  for f in "$@"; do if [ -e "$from/$f" ]; then rm -rf "${to:?}/$f"; mv "$from/$f" "$to/"; fi; done
}

# Puts aside what is installed now, so that it can come back.
put_aside() {
  rm -rf "${before:?}"
  if is_old "$units"; then theirs disable --now 2>/dev/null || true; else ours stop 2>/dev/null || true; fi
  move "$bin" "$before/bin" remote-desktop "${old_commands[@]}"
  move "$units" "$before/units" remote-desktop.service "${old_units[@]}"
}

# Exchanges what is installed for what was put aside.
go_back() {
  local now="$before.now"
  rm -rf "${now:?}"
  if is_old "$units"; then
    theirs disable --now 2>/dev/null || true
    move "$old" "$now/files" "${old_files[@]}"
  else
    ours disable --now 2>/dev/null || true
  fi
  move "$bin" "$now/bin" remote-desktop "${old_commands[@]}"
  move "$units" "$now/units" remote-desktop.service "${old_units[@]}"
  move "$before/bin" "$bin" remote-desktop "${old_commands[@]}"
  move "$before/units" "$units" remote-desktop.service "${old_units[@]}"
  if [ -d "$before/files" ]; then move "$before/files" "$old" "${old_files[@]}"; fi
  rm -rf "${before:?}"
  mv "$now" "$before"
  start
}

start() {
  systemctl --user daemon-reload
  if is_old "$units"; then theirs enable --now; else ours enable; ours restart; fi
}

answers() {
  local i
  for i in $(seq 1 60); do
    if "$bin/remote-desktop" status >/dev/null 2>&1; then return 0; fi
    sleep 0.25
  done
  return 1
}

if [ "${1:-}" = "--back" ]; then
  [ -e "$before/units/remote-desktop.service" ] || is_old "$before/units" || { echo "There is no earlier version here."; exit 1; }
  go_back
  if is_old "$units"; then echo "Version 1 is back."; elif answers; then echo "The version before is back: $("$bin/remote-desktop" --version)"; else echo "The version before is back, but it does not answer. See: journalctl --user -u remote-desktop"; exit 1; fi
  exit 0
fi

if ! command -v cargo >/dev/null 2>&1; then
  for env in "${CARGO_HOME:-$HOME/.cargo}/env" "$HOME/.local/share/rust/env"; do if [ -f "$env" ]; then . "$env"; break; fi; done
fi
missing=0
need() { command -v "$1" >/dev/null 2>&1 || { echo "Missing: $2"; missing=1; }; }
need cargo "Rust 1.88 or newer, to build it (Arch: sudo pacman -S rust, elsewhere: https://rustup.rs)"
need cc "a C compiler, to build it (Arch: base-devel, Debian and Ubuntu: build-essential, Fedora: gcc)"
need systemctl "systemd, which starts it with your login"
if [ "$missing" = 1 ]; then echo "Install what is missing, then run ./install.sh again."; exit 1; fi
systemctl --user show-environment >/dev/null 2>&1 || { echo "Your own systemd does not answer. Run this as yourself, in your own session, without sudo."; exit 1; }

echo "Building…"
cargo build --release --locked --manifest-path "$here/Cargo.toml"
built="${CARGO_TARGET_DIR:-$here/target}/release/remote-desktop"

had=nothing
if is_old "$units"; then had=old; elif [ -e "$bin/remote-desktop" ]; then had=new; fi
undo() {
  trap - ERR INT TERM HUP
  echo
  echo "The new version does not work here. What it said last:"
  journalctl --user -u remote-desktop.service -n 12 --no-pager -o cat 2>/dev/null || true
  if [ "$had" != nothing ]; then
    go_back
    rm -rf "${before:?}"
    echo "The version from before is back."
  fi
  exit 1
}
trap undo ERR INT TERM HUP
put_aside
mkdir -p "$bin" "$units"
install -m 755 "$built" "$bin/remote-desktop"
install -m 644 "$here/systemd/remote-desktop.service" "$units/"
if [ ! -f "$HOME/.config/remote-desktop/password.scrypt" ]; then "$bin/remote-desktop" password --generate; fi
start

answers || undo
trap - ERR INT TERM HUP
if [ "$had" = old ]; then
  move "$old" "$before/files" "${old_files[@]}"
  rmdir "$old" 2>/dev/null || true
  echo "Version 1 was put aside (./install.sh --back brings it back). Its commands have new names: remote-desktop password, remote-desktop publish."
fi

echo
"$bin/remote-desktop" check || true
case ":$PATH:" in *":$bin:"*) ;; *) echo; echo "$bin is not in your PATH: call the program with its whole name there." ;; esac
if [ "$had" = nothing ]; then
  cat <<'WORDS'

Next:
  1. Your password is in ~/.config/remote-desktop/initial-password.txt. Or choose one: remote-desktop password
  2. Let your phone or another computer in (Tailscale signed in on both): remote-desktop publish private
     Then open the address it prints. On an iPhone: Share, then Add to Home Screen, for the whole screen.
WORDS
fi
