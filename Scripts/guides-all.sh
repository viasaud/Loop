#!/bin/bash
# Usage: Scripts/guides-all.sh <out-folder> [dark|light]
# Every page and the sidebar with guides: CPU and Sensors in launches of their own, since they
# show page-specific readings (clock speeds, every sensor) only when opened at launch.
here="$(dirname "$0")"
"$here/guides.sh" "$1" overview,apps,memory,gpu,disk,network,battery,specs,developer,background,mole,settings "${2:-dark}"
"$here/guides.sh" "$1" cpu "${2:-dark}" | head -1
"$here/guides.sh" "$1" sensors "${2:-dark}" | head -1
