#!/usr/bin/env bash
# The tools a gate builds with, installed once into $CI_CACHE_ROOT and carried between runs by actions/cache:
# `scripts/ci/linux-tools.sh rust|web`.
# rust: the toolchain rust-toolchain.toml pins (the runner's rustup installs it from the checkout), just,
#   cargo-nextest, cargo-llvm-cov, cargo-deny, bun, oasdiff, and the root bun install and cargo fetch.
# web: just and bun (node comes from the workflow's setup-node step, vitest's fork pool needs it).
#
# Every download is checksummed: the sha256 pins are of the exact artifacts these lines fetch, so a changed upstream
# fails the gate instead of silently shipping new bytes. packaging/pins.lock pins the macOS bun the runtime ships;
# this Linux gate takes the same version.
set -euo pipefail
kind=${1:?usage: linux-tools.sh rust|web}
. "$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/linux-env-$kind.sh"
bin="$CI_CACHE_ROOT/bin"
mkdir -p "$bin" "$BUN_INSTALL_CACHE_DIR"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

JUST=1.40.0
JUST_SHA256=181b91d0ceebe8a57723fb648ed2ce1a44d849438ce2e658339df4f8db5f1263
CARGO_LLVM_COV=0.9.2
CARGO_LLVM_COV_SHA256=8d863ab2df1fb53d4f41052b3fa4627ac003d00c46a6388ce037d17472c504ef
NEXTEST=0.9.152
NEXTEST_SHA256=d039b43c3e0958441b6ad0a39c8884d018b3d2e8fb9928f209074b1100b5e17a
BUN=1.4.4
BUN_SHA256=bf8ccbfb2b0b80159e0f9a6d15c55317add8077534dbc6130a3edb52fccb395c
CARGO_DENY=0.22.3
CARGO_DENY_SHA256=f035cdae94653ba549241b4ef9e442b35649e9f7f5c1ee462381571763a9ff8c
OASDIFF=1.41.0
OASDIFF_SHA256=96365453163118e6503eb71742643d9ee67f91aedbaadd1a1ce9c6213e3b71c7

pinned_bun="$(awk '$1 == "binary" && $2 == "bun" { print $3 }' packaging/pins.lock)"
[ "$pinned_bun" = "$BUN" ] || { echo "FATAL: packaging/pins.lock pins bun $pinned_bun, linux-tools.sh installs $BUN: add its linux sha256" >&2; exit 1; }

have() { [ -f "$bin/.$1-$2" ]; }
mark() { touch "$bin/.$1-$2"; }
fetch() { # fetch <url> <sha256> <file>
  curl -fsSLo "$3" "$1"
  echo "$2  $3" | sha256sum --check --strict
}

if ! have just "$JUST"; then
  fetch "https://github.com/casey/just/releases/download/$JUST/just-$JUST-x86_64-unknown-linux-musl.tar.gz" \
    "$JUST_SHA256" "$tmp/just.tgz"
  tar -xzC "$bin" -f "$tmp/just.tgz" just
  mark just "$JUST"
fi

if ! have bun "$BUN"; then
  fetch "https://github.com/oven-sh/bun/releases/download/bun-v$BUN/bun-linux-x64.zip" "$BUN_SHA256" "$tmp/bun.zip"
  unzip -q -o "$tmp/bun.zip" -d "$tmp"
  install -m 0755 "$tmp"/bun-linux-x64/bun "$bin/bun"
  ln -sf bun "$bin/bunx"
  mark bun "$BUN"
fi

if [ "$kind" = web ]; then
  just --version; bun --version; node --version
  exit 0
fi

if ! have cargo-llvm-cov "$CARGO_LLVM_COV"; then
  fetch "https://github.com/taiki-e/cargo-llvm-cov/releases/download/v$CARGO_LLVM_COV/cargo-llvm-cov-x86_64-unknown-linux-musl.tar.gz" \
    "$CARGO_LLVM_COV_SHA256" "$tmp/llvm-cov.tgz"
  tar -xzC "$bin" -f "$tmp/llvm-cov.tgz" cargo-llvm-cov
  mark cargo-llvm-cov "$CARGO_LLVM_COV"
fi

if ! have cargo-nextest "$NEXTEST"; then
  fetch "https://github.com/nextest-rs/nextest/releases/download/cargo-nextest-$NEXTEST/cargo-nextest-$NEXTEST-x86_64-unknown-linux-gnu.tar.gz" \
    "$NEXTEST_SHA256" "$tmp/nextest.tgz"
  tar -xzC "$bin" -f "$tmp/nextest.tgz" cargo-nextest
  mark cargo-nextest "$NEXTEST"
fi

if ! have cargo-deny "$CARGO_DENY"; then
  fetch "https://github.com/EmbarkStudios/cargo-deny/releases/download/$CARGO_DENY/cargo-deny-$CARGO_DENY-x86_64-unknown-linux-musl.tar.gz" \
    "$CARGO_DENY_SHA256" "$tmp/cargo-deny.tgz"
  tar -xzC "$bin" -f "$tmp/cargo-deny.tgz" --strip-components=1 "cargo-deny-$CARGO_DENY-x86_64-unknown-linux-musl/cargo-deny"
  mark cargo-deny "$CARGO_DENY"
fi

if ! have oasdiff "$OASDIFF"; then
  fetch "https://github.com/oasdiff/oasdiff/releases/download/v$OASDIFF/oasdiff_${OASDIFF}_linux_amd64.tar.gz" \
    "$OASDIFF_SHA256" "$tmp/oasdiff.tgz"
  tar -xzf "$tmp/oasdiff.tgz" -C "$bin" oasdiff
  mark oasdiff "$OASDIFF"
fi

# rust-toolchain.toml pins the exact toolchain and its components; this is a no-op once it is installed, and repairs
# a partial install a killed job left.
whole() { cargo --version && cargo clippy --version && cargo fmt --version && clippy-driver --version; } >/dev/null 2>&1
if ! whole; then
  rustup toolchain install
fi
rustup show active-toolchain
just --version; cargo nextest --version; cargo llvm-cov --version; cargo deny --version; bun --version; oasdiff --version
bun install --frozen-lockfile
# The registry is cached between runs: filled here, so the builds only read it.
cargo fetch --locked
