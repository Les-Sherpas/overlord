#!/usr/bin/env bash
# The tools a gate builds with, installed once into the cache volume: `linux-tools.sh rust|web`.
# rust: the toolchain rust-toolchain.toml pins, just, cargo-nextest, cargo-llvm-cov, bun, oasdiff, and the root bun install.
# web: just and bun (node comes from the step's image, vitest's fork pool needs it).
set -euo pipefail
kind=$1
. ".woodpecker/scripts/linux-env-$kind.sh"
bin="$CI_CACHE_ROOT/bin"
mkdir -p "$bin" "$BUN_INSTALL_CACHE_DIR"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

JUST=1.40.0
CARGO_LLVM_COV=0.9.2
BUN=1.4.4
BUN_SHA256=bf8ccbfb2b0b80159e0f9a6d15c55317add8077534dbc6130a3edb52fccb395c
OASDIFF=1.41.0
OASDIFF_SHA256=96365453163118e6503eb71742643d9ee67f91aedbaadd1a1ce9c6213e3b71c7

# packaging/pins.lock pins the macOS bun the runtime ships; this Linux gate takes the same version.
pinned_bun="$(awk '$1 == "binary" && $2 == "bun" { print $3 }' packaging/pins.lock)"
[ "$pinned_bun" = "$BUN" ] || { echo "FATAL: packaging/pins.lock pins bun $pinned_bun, linux-tools.sh installs $BUN: add its linux sha256" >&2; exit 1; }

have() { [ -f "$bin/.$1-$2" ]; }
mark() { touch "$bin/.$1-$2"; }

if ! have just "$JUST"; then
  curl -fsSL "https://github.com/casey/just/releases/download/$JUST/just-$JUST-x86_64-unknown-linux-musl.tar.gz" | tar -xzC "$bin" just
  mark just "$JUST"
fi

if ! have bun "$BUN"; then
  command -v unzip >/dev/null || { apt-get update -qq && apt-get install -y -qq unzip >/dev/null; }
  curl -fsSL -o "$tmp/bun.zip" "https://github.com/oven-sh/bun/releases/download/bun-v$BUN/bun-linux-x64.zip"
  echo "$BUN_SHA256  $tmp/bun.zip" | sha256sum -c -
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
  curl -fsSL "https://github.com/taiki-e/cargo-llvm-cov/releases/download/v$CARGO_LLVM_COV/cargo-llvm-cov-x86_64-unknown-linux-musl.tar.gz" | tar -xzC "$bin" cargo-llvm-cov
  mark cargo-llvm-cov "$CARGO_LLVM_COV"
fi

# nextest's own "latest" redirect, as taiki-e/install-action resolved it on the GitHub runners.
if [ ! -x "$bin/cargo-nextest" ]; then
  curl -fsSL https://get.nexte.st/latest/linux | tar -xzC "$bin"
fi

if ! have oasdiff "$OASDIFF"; then
  curl -fsSL -o "$tmp/oasdiff.tar.gz" "https://github.com/oasdiff/oasdiff/releases/download/v$OASDIFF/oasdiff_${OASDIFF}_linux_amd64.tar.gz"
  echo "$OASDIFF_SHA256  $tmp/oasdiff.tar.gz" | sha256sum -c -
  tar -xzf "$tmp/oasdiff.tar.gz" -C "$bin" oasdiff
  mark oasdiff "$OASDIFF"
fi

# The pinned toolchain lives in the volume: installed once, checked whole before use (a killed install leaves a partial one).
whole() { cargo --version && cargo clippy --version && cargo fmt --version && clippy-driver --version; } >/dev/null 2>&1
if ! whole; then
  toolchain="$(sed -n 's/^channel = "\(.*\)"$/\1/p' rust-toolchain.toml)"
  rustup toolchain uninstall "$toolchain" >/dev/null 2>&1 || true
  rustup toolchain install
fi
rustup show active-toolchain
just --version; cargo nextest --version; cargo llvm-cov --version; bun --version; oasdiff --version
bun install --frozen-lockfile
# The registry is shared by every run: filled here, under the step's lock, so the builds only read it.
cargo fetch --locked
