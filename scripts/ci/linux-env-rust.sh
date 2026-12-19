# Sourced by every Rust-gate step of .github/workflows/rust.yml (POSIX sh: the steps run under bash, which ignores
# arguments to `.`). The runner is a fresh VM, so nothing here cleans up after another run: the caches under
# $CI_CACHE_ROOT are carried between runs by the workflow's actions/cache step, and target/'s dependencies by
# Swatinem/rust-cache.
export CI_CACHE_ROOT="$HOME/.ci-cache/rust"
export PATH="$CI_CACHE_ROOT/bin:$PATH"
export BUN_INSTALL_CACHE_DIR="$CI_CACHE_ROOT/bun"
# The workspace crates always build from scratch (the cache keeps the dependencies only): incremental would only add
# its bookkeeping.
export CARGO_INCREMENTAL=0
export NEXTEST_NO_FAIL_FAST=1
export CARGO_PROFILE_DEV_DEBUG=line-tables-only
export CARGO_PROFILE_TEST_DEBUG=line-tables-only
