#!/usr/bin/env bash
# Removes the remote desktop for the current user.
#
#   ./uninstall.sh           keeps your password in ~/.config/remote-desktop
#   ./uninstall.sh --purge   removes the password, too
#
# If others can reach it through Tailscale, end that first: remote-desktop publish off
set -euo pipefail

systemctl --user disable --now remote-desktop.service 2>/dev/null || true
rm -f "${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user/remote-desktop.service" "$HOME/.local/bin/remote-desktop"
systemctl --user daemon-reload
rm -rf "${XDG_STATE_HOME:-$HOME/.local/state}/remote-desktop"
if [ "${1:-}" = "--purge" ]; then
  rm -rf "$HOME/.config/remote-desktop"
  echo "Removed, and the password with it."
else
  echo "Removed. Your password is still in ~/.config/remote-desktop (--purge removes it, too)."
fi
