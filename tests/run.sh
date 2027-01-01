#!/bin/bash
# End-to-end tests for the remote desktop client. Never touches the real desktop:
# a fake RFB server stands in for wayvnc, fakes stand in for hyprctl, Quickshell and the session
# environment (fake-*), a throwaway bridge runs on 127.0.0.1 (test password in test.scrypt)
# and a headless Chromium drives it.
# Usage: tests/run.sh   (needs chromium, python3-aiohttp and noVNC; see README)
# Everything runs in three parts at the same time, each with its own bridge, browser and ports.
# RD_ONLY=video_tests,quick_tests tests/run.sh runs just those groups (after the phone login).
set -u
D="$(cd "$(dirname "$0")" && pwd)"
if [[ -z ${RD_ONLY:-} ]]; then
  parts=(extra_phone_tests,bugfix_phone_tests,view_tests,keyboard_bar_tests,ios_keyboard_tests
         arrow_pad_tests,tab_tests,mouse_tests,bugfix_mouse_tests,desktop_zoom_tests,file_tests
         audio_tests,cursor_tests,privacy_tests,background_pause_tests,video_tests,quick_tests,polish_tests)
  for g in $(sed -n '/for group in (/,/):/p' "$D/run_tests.py" | grep -o '[a-z_]*_tests'); do      # a new group must be in a part
    case ",$(IFS=,; echo "${parts[*]}")," in *",$g,"*) ;; *) echo "FAIL $g is in no part of tests/run.sh"; exit 1 ;; esac
  done
  O="$(mktemp -d -t rd-out-XXXXXX)"; pids=(); bad=0
  for i in "${!parts[@]}"; do
    RD_ONLY="${parts[i]}" RD_TEST_PORT=$((6091 + i * 10)) RD_TEST_DEBUG=$((9333 + i * 10)) "$0" > "$O/$i" 2>&1 & pids+=($!)
  done
  for p in "${pids[@]}"; do wait "$p" || bad=1; done
  cat "$O"/*; echo; grep -h "^FAIL" "$O"/* && bad=1
  echo "$(cat "$O"/* | grep "^PASS" | sort -u | wc -l) different checks passed, $(cat "$O"/* | grep -c "^FAIL") failed"
  rm -rf "$O"; exit $bad
fi
export RD_TEST_PORT="${RD_TEST_PORT:-6091}" RD_TEST_DEBUG="${RD_TEST_DEBUG:-9333}"
W="$(mktemp -d -t rd-tests-XXXXXX)"
cleanup() {
  pkill -f "fake_rfb.py $W/fake.sock" 2>/dev/null
  [[ -n ${BRIDGE:-} ]] && kill "$BRIDGE" 2>/dev/null
  pkill -f -- "--user-data-dir=$W/profile" 2>/dev/null
  sleep 0.5; rm -rf "$W"
}
trap cleanup EXIT
setsid python3 -I "$D/fake_rfb.py" "$W/fake.sock" "$W/rfb.log" "$W/clip.txt" > "$W/fake.out" 2>&1 &
sleep 0.5
# no desktop variables, like the real bridge started at boot: it has to get them from the session
chmod +x "$D/fake-privacy"
printf '{"privacy":{"keep":false}}\n' > "$W/screensaver.json"
env -u WAYLAND_DISPLAY -u HYPRLAND_INSTANCE_SIGNATURE -u DISPLAY \
  RD_PORT="$RD_TEST_PORT" RD_HASH_FILE="$D/test.scrypt" RD_VNC_SOCK="$W/fake.sock" RD_FAKE_DIR="$W" \
  RD_HYPRCTL="$D/fake-hyprctl" RD_QS="$D/fake-qs" RD_BUSCTL="$D/fake-busctl" RD_GRIM="$D/fake-grim" \
  RD_OVERVIEW_QML="$D/../overview/shell.qml" RD_OVERVIEW="$W/own-overview" \
  RD_PRIVACY="$D/fake-privacy" RD_PRIVACY_STATE="$W/privacy-state.json" RD_PRIVACY_CONFIG="$W/screensaver.json" \
  python3 -I "$D/../webvnc.py" > "$W/webvnc.out" 2>&1 &
BRIDGE=$!
setsid chromium --headless=new --remote-debugging-port="$RD_TEST_DEBUG" --user-data-dir="$W/profile" --no-first-run \
  --disable-gpu --disable-gpu-vsync --disable-frame-rate-limit --autoplay-policy=no-user-gesture-required about:blank > "$W/chrome.out" 2>&1 &
sleep 3
cd "$D" && RD_FAKE_DIR="$W" timeout 600 python3 -I run_tests.py
