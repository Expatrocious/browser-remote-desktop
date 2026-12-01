#!/bin/bash
# desktop state that a fired shortcut would change
hyprctl layers -j | python3 -I -c 'import json,sys; d=json.load(sys.stdin); print("layers:", sorted(l.get("namespace") for v in d.values() for ls in v.get("levels",{}).values() for l in ls))'
hyprctl clients -j | python3 -I -c 'import json,sys; print("windows:", sorted(c["class"][:40] for c in json.load(sys.stdin)))'
echo "procs: $(pgrep -a -f 'omasnap|show-all-windows/shell.qml|hyprpicker|omacalc|wf-recorder|gpu-screen-recorder' | grep -v pgrep | cut -c1-80 | tr '\n' ';')"
echo "screenshots: $(ls ~/Pictures/Screenshots 2>/dev/null | wc -l) videos: $(ls ~/Videos 2>/dev/null | wc -l)"
echo "vnc clients: $(ss -xp 2>/dev/null | grep -c 'remote-desktop/vnc.sock')"
