#!/usr/bin/env bash
# The installer, in a home folder of its own, with a stand-in for the service manager: nothing of this computer changes.
cd "$(dirname "$0")/../.." || exit 1
real="$PWD/target/release/remote-desktop"; T=$(mktemp -d /tmp/rdi.XXXXXX); n=0; bad=0
trap 'stop_all; rm -rf "$T"' EXIT
stop_all() { [[ -f $T/pid ]] && kill "$(cat "$T/pid")" 2>/dev/null; rm -f "$T/pid"; }
is() { n=$((n + 1)); if [[ $2 == "$3" ]]; then echo "  ok  $1"; else echo "  FAILED  $1: '$2' instead of '$3'"; bad=1; fi; }
has() { [[ -e $1 ]] && echo yes || echo no; }

mkdir -p "$T/path" "$T/run" "$T/built/release"; chmod 700 "$T/run"
cat > "$T/path/systemctl" <<'S'
#!/usr/bin/env bash
# what the installer asks of systemd, and nothing else
shift; what=$1; shift
echo "$what $*" >> "$T/asked"
units=$HOME/.config/systemd/user
off() { [[ -f $T/pid ]] && kill "$(cat "$T/pid")" 2>/dev/null; rm -f "$T/pid"; sleep 0.1; }
on() { off; [[ -e $units/remote-desktop.service ]] || exit 5; "$HOME/.local/bin/remote-desktop" serve > "$T/said" 2>&1 & echo $! > "$T/pid"; }
case "$what $*" in
  show-environment*|daemon-reload*) ;;
  *remote-desktop.service*) case $what in restart) on ;; stop|disable) off ;; enable) [[ -e $units/remote-desktop.service ]] || exit 5 ;; esac ;;
  *webvnc.service*) case "$what" in enable) [[ -e $units/webvnc.service && -e $units/wayvnc.service ]] && touch "$T/old-runs" || exit 5 ;; disable) rm -f "$T/old-runs" ;; esac ;;
  *) echo "unexpected: $what $*" >&2; exit 9 ;;
esac
S
printf '#!/bin/sh\nexit 0\n' > "$T/path/cargo"; printf '#!/bin/sh\necho "(its log)"\n' > "$T/path/journalctl"; printf '#!/bin/sh\nexit 1\n' > "$T/path/tailscale"
chmod +x "$T/path/"*
export T HOME="$T/home" XDG_RUNTIME_DIR="$T/run" PATH="$T/path:$PATH" CARGO_TARGET_DIR="$T/built" RD_PORT=6215 RD_OWN_SESSION=1 RD_DIRECT=off
unset XDG_CONFIG_HOME XDG_STATE_HOME WAYLAND_DISPLAY HYPRLAND_INSTANCE_SIGNATURE RD_CONTROL
mkdir -p "$HOME/Downloads"
version() { printf '#!/bin/sh\n# number %s\n%s\n' "$1" "${2:-exec \"$real\" \"\$@\"}" > "$T/built/release/remote-desktop"; chmod +x "$T/built/release/remote-desktop"; }
which_one() { sed -n 's/^# number //p' "$HOME/.local/bin/remote-desktop" 2>/dev/null; }
answer() { "$HOME/.local/bin/remote-desktop" status > /dev/null 2>&1 && echo yes || echo no; }
fresh() { stop_all; rm -rf "$HOME" "$T/old-runs"; mkdir -p "$HOME/Downloads"; }
first() {             # version 1, as it was installed
  mkdir -p "$HOME/.local/share/remote-desktop/"{client,novnc,keymap,tools} "$HOME/.local/bin" "$HOME/.config/systemd/user" "$HOME/.config/remote-desktop"
  echo 1 | tee "$HOME/.local/share/remote-desktop/"{webvnc.py,start-wayvnc,client/main.js,tools/mine.py} "$HOME/.local/bin/remote-desktop-"{password,publish} "$HOME/.config/systemd/user/"{webvnc,wayvnc}.service > /dev/null
  echo kept > "$HOME/.config/remote-desktop/password.scrypt"; touch "$T/old-runs"
}

echo "for the first time"
version 1; out=$(./install.sh 2>&1); is "it went well" $? 0
is "the program is there" "$(which_one)" 1; is "it answers" "$(answer)" yes
is "a password was made" "$(has "$HOME/.config/remote-desktop/password.scrypt")" yes
is "that only its owner can read" "$(stat -c %a "$HOME/.config/remote-desktop/initial-password.txt")" 600
is "it says what comes next" "$(grep -c 'publish private' <<< "$out")" 2
is "no way back yet" "$(./install.sh --back 2>&1)" "There is no earlier version here."
word=$(cat "$HOME/.config/remote-desktop/password.scrypt")

echo "a newer version"
version 2; ./install.sh > "$T/out" 2>&1; is "it went well" $? 0
is "the program is the new one" "$(which_one)" 2; is "it answers" "$(answer)" yes
is "the password stayed" "$(cat "$HOME/.config/remote-desktop/password.scrypt")" "$word"
./install.sh --back > "$T/out" 2>&1; is "back" "$? $(which_one) $(answer)" "0 1 yes"
./install.sh --back > "$T/out" 2>&1; is "and forth" "$? $(which_one) $(answer)" "0 2 yes"

echo "one that does not work"
version 3 'exit 1'; ( sed 's/seq 1 60/seq 1 4/' install.sh > "$T/quick.sh"; sed -i "s|^here=.*|here='$PWD'|" "$T/quick.sh"; bash "$T/quick.sh" ) > "$T/out" 2>&1; is "it says so" $? 1
is "the one before is back" "$(which_one) $(answer)" "2 yes"; is "its log was shown" "$(grep -c '(its log)' "$T/out")" 1

echo "from version 1"
fresh; first; version 4; ./install.sh > "$T/out" 2>&1; is "it went well" $? 0
is "the new one answers" "$(which_one) $(answer)" "4 yes"; is "version 1 is at rest" "$(has "$T/old-runs")" no
is "its services and commands are gone" "$(ls "$HOME/.config/systemd/user" "$HOME/.local/bin" | grep -c "wayvnc\|webvnc\|remote-desktop-")" 0
is "only what was not its own is left" "$(ls "$HOME/.local/share/remote-desktop")" tools
is "the password stayed" "$(cat "$HOME/.config/remote-desktop/password.scrypt")" kept
./install.sh --back > "$T/out" 2>&1; is "back" "$? $(has "$T/old-runs") $(has "$HOME/.local/bin/remote-desktop")" "0 yes no"
is "with all its files" "$(cat "$HOME/.local/share/remote-desktop/"{webvnc.py,start-wayvnc,client/main.js,tools/mine.py} "$HOME/.local/bin/remote-desktop-"{password,publish} "$HOME/.config/systemd/user/"{webvnc,wayvnc}.service | tr -d '\n')" 11111111
./install.sh --back > "$T/out" 2>&1; is "and forth" "$? $(which_one) $(answer) $(has "$T/old-runs") $(ls "$HOME/.local/share/remote-desktop")" "0 4 yes no tools"

echo "from version 1 to one that does not work"
fresh; first; version 5 'exit 1'; bash "$T/quick.sh" > "$T/out" 2>&1; is "it says so" $? 1
is "version 1 runs again" "$(has "$T/old-runs") $(has "$HOME/.local/bin/remote-desktop") $(has "$HOME/.config/systemd/user/remote-desktop.service")" "yes no no"
is "with all its files" "$(cat "$HOME/.local/share/remote-desktop/"{webvnc.py,start-wayvnc,client/main.js,tools/mine.py} "$HOME/.local/bin/remote-desktop-"{password,publish} "$HOME/.config/systemd/user/"{webvnc,wayvnc}.service | tr -d '\n')" 11111111

echo "away with it"
fresh; version 6; ./install.sh > "$T/out" 2>&1; ./uninstall.sh > "$T/out" 2>&1; is "it went well" $? 0
is "nothing is left but the password" "$(cd "$HOME" && find . -type f | sort | tr '\n' ' ')" "./.config/remote-desktop/initial-password.txt ./.config/remote-desktop/password.scrypt "
./uninstall.sh --purge > "$T/out" 2>&1; is "and then not even that" "$(find "$HOME" -type f | wc -l)" 0
is "nothing unexpected was asked" "$(grep -c unexpected "$T/out")" 0
(( bad )) && { echo "installer: NOT ALL RIGHT (FAILED)"; tail -5 "$T/out"; } || echo "installer: all $n fine"
exit $bad
