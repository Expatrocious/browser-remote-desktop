#!/usr/bin/env bash
# All checks. The page's run side by side on the lab's desktop (they only look at it); then, one after the other, those
# that use the desktop itself. `run.sh page` or `run.sh desk` does one half.
cd "$(dirname "$0")/.." || exit 1
# (other work on the computer must not slow a test's fingers down: a swipe that stalls means something else)
if [[ -z ${RD_FIRST:-} ]] && systemd-run --user --scope --quiet true 2> /dev/null; then RD_FIRST=1 exec systemd-run --user --scope --quiet -p CPUWeight=1000 bash tests/run.sh "$@"; fi
command -v cargo > /dev/null || . "$HOME/.local/share/rust/env"
LAB=${RD_LAB:-$HOME/Projects/omarchy-home/bin/desktop-lab}
say=$(mktemp -d); bad=0; began=$SECONDS
trap 'rm -rf "$say"' EXIT
side() { local jobs=() names=(); for n in "$@"; do (case $n in rust) cargo test -q --lib 2>&1 | grep -E "^test result|FAILED|panicked" ;; install) tests/install.sh ;; *) timeout 100 node "tests/$n.mjs" ;; esac) > "$say/$n" 2>&1 & jobs+=($!); names+=("$n"); done
  for i in "${!jobs[@]}"; do wait "${jobs[$i]}" || bad=1; cat "$say/${names[$i]}"; grep -q "FAILED\|BROKE OFF" "$say/${names[$i]}" && bad=1; done; }
cargo build -q --release 2>/dev/null || { cargo build --release; exit 1; }
"$LAB" ctl version > /dev/null 2>&1 || { echo "the lab's desktop does not run: $LAB start"; exit 1; }
if [[ ${1:-page} == page ]]; then side bundle install fingers staying; side keyboard mouse menu face; side rust sound; fi
if [[ ${1:-desk} == desk ]]; then for n in asleep hands follow plain control direct webkit; do [[ -f tests/$n.mjs ]] && side $n; done; fi
(( bad )) && echo "NOT ALL RIGHT, $((SECONDS - began)) s" || echo "ALL RIGHT, $((SECONDS - began)) s"
exit $bad
