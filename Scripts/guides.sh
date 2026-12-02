#!/bin/bash
# Usage: Scripts/guides.sh <out-folder> <page[,page]> [dark|light]
# Builds the debug app and saves the named pages with red alignment guides (`--guides`), the first
# page opened at launch so its own readings are in. One launch at a time across every caller (a
# lock), so several agents can share it without loading the Mac. Prints each page's guide count;
# the lists land in <out-folder>/<page>.guides.txt.
set -uo pipefail
out=$(cd "$(dirname "$1")" 2>/dev/null && pwd)/$(basename "$1"); pages=$2; theme=${3:-dark}
export PATH="$HOME/.cargo/bin:$PATH"
cd "$(dirname "$0")/.."
lock="${TMPDIR:-/tmp}/velm-guides.lock"
until mkdir "$lock" 2>/dev/null; do sleep 1; done
trap 'rmdir "$lock"' EXIT
log="$(mktemp)"
if ! cargo build -q 2>"$log"; then
  echo "BUILD FAILED (it may be another agent's half-done edit in a file you don't own: wait and retry):"
  grep -E "^error" -A8 "$log" | head -40
  exit 1
fi
mkdir -p "$out"
first=${pages%%,*}
target/debug/velm --hidden --snapshot "$out" --guides --theme "$theme" --only "$pages" --tab "$first" --wait 8 >/dev/null 2>&1 &
pid=$!
wait $pid
for p in ${pages//,/ } sidebar; do
  f="$out/$p.guides.txt"
  [ -f "$f" ] && echo "$p $(sed -n 3p "$f") ($(sed -n 1p "$f"), $(sed -n 2p "$f"))"
done
