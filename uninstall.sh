#!/bin/bash
# Removes the browser remote desktop for the current user.
#
#   ./uninstall.sh          keeps your password in ~/.config/remote-desktop
#   ./uninstall.sh --purge  removes the password too
#
# Run "remote-desktop-publish off" first if you published it with Tailscale.
set -euo pipefail

systemctl --user disable --now webvnc.service wayvnc.service 2>/dev/null || true
rm -f "$HOME/.config/systemd/user/webvnc.service" "$HOME/.config/systemd/user/wayvnc.service"
systemctl --user daemon-reload
rm -f "$HOME/.local/bin/remote-desktop-password" "$HOME/.local/bin/remote-desktop-publish"
rm -rf "$HOME/.local/share/remote-desktop"
for b in "$HOME"/.local/share/remote-desktop.backup-*; do if [ -e "$b" ]; then echo "Kept a backup from an earlier update: $b"; fi; done
if [ "${1:-}" = "--purge" ]; then
  rm -rf "$HOME/.config/remote-desktop"
  echo "Removed, including the password."
else
  echo "Removed. Your password is still in ~/.config/remote-desktop (use --purge to delete it)."
fi
