#!/bin/bash
# Usage: Scripts/snapshot.sh <out-folder> [velm flags: --only cpu,apps --tab cpu --theme light --wait 10 --guides]
# Rebuilds the debug app first (check.sh never does, so a snapshot could show older code), then
# saves the pages to PNG with the window hidden. One launch at a time across every caller, the same
# lock as guides.sh, so several agents never load the Mac at once. Open a page at launch with
# --tab when what it shows depends on readings taken for that page (clock speeds, every sensor).
set -uo pipefail
out=$(mkdir -p "$1" && cd "$1" && pwd); shift
export PATH="$HOME/.cargo/bin:$PATH"
cd "$(dirname "$0")/.."
lock="${TMPDIR:-/tmp}/velm-guides.lock"
until mkdir "$lock" 2>/dev/null; do sleep 1; done
trap 'rmdir "$lock"' EXIT
log="$(mktemp)"
if ! cargo build -q -p velm 2>"$log"; then
  echo "BUILD FAILED:"; grep -E "^error" -A8 "$log" | head -40; exit 1
fi
target/debug/velm --hidden --snapshot "$out" "$@" >/dev/null 2>&1 &
pid=$!
wait $pid
ls "$out"
# A tooltip marked "!" repeats text already drawn under it.
repeats="$(grep -l '^!' "$out"/*.tips.txt 2>/dev/null)"
[ -z "$repeats" ] || { echo "FAIL: tooltips that repeat their row (lines marked !):"; grep -H '^!' $repeats; exit 1; }
