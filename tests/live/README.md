# Live keyboard tests (real desktop, real Hyprland)

These type into throwaway windows on the real desktop, so run them only when nobody is
using the PC (check `ss -xp | grep -c remote-desktop/vnc.sock` is 0). Each one switches to
the empty workspace 99 first, checks before every key that its own window has focus,
never sends Return, and switches back to the previous workspace afterwards.

* `ghostty_all_chars.py`: a second wayvnc (test socket, the generated layout) types every
  ASCII and extra character into Ghostty running `cat`, flushing with Ctrl+D every 20
  characters; compares the file.
* `chromium_all_chars.py`: the same into a temporary Chromium profile (a data: page with a
  text box), read back over DevTools. Closes the extra windows the policy-installed
  extensions open in a fresh profile.
* `live_socket_probe.py`: a short mixed string through the LIVE wayvnc socket (what the
  phone uses) into Ghostty.
* `desktop_state.sh`: overlays, windows, screenshot count; run before and after to see that
  no shortcut fired.

The test text is baked in (all printable ASCII + every character of keymap-extras.js as of
2026-11-24); regenerate it after changing CHARS in ../../keymap/make-keymap.py.
Lessons that shaped them (11/24): a sparse second layout group made Ghostty type nothing;
characters on keys Hyprland translates to bound keys fired shortcuts (show-all-windows,
a screenshot); Chromium acted on keys it gives a key code to (NEW opened a window); a
browser window opened and closed during a test can hand focus to your real windows, hence
workspace 99 and the per-key focus check.
