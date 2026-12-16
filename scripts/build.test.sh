#!/bin/bash
# Tests for build.sh. Runs it against fake tools in a temporary directory, so
# nothing is installed or built. Usage: ./scripts/build.test.sh
set -uo pipefail

script="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/build.sh"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/dialedin-test.XXXXXX")" || exit 1
trap 'rm -rf "$tmp"' EXIT
failed=0

# fake <dir> <name> <shell code>
fake() { printf '#!/bin/bash\n%s\n' "$3" >"$1/$2"; chmod +x "$1/$2"; }

# A machine where everything is installed. Each test then breaks one thing.
setup() {
  rm -rf "${tmp:?}"/*
  bin="$tmp/bin"; home="$tmp/home"; cargo_bin="$home/.cargo/bin"
  mkdir -p "$bin" "$cargo_bin"
  fake "$bin" uname 'echo Darwin'
  fake "$bin" xcode-select 'echo /tools'
  fake "$bin" xcrun 'echo /tools/clang'
  fake "$bin" node 'echo v22.12.0'
  fake "$bin" npm "[ \"\$1\" = --version ] && echo 10.0.0 || { command -v cargo; echo \"npm \$*\"; } >>'$tmp/npm.log'"
  fake "$bin" cargo 'echo "cargo 1.92.0 (x)"'
  fake "$bin" rustc 'echo "rustc 1.92.0 (x)"'
}

run() {
  out="$(env -i HOME="$home" PATH="$bin:/usr/bin:/bin" CARGO_TARGET_DIR="$tmp/target" /bin/bash "$script" "$@" 2>&1)"
  code=$?
}

# expect <test name> <exit code> <text that must appear in the output>
expect() {
  if [ "$code" -eq "$2" ] && [[ "$out" == *"$3"* ]]; then
    echo "ok    $1"
  else
    echo "FAIL  $1 (exit $code, wanted $2 & \"$3\")"; echo "$out" | sed 's/^/      /'
    failed=1
  fi
}

expect_log() {
  if grep -qxF -- "$2" "$tmp/npm.log" 2>/dev/null; then echo "ok    $1"; else echo "FAIL  $1"; failed=1; fi
}

setup; run --check
expect "everything installed" 0 "Ready to build"
[ ! -e "$tmp/npm.log" ]; code=$?; expect "--check runs no npm commands" 0 ""

setup; run --bundles app
expect "full build" 0 "Build finished"
expect_log "installs packages" "npm install"
expect_log "passes arguments to tauri" "npm run tauri build -- --bundles app"

setup; mv "$bin/cargo" "$bin/rustc" "$cargo_bin"; run
expect "Rust hidden from PATH still builds" 0 "not on your PATH"
expect_log "the build can see hidden Rust" "$cargo_bin/cargo"

setup; rm "$bin/cargo" "$bin/rustc"; run
expect "Rust missing" 1 "https://rustup.rs"
[ ! -e "$tmp/npm.log" ]; code=$?; expect "a failed check stops before npm" 0 ""

setup; fake "$bin" rustc 'echo "rustc 1.91.1 (x)"'; run
expect "Rust too old" 1 "Rust 1.91.1 is too old"

setup; fake "$bin" cargo 'exit 1'; fake "$bin" rustc 'exit 1'; run
expect "rustup without a toolchain" 1 "default stable"

setup; rm "$bin/node"; run
expect "Node missing" 1 "Node not found"

for v in 18.20.0 20.18.3 21.7.0 22.11.0 23.5.0; do
  setup; fake "$bin" node "echo v$v"; run --check; expect "Node $v rejected" 1 "Node $v is not supported"
done
for v in 20.19.0 22.12.0 24.0.0 25.3.0; do
  setup; fake "$bin" node "echo v$v"; run --check; expect "Node $v accepted" 0 "ok    Node $v"
done

setup; fake "$bin" npm 'exit 1'; run
expect "npm missing" 1 "npm not found"

setup; fake "$bin" xcode-select 'exit 2'; run
expect "Xcode tools missing" 1 "xcode-select --install"

setup; fake "$bin" uname 'echo Linux'; run
expect "not macOS" 1 "only be built on macOS"

setup; rm "$bin/node" "$bin/cargo" "$bin/rustc"; run
expect "reports every problem at once" 1 "2 problem(s)"

setup; fake "$bin" npm '[ "$1" = --version ] || [ "$1" = install ] || exit 7'; run
expect "a failed build fails the script" 7 "Building DialedIn"

exit $failed
