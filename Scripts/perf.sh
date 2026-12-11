#!/bin/bash
# What Loop costs while it runs: processor time and memory, with only the menu bar item on show
# and with the window open on a few pages. Usage:
#
#   Scripts/perf.sh [path/to/loop ...]     (default: a fresh release build)
#
# Each binary is run by itself, one state at a time: started, given WARM seconds to settle, then
# measured over SECONDS_EACH. The notch states hold its panel open, or open and close it at each
# reading (on a Mac with a notch). A binary run from outside a bundle reads Loop's history but never
# writes it, so an installed copy's records are left alone; it does add a second menu bar item
# while it runs. Pass several binaries (an older build first) to compare them side by side.
#
# It measures; it never loads the Mac. With the defaults the whole run takes about three minutes
# per binary.
set -euo pipefail
cd "$(dirname "$0")/.."

WARM="${WARM:-10}"
SECONDS_EACH="${SECONDS_EACH:-30}"
STATES=("menu bar:--hidden" "overview:--tab overview" "apps:--tab apps" "cpu:--tab cpu" "gpu:--tab gpu" "notch open:--hidden --notch open" "notch cycle:--hidden --notch cycle")
# ONLY=notch measures just the states whose label holds that word.
if [ -n "${ONLY:-}" ]; then
  kept=()
  for s in "${STATES[@]}"; do [[ "${s%%:*}" == *"$ONLY"* ]] && kept+=("$s"); done
  STATES=("${kept[@]}")
fi

if [ "$#" -eq 0 ]; then
  cargo build --release -p loop-app --bin loop >&2
  set -- target/release/loop
fi

# Processor time a process has used, in seconds, from `ps` (M:SS.ss or H:MM:SS.ss).
cpu_seconds() {
  ps -o time= -p "$1" | awk -F: '{ s = 0; for (i = 1; i <= NF; i++) s = s * 60 + $i; print s }'
}

# Its physical footprint in megabytes, as Activity Monitor's Memory column counts it.
footprint_mb() {
  footprint "$1" 2>/dev/null | awk '/Footprint:/ { v = $(NF-5); u = $(NF-4); if (u == "KB") v /= 1024; if (u == "GB") v *= 1024; printf "%.0f", v; exit }'
}

printf '%-28s %-10s %10s %12s\n' "binary" "state" "processor" "footprint"
for bin in "$@"; do
  [ -x "$bin" ] || { echo "not a program: $bin" >&2; exit 66; }
  name="$(basename "$(dirname "$(dirname "$bin")")")/$(basename "$(dirname "$bin")")"
  for state in "${STATES[@]}"; do
    label="${state%%:*}"
    # shellcheck disable=SC2086
    "$bin" ${state#*:} >/dev/null 2>&1 &
    pid=$!
    sleep "$WARM"
    before="$(cpu_seconds "$pid")"
    sleep "$SECONDS_EACH"
    after="$(cpu_seconds "$pid")"
    memory="$(footprint_mb "$pid")"
    kill "$pid" 2>/dev/null || true
    wait "$pid" 2>/dev/null || true
    share="$(awk -v a="$before" -v b="$after" -v s="$SECONDS_EACH" 'BEGIN { printf "%.2f%%", (b - a) / s * 100 }')"
    printf '%-28s %-10s %10s %9s MB\n' "$name" "$label" "$share" "$memory"
    sleep 1
  done
done
