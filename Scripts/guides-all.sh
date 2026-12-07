#!/bin/bash
# Usage: Scripts/guides-all.sh <out-folder>
# Every page and the sidebar with guides: CPU and Sensors in launches of their own, since they
# show page-specific readings (clock speeds, every sensor) only when opened at launch.
here="$(dirname "$0")"
"$here/guides.sh" "$1" overview,apps,memory,gpu,disk,network,power,specs,developer,background,mole,tweaks,settings
"$here/guides.sh" "$1" cpu | head -1
"$here/guides.sh" "$1" sensors | head -1
