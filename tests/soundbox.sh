#!/bin/bash
# A sound server of its own for the tests, with speakers that are not there: nothing here reaches the real ones.
#   soundbox.sh DIR COMMAND...      runs the command with that sound server, then ends it
set -eu
DIR=$1; shift
mkdir -p "$DIR/conf/pipewire" "$DIR/conf/wireplumber" "$DIR/state"; chmod 700 "$DIR"
cat > "$DIR/conf/pipewire/box.conf" <<'C'
context.properties = { core.daemon = true core.name = pipewire-0 default.clock.rate = 48000 default.clock.quantum = 512 support.dbus = false }
context.spa-libs = { audio.convert.* = audioconvert/libspa-audioconvert support.* = support/libspa-support }
context.modules = [
  { name = libpipewire-module-protocol-native }
  { name = libpipewire-module-metadata }
  { name = libpipewire-module-spa-node-factory }
  { name = libpipewire-module-client-node }
  { name = libpipewire-module-access args = { } }
  { name = libpipewire-module-adapter }
  { name = libpipewire-module-link-factory }
  { name = libpipewire-module-session-manager flags = [ ifexists nofail ] }
]
context.objects = [
  { factory = adapter args = { factory.name = support.null-audio-sink node.name = box node.description = "Speakers of the tests" media.class = Audio/Sink
    audio.position = [ FL FR ] monitor.channel-volumes = false monitor.passthrough = true object.linger = true } }
]
C
export XDG_RUNTIME_DIR="$DIR" PIPEWIRE_RUNTIME_DIR="$DIR" XDG_STATE_HOME="$DIR/state" PULSE_SERVER="unix:$DIR/pulse/native" XDG_CONFIG_HOME="$DIR/conf"
unset DBUS_SESSION_BUS_ADDRESS PIPEWIRE_REMOTE
pipewire -c "$DIR/conf/pipewire/box.conf" > "$DIR/pipewire.log" 2>&1 & A=$!
sleep 0.3
wireplumber -p main-embedded > "$DIR/wireplumber.log" 2>&1 & B=$!
pipewire-pulse > "$DIR/pulse.log" 2>&1 & C=$!
trap 'kill $C $B $A 2>/dev/null || true' EXIT
for _ in $(seq 50); do [ -S "$DIR/pulse/native" ] && pactl get-default-sink 2>/dev/null | grep -q box && break; sleep 0.1; done
"$@"
