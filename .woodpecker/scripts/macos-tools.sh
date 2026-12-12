#!/usr/bin/env bash
# The tools a macOS workflow builds with, installed into $MACOS_CACHE (under the workflow's own $HOME): `macos-tools.sh rust|nextest|gh...`.
# rust: rustup (rustup-init, sha256-pinned), then the toolchain the checkout's rust-toolchain.toml pins (run in $TREE,
#   else the current directory: a release built from an old tag installs that tag's toolchain).
# nextest: cargo-nextest, pinned and sha256-checked. gh: the GitHub CLI, pinned and sha256-checked.
# Nothing here needs root or Homebrew: the agent's user cannot write to either.
set -euo pipefail
. "$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/macos-env.sh"

RUSTUP=1.28.2
RUSTUP_SHA256=20ef5516c31b1ac2290084199ba77dbbcaa1406c45c1d978ca68558ef5964ef5
NEXTEST=0.9.152
NEXTEST_SHA256=2fadf57df4243e691f088ee3bff4f4ab9af16da0c95a1db84b5cb1685e098a76
GH=2.106.0
GH_SHA256=22b2b723dfbc69b6022b1b08604ff51c0db5aa8b6774b4ced1a47b8413a995d6

bin="$MACOS_CACHE/bin"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

fetch() { # fetch <url> <sha256> <file>
  curl -fsSL -o "$3" "$1"
  echo "$2  $3" | shasum -a 256 -c -
}

install_rust() {
  if [ ! -x "$CARGO_HOME/bin/rustup" ]; then
    fetch "https://static.rust-lang.org/rustup/archive/$RUSTUP/aarch64-apple-darwin/rustup-init" "$RUSTUP_SHA256" "$tmp/rustup-init"
    chmod +x "$tmp/rustup-init"
    "$tmp/rustup-init" -y --no-modify-path --profile minimal --default-toolchain none
  fi
  # rust-toolchain.toml pins the exact toolchain and its components; this is a no-op once they are installed, and
  # repairs a partial install a killed run left.
  (cd "${TREE:-.}" && rustup toolchain install && rustup show active-toolchain && cargo --version)
}

install_nextest() {
  [ -f "$bin/.cargo-nextest-$NEXTEST" ] && return 0
  fetch "https://github.com/nextest-rs/nextest/releases/download/cargo-nextest-$NEXTEST/cargo-nextest-$NEXTEST-universal-apple-darwin.tar.gz" \
    "$NEXTEST_SHA256" "$tmp/nextest.tar.gz"
  tar -xzf "$tmp/nextest.tar.gz" -C "$bin" cargo-nextest
  touch "$bin/.cargo-nextest-$NEXTEST"
}

install_gh() {
  if [ ! -f "$bin/.gh-$GH" ]; then
    fetch "https://github.com/cli/cli/releases/download/v$GH/gh_${GH}_macOS_arm64.zip" "$GH_SHA256" "$tmp/gh.zip"
    unzip -q -o "$tmp/gh.zip" -d "$tmp"
    install -m 0755 "$tmp/gh_${GH}_macOS_arm64/bin/gh" "$bin/gh"
    touch "$bin/.gh-$GH"
  fi
  gh --version | head -1
}

[ $# -gt 0 ] || { echo "usage: macos-tools.sh rust|nextest|gh..." >&2; exit 2; }
for tool in "$@"; do
  case $tool in
    rust) install_rust ;;
    nextest) install_nextest ;;
    gh) install_gh ;;
    *) echo "macos-tools.sh: unknown tool '$tool'" >&2; exit 2 ;;
  esac
done
