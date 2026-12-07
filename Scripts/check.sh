#!/bin/bash
# The definition of done for a change to Velm: every check below passes. Usage: Scripts/check.sh
#
# Build and behaviour: Clippy with warnings as errors on every target, and the tests.
# Velm's own rules, which the compiler can't see:
#   - Velm never opens Terminal;
#   - Velm makes no network connections: a line that could is allowed only with a
#     `// network: <why>` note on it (Mole's own installer, run when asked, is the one today);
#   - no administrator prompt, sfltool, or Terminal outside a line that says why;
#   - UI text never ends in an ellipsis; colours come from ui::theme;
#   - every repository path named in a comment, script or the README exists;
#   - known traps in macOS's APIs (each with what to use instead) stay out of the code;
#   - a counter is never subtracted with wrapping_sub unless the line says why it wraps;
#   - a page never uses another page, and the kit (crate::kit) never uses a page; every page
#     folder declares its PAGE and is listed in pages::ALL; pages paint (ui.p) no more than
#     the allowance each has here, so drawing moves into the kit;
#   - the version is 1.x, bumped whenever the code differs from the last commit, and is the one
#     Cargo.lock was built with;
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

step "Velm never opens Terminal"
hits="$(sources -E 'Terminal\.app|com\.apple\.Terminal|\.command"|open -a Terminal')"
[ -z "$hits" ] || { echo "$hits"; fail "Velm runs every action in its own window"; }

step "no network connections"
# The tests are left out: their fixtures quote macOS's own logs, which name such things.
hits="$(sources --exclude-dir=tests -E 'TcpStream|UdpSocket|TcpListener|NSURLSession|URLSession|NSURLConnection|CFSocket|curl |wget ' | grep -v '// network:')"
[ -z "$hits" ] || { echo "$hits"; fail "a line that could reach the network, without a // network: note"; }

step "no administrator prompt unasked"
hits="$(sources --exclude-dir=tests -E 'administrator privileges|AuthorizationExecuteWithPrivileges|"sudo"|Command::new\("sudo' | grep -v '// admin:')"
[ -z "$hits" ] || { echo "$hits"; fail "a password prompt is allowed only behind a control labelled as needing one: say so in a // admin: note"; }
hits="$(sources --exclude-dir=tests -E '"sfltool|sfltool"' )"
[ -z "$hits" ] || { echo "$hits"; fail "background items come from the background-task store (Full Disk Access), never sfltool, which asks for a password"; }

step "UI text"
hits="$(grep -rn --include='*.rs' -E '(…|\.\.\.)(\\n)?"' crates/velm/src | grep -vE '^[^:]+:[0-9]+:\s*//|assert|trim_end_matches|// ellipsis:')"
[ -z "$hits" ] || { echo "$hits"; fail "UI text never ends in an ellipsis (buttons, menus, tooltips, loading text)"; }
hits="$(grep -rn --include='*.rs' -E 'Color::rgba?\(|Color \{ *r:' crates/velm/src | grep -v '^crates/velm/src/ui/')"
[ -z "$hits" ] || { echo "$hits"; fail "colours come from ui::theme (role, subject, kind), never a literal in a page"; }

step "known API traps"
trap_check() { # pattern, what to use instead
  local hits; hits="$(sources --exclude-dir=tests -E "$1" | grep -vE '^[^:]+:[0-9]+:\s*(//|\*)|^\S+:\s*///|//! ')"
  [ -z "$hits" ] || { echo "$hits"; fail "$2"; }
}
trap_check 'NET_RT_IFLIST2' "NET_RT_IFLIST2 gives an app only the low 32 bits of each byte counter: read net.link.generic.ifdata.<index>.general"
trap_check 'kCFURLVolumeIsReadOnlyKey' "CoreFoundation calls the sealed system volume writable: read f_flags & MNT_RDONLY from the mount entry"
trap_check '"Device Utilization %"' "the driver's Device Utilization is a whole percent caught at an instant, not a rate: use per-process GPU time"
hits="$(sources -E 'wrapping_sub' | grep -v '// wraps:')"
[ -z "$hits" ] || { echo "$hits"; fail "a counter that went back belongs to someone else (processes::counter_rate); wrapping_sub only with a // wraps: note"; }

step "every path a comment or the README names exists"
while IFS=: read -r file line path; do
  [ -e "$path" ] || fail "$file:$line names $path, which doesn't exist"
done < <(grep -rnoE --include='*.rs' --include='*.sh' --include='*.md' --include='*.toml' '(Docs|Scripts|crates|Resources)/[A-Za-z0-9_./-]+\.(md|sh|rs|toml|txt)' crates Scripts README.md AGENTS.md 2>/dev/null | sort -u)

step "one version"
toml="$(awk -F'"' '/^\[workspace.package\]/ { w = 1 } w && /^version *=/ { print $2; exit }' Cargo.toml)"
lock="$(awk -F'"' '/^name = "velm"$/ { getline; print $2; exit }' Cargo.lock)"
if [ -z "$toml" ] || [ -z "$lock" ]; then
  fail "could not read the version from Cargo.toml or Cargo.lock"
elif [ "$toml" != "$lock" ]; then
  fail "Cargo.toml says $toml, Cargo.lock $lock: build once to update the lock"
elif [ "${toml%%.*}" != 1 ]; then
  fail "the version is 1.<big>.<small>; never 2.x unless the owner says so"
else
  echo "$toml"
fi
if git rev-parse -q --verify HEAD >/dev/null && ! git diff --quiet HEAD -- crates Resources; then
  last="$(git show HEAD:Cargo.toml | awk -F'"' '/^\[workspace.package\]/ { w = 1 } w && /^version *=/ { print $2; exit }')"
  [ "$toml" != "$last" ] || fail "the code differs from the last commit but the version is still $last: a feature or page bumps the middle number, anything else the last"
fi

step "pages are laid out from the kit"
app=crates/velm/src
pages=$(cd "$app/pages" && ls -d */ | tr -d /)
for page in $pages; do
  dir="$app/pages/$page"
  others="$(echo "$pages" | grep -vx "$page" | paste -sd'|' -)"
  hits="$(grep -rnE "crate::pages::($others)\b|super::super::" "$dir" | grep -vE '^[^:]+:[0-9]+:\s*//')"
  [ -z "$hits" ] || { echo "$hits"; fail "a page never uses another page: what two pages share goes in crate::kit or the store"; }
  grep -q '^pub const PAGE: Page' "$dir/mod.rs" || fail "$dir/mod.rs declares no PAGE (see pages/page.rs)"
  grep -q "&$page::PAGE," "$app/pages/mod.rs" || fail "pages/$page is missing from pages::ALL"
done
hits="$(grep -rn 'crate::pages' "$app/kit" | grep -vE '^[^:]+:[0-9]+:\s*//')"
[ -z "$hits" ] || { echo "$hits"; fail "the kit never uses a page: a component holds nothing of one page"; }
# Painting (ui.p) is the kit's job. These pages still paint a little of their own; each may only
# paint less, and a page not listed paints nothing. Lower a number as its page sheds painting.
allowance="background 2
developer 2
mole 4
overview 24
power 17
settings 4
specs 9
tweaks 17"
for page in $pages; do
  allowed="$(echo "$allowance" | awk -v p="$page" '$1 == p { print $2 }')"
  count="$(grep -rho 'ui\.p\.' "$app/pages/$page" | wc -l | tr -d ' ')"
  [ "$count" -le "${allowed:-0}" ] || fail "pages/$page paints $count times (ui.p), past its ${allowed:-0}: draw with crate::kit, adding the component there"
done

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
