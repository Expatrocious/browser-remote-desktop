#!/bin/bash
# End-to-end tests for the remote desktop client. Never touches the real desktop:
# a fake RFB server stands in for wayvnc, fakes stand in for hyprctl, Quickshell and the session
# environment (fake-*), a throwaway bridge runs on 127.0.0.1:6091 (test password in test.scrypt)
# and a headless Chromium on 127.0.0.1:9333 drives it.
# Usage: tests/run.sh   (needs chromium, python3-aiohttp and noVNC; see README)
set -u
D="$(cd "$(dirname "$0")" && pwd)"
W="$(mktemp -d -t rd-tests-XXXXXX)"
cleanup() {
  pkill -f "fake_rfb.py $W/fake.sock" 2>/dev/null
  [[ -n ${BRIDGE:-} ]] && kill "$BRIDGE" 2>/dev/null
  pkill -f -- "--user-data-dir=$W/profile" 2>/dev/null
  sleep 0.5; rm -rf "$W"
}
trap cleanup EXIT
rm -f "$D/rfb.log" "$D/clip.txt"
setsid python3 -I "$D/fake_rfb.py" "$W/fake.sock" "$D/rfb.log" "$D/clip.txt" > "$W/fake.out" 2>&1 &
sleep 0.5
# no desktop variables, like the real bridge started at boot: it has to get them from the session
chmod +x "$D/fake-privacy"
printf '{"privacy":{"keep":false}}\n' > "$W/screensaver.json"
env -u WAYLAND_DISPLAY -u HYPRLAND_INSTANCE_SIGNATURE -u DISPLAY \
  RD_PORT=6091 RD_HASH_FILE="$D/test.scrypt" RD_VNC_SOCK="$W/fake.sock" RD_FAKE_DIR="$W" \
  RD_HYPRCTL="$D/fake-hyprctl" RD_QS="$D/fake-qs" RD_BUSCTL="$D/fake-busctl" RD_GRIM="$D/fake-grim" \
  RD_OVERVIEW_QML="$D/../overview/shell.qml" RD_OVERVIEW="$W/own-overview" \
  RD_PRIVACY="$D/fake-privacy" RD_PRIVACY_STATE="$W/privacy-state.json" RD_PRIVACY_CONFIG="$W/screensaver.json" \
  python3 -I "$D/../webvnc.py" > "$W/webvnc.out" 2>&1 &
BRIDGE=$!
setsid chromium --headless=new --remote-debugging-port=9333 --user-data-dir="$W/profile" --no-first-run \
  --disable-gpu --disable-gpu-vsync --disable-frame-rate-limit --autoplay-policy=no-user-gesture-required about:blank > "$W/chrome.out" 2>&1 &
sleep 3
cd "$D" && RD_FAKE_DIR="$W" timeout 600 python3 -I run_tests.py
