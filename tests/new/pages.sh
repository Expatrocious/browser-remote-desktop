#!/usr/bin/env bash
# For the speed test, in a terminal: a whole page of other text at every key.
D="$(cd "$(dirname "$0")/../.." && pwd)"; printf '\e[?25l'; stty -echo
all=("$D"/src/serve/talk.rs "$D"/src/screen/va.rs "$D"/src/screen/plan.rs "$D"/src/serve/login.rs)
for ((i = 0; ; i++)); do
  page=$(head -n $(($(tput lines) * (1 + i / 4 % 3))) "${all[i % 4]}" | tail -n $(($(tput lines) - 1)))
  printf '\e[H\e[2J%s' "$page"
  read -rsn1 || exit
done
