#!/usr/bin/env bash
# The llvm-profdata of the toolchain rust-toolchain.toml pins (its llvm-tools component, the one cargo-llvm-cov uses):
# `scripts/ci/llvm-profdata.sh merge -sparse ...`. The rust gate (.github/workflows/rust.yml) merges each test
# partition's raw profiles with it, then the partitions' merged profiles.
set -euo pipefail
host="$(rustc -vV | sed -n 's/^host: //p')"
exec "$(rustc --print sysroot)/lib/rustlib/$host/bin/llvm-profdata" "$@"
