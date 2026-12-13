# Sourced by every Rust-gate step of .github/workflows/pr.yml and main.yml (POSIX sh: the steps run under bash, which
# ignores arguments to `.`). The runner is a fresh VM, so nothing here cleans up after another run: the caches under
# $CI_CACHE_ROOT are carried between runs by the workflow's actions/cache step, and target/ is the checkout's own.
export CI_CACHE_ROOT="$HOME/.ci-cache/rust"
export PATH="$CI_CACHE_ROOT/bin:$PATH"
export BUN_INSTALL_CACHE_DIR="$CI_CACHE_ROOT/bun"
export CARGO_INCREMENTAL=1
export NEXTEST_NO_FAIL_FAST=1
export CARGO_PROFILE_DEV_DEBUG=line-tables-only
export CARGO_PROFILE_TEST_DEBUG=line-tables-only
# Every workspace crate is linted in the build pass itself: a warning is an error there, so clippy-driver rides along.
export RUSTC_WORKSPACE_WRAPPER=clippy-driver
