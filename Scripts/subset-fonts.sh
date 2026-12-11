#!/bin/bash
# Rebuilds Resources/Fonts from OpenMono's full WOFF2 release: keeps the characters Palm draws
# (ASCII, Latin-1 and Latin Extended-A for app names, Greek, Cyrillic, punctuation, arrows,
# keyboard symbols, box and shape glyphs) and the OpenType features it sets (calt, cv01, cv02)
# plus the ones glyph shaping needs; whatever else turns up is drawn in the system font.
# Usage: Scripts/subset-fonts.sh <folder with the full OpenMono-*.woff2>
# Needs fontTools and brotli (pip3 install fonttools brotli).
set -euo pipefail
cd "$(dirname "$0")/.."
src="${1:?usage: Scripts/subset-fonts.sh <folder with the full OpenMono-*.woff2>}"
unicodes='U+0020-007E,U+00A0-017F,U+0391-03C9,U+0400-045F,U+2010-2027,U+2030-203A,U+20AC,U+2190-21FF,U+2212,U+2264-2265,U+22EF,U+2300-23FF,U+2500-257F,U+25A0-25FF,U+FFFD'
for f in "$src"/OpenMono-*.woff2; do
  pyftsubset "$f" --unicodes="$unicodes" --layout-features='calt,ccmp,locl,cv01,cv02,mark,mkmk' \
    --notdef-outline --no-hinting --flavor=woff2 --output-file="Resources/Fonts/$(basename "$f")"
done
