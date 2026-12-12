# Sourced by every step of linux-rust.yaml: `. .woodpecker/scripts/linux-env-rust.sh` (POSIX sh: the steps run under dash, which
# ignores arguments to `.`). The cache root is on the overlord-ci-cache volume, which the agent keeps between runs.
export CI_CACHE_ROOT=/cache/rust
export PATH="$CI_CACHE_ROOT/bin:$PATH"
export BUN_INSTALL_CACHE_DIR="$CI_CACHE_ROOT/bun"
export CARGO_HOME="$CI_CACHE_ROOT/cargo"
export RUSTUP_HOME="$CI_CACHE_ROOT/rustup"
# Each run builds in its own target/ (linux-target-rust.sh claims a warm one from the pool), so runs never share one.
# The workspace path is the same on every run, so cargo's fingerprints and incremental state stay valid.
export CI_TARGET_POOL="$CI_CACHE_ROOT/pool"
export CI_RUN_ROOT="$CI_CACHE_ROOT/runs/$CI_PIPELINE_NUMBER"
export CARGO_TARGET_DIR="$CI_RUN_ROOT/target"
export CARGO_INCREMENTAL=1
export NEXTEST_NO_FAIL_FAST=1
export CARGO_PROFILE_DEV_DEBUG=line-tables-only
export CARGO_PROFILE_TEST_DEBUG=line-tables-only
export CARGO_BUILD_JOBS=4
export RUSTC_WORKSPACE_WRAPPER=clippy-driver

# HOME too is the run's own: two runs' tests never see each other's files.
export HOME="$CI_RUN_ROOT/home"
