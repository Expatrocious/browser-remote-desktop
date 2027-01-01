#!/bin/bash
# in a terminal: two pages of text in turn, every $1 seconds ($2 times, then it stays)
D="$(cd "$(dirname "$0")/../.." && pwd)"; printf '\e[?25l'
for ((i = 0; i < ${2:-9999}; i++)); do printf '\e[H\e[2J'; if ((i % 2)); then head -n $(($(tput lines) - 1)) "$D/webvnc.py"; else head -n $(($(tput lines) - 1)) "$D/client/main.js"; fi; sleep "$1"; done; sleep 1000
