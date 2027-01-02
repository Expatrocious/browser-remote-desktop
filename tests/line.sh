#!/usr/bin/env bash
# A pretended line, without any rights:  line.sh MBIT MILLISECONDS LOSS COMMAND...
# COMMAND runs at its far end, like a phone; what it starts through $RD_NEAR runs at the near end, like the computer, which
# is 10.77.0.1 there. MILLISECONDS is the way there and back, LOSS in percent (may be 0).
set -euo pipefail
if [[ ${RD_INSIDE:-} != 1 ]]; then
  exec env RD_INSIDE=1 unshare -Unm --map-current-user --keep-caps --kill-child "$0" "$@"
fi
rate=$1 way=$2 loss=$3; shift 3
ip link set lo up
ip link add name far type veth peer name near
unshare -n sleep 100000 & other=$!
trap 'kill $other 2>/dev/null' EXIT
for _ in $(seq 50); do [[ $(readlink /proc/$other/ns/net) != $(readlink /proc/$$/ns/net) ]] && break; sleep 0.02; done
ip link set near netns $other
there() { nsenter -t $other -n "$@"; }
ip addr add 10.77.0.2/24 dev far; ip link set far up
there ip link set lo up; there ip addr add 10.77.0.1/24 dev near; there ip link set near up
half=$(awk "BEGIN { print $way / 2 }")
[[ $loss == 0 ]] && lose=() || lose=(loss "$loss%")
tc qdisc add dev far root netem delay "${half}ms" rate "${rate}mbit" "${lose[@]}"
there tc qdisc add dev near root netem delay "${half}ms" rate "${rate}mbit" "${lose[@]}"
# (like Tailscale's own TCP, which starts small again after every pause)
echo 1 | tee /proc/sys/net/ipv4/tcp_slow_start_after_idle > /dev/null 2>&1 || true
there bash -c 'echo 1 > /proc/sys/net/ipv4/tcp_slow_start_after_idle' 2>/dev/null || true
# (without the rights we have in here: the lab takes nobody who has any)
export RD_PLAIN="setpriv --ambient-caps=-all --inh-caps=-all"
export RD_NEAR="nsenter -t $other -n $RD_PLAIN"
"$@"
