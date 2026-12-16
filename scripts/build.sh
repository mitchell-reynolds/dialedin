#!/bin/bash
# Checks that everything needed to build DialedIn is installed, then builds it.
#
#   ./scripts/build.sh                  check, npm install, build the app & dmg
#   ./scripts/build.sh --check          check only, change nothing
#   ./scripts/build.sh --bundles app    other arguments go to `tauri build`
#
# It never installs system software or edits your shell config; it prints the
# command that does. Written for bash 3.2, the version macOS ships.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"

check_only=false
case "${1:-}" in
  --check) check_only=true; shift ;;
  -h|--help) sed -n '2,9s/^# \{0,1\}//p' "${BASH_SOURCE[0]}"; exit 0 ;;
esac

problems=0
ok()   { printf '  ok    %s\n' "$1"; }
note() { printf '        %s\n' "$1"; }
bad()  { printf '  FAIL  %s\n' "$1"; problems=$((problems + 1)); }

# at_least 1.99.0 1.92 -> true. Compares major & minor only.
at_least() {
  local have_major have_minor want_major want_minor _
  IFS=. read -r have_major have_minor _ <<<"$1"
  IFS=. read -r want_major want_minor _ <<<"$2"
  [ "$have_major" -gt "$want_major" ] ||
    { [ "$have_major" -eq "$want_major" ] && [ "$have_minor" -ge "$want_minor" ]; }
}

check_macos() {
  if [ "$(uname -s)" = Darwin ]; then
    ok "macOS"
  else
    bad "DialedIn.app can only be built on macOS"
  fi
}

check_xcode() {
  if xcode-select -p >/dev/null 2>&1 && xcrun --find clang >/dev/null 2>&1; then
    ok "Xcode command line tools"
  else
    bad "Xcode command line tools not found"
    note "Install: xcode-select --install"
  fi
}

# The range Vite & its Svelte plugin support: ^20.19 || ^22.12 || >=24
check_node() {
  local version major
  if ! version="$(node --version 2>/dev/null)"; then
    bad "Node not found"
    note "Install: https://nodejs.org/en/download"
    return
  fi
  version="${version#v}"
  major="${version%%.*}"
  if { [ "$major" = 20 ] && at_least "$version" 20.19; } ||
     { [ "$major" = 22 ] && at_least "$version" 22.12; } ||
     [ "$major" -ge 24 ]; then
    ok "Node $version"
  else
    bad "Node $version is not supported; need 20.19+, 22.12+, or 24+"
    note "Update: https://nodejs.org/en/download"
  fi
  if ! npm --version >/dev/null 2>&1; then
    bad "npm not found (it normally comes with Node)"
  fi
}

# rustup puts cargo in ~/.cargo/bin, which a shell only sees if its startup file
# says so. If Rust is there but hidden, use it for this run & explain the fix.
check_rust() {
  local want version cargo_bin="${CARGO_HOME:-$HOME/.cargo}/bin" hidden=false
  want="$(sed -n 's/^rust-version = "\(.*\)"/\1/p' Cargo.toml)"

  if ! command -v cargo >/dev/null 2>&1 && [ -x "$cargo_bin/cargo" ]; then
    export PATH="$cargo_bin:$PATH"
    hidden=true
  fi
  if ! command -v cargo >/dev/null 2>&1; then
    bad "Rust not found"
    note "Install: https://rustup.rs"
    return
  fi
  # A rustup install with no toolchain has a cargo that exists but cannot run.
  if ! version="$(rustc --version 2>/dev/null)" || ! cargo --version >/dev/null 2>&1; then
    bad "Rust is installed but does not run"
    note "Try: $(command -v rustup || echo rustup) default stable"
    return
  fi
  version="$(echo "$version" | cut -d' ' -f2)"
  if at_least "$version" "$want"; then
    ok "Rust $version"
  else
    bad "Rust $version is too old; need $want or later"
    note "Update: $(command -v rustup || echo rustup) update stable"
  fi
  if $hidden; then
    note "Rust is in $cargo_bin, which is not on your PATH."
    note "This script works anyway. To use cargo & npm run tauri directly, run:"
    note "  echo 'export PATH=\"$cargo_bin:\$PATH\"' >> ~/.zshrc"
    note "then open a new terminal."
  fi
}

echo "Checking requirements"
check_macos
check_xcode
check_node
check_rust

if [ "$problems" -gt 0 ]; then
  printf '\n%s problem(s) found. Fix the FAIL lines above & run this again.\n' "$problems" >&2
  exit 1
fi
if $check_only; then
  printf '\nReady to build.\n'
  exit 0
fi

printf '\nInstalling npm packages\n'
npm install

printf '\nBuilding DialedIn (the first build takes a few minutes)\n'
npm run tauri build -- "$@"

app="${CARGO_TARGET_DIR:-$root/target}/release/bundle/macos/DialedIn.app"
printf '\nBuild finished.\n'
if [ -d "$app" ]; then
  printf 'Open it with:\n  open "%s"\n' "$app"
fi
