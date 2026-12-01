#!/bin/bash
# The definition of done for a change to Velm: every check below passes. Usage: Scripts/check.sh
#
# Build and behaviour: Clippy with warnings as errors on every target, and the tests.
# Velm's own rules, which the compiler can't see:
#   - no interface text ends in "…" (a string literal holding one fails);
#   - Velm never opens Terminal;
#   - Velm makes no network connections: a line that could is allowed only with a
#     `// network: <why>` note on it (Mole's own installer, run when asked, is the one today);
#   - the version in Cargo.toml is the one Cargo.lock was built with;
#   - no source file grows past 1,500 lines (past 800 is pointed out).
#
# A check that can't run is a failure, never a pass: a missing tool stops the script.
set -uo pipefail
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"

failed=0
step() { printf '\n== %s\n' "$1"; }
fail() { printf 'FAIL: %s\n' "$1"; failed=1; }
command -v cargo >/dev/null || { echo "FAIL: cargo is not installed (https://rustup.rs)"; exit 1; }

step "clippy, warnings as errors"
cargo clippy --all-targets --quiet -- -D warnings || fail "clippy"

step "tests"
log="$(mktemp)"
trap 'rm -f "$log"' EXIT
if cargo test --quiet >"$log" 2>&1; then
  grep -cE '^test result: ok' "$log" | xargs printf '%s test binaries passed\n'
else
  grep -E '^(failures:|---- |thread .* panicked|error)' "$log" | head -40
  fail "tests"
fi

# The Rust sources, without lines that are only a comment.
sources() { grep -rn --include='*.rs' "$@" crates | grep -vE '^[^:]+:[0-9]+:\s*//'; }

step "no interface text ending in an ellipsis"
hits="$(sources -E '"[^"]*…[^"]*"')"
[ -z "$hits" ] || { echo "$hits"; fail "a string literal holds \"…\"; write the label without it"; }

step "Velm never opens Terminal"
hits="$(sources -E 'Terminal\.app|com\.apple\.Terminal|\.command"|open -a Terminal')"
[ -z "$hits" ] || { echo "$hits"; fail "Velm runs every action in its own window"; }

step "no network connections"
# The tests are left out: their fixtures quote macOS's own logs, which name such things.
hits="$(sources --exclude-dir=tests -E 'TcpStream|UdpSocket|TcpListener|NSURLSession|URLSession|NSURLConnection|CFSocket|curl |wget ' | grep -v '// network:')"
[ -z "$hits" ] || { echo "$hits"; fail "a line that could reach the network, without a // network: note"; }

step "one version"
toml="$(awk -F'"' '/^\[workspace.package\]/ { w = 1 } w && /^version *=/ { print $2; exit }' Cargo.toml)"
lock="$(awk -F'"' '/^name = "velm"$/ { getline; print $2; exit }' Cargo.lock)"
if [ -z "$toml" ] || [ -z "$lock" ]; then
  fail "could not read the version from Cargo.toml or Cargo.lock"
elif [ "$toml" != "$lock" ]; then
  fail "Cargo.toml says $toml, Cargo.lock $lock: build once to update the lock"
else
  echo "$toml"
fi

step "file sizes"
while read -r lines file; do
  [ "$file" = total ] && continue
  if [ "$lines" -gt 1500 ]; then
    fail "$file has $lines lines; split it below 1,500"
  elif [ "$lines" -gt 800 ]; then
    echo "note: $file has $lines lines"
  fi
done < <(find crates -name '*.rs' -not -name 'hugeicons.rs' -print0 | xargs -0 wc -l)

echo
if [ "$failed" -ne 0 ]; then
  echo "Some checks failed."
  exit 1
fi
echo "Every check passed."
