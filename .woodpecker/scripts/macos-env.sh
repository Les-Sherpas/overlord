# Sourced by every step of macos-release.yaml and macos-rust.yaml (bash, local backend). These workflows run unchanged
# on any darwin/arm64 `local` agent, the host Mac or an ephemeral VM, so they read and write nothing outside the
# workflow's own $HOME, which the agent makes fresh for each workflow: the rustup toolchain, cargo's registry, the
# pinned tools and target/ are fetched and built by each run, checked against rust-toolchain.toml's pin, the pinned
# checksums and Cargo.lock. Nothing an earlier workflow wrote is ever used.
export MACOS_CACHE="$HOME/cache"
export RUSTUP_HOME="$MACOS_CACHE/rustup"
export CARGO_HOME="$MACOS_CACHE/cargo"
export CARGO_TARGET_DIR="$MACOS_CACHE/target"
export PATH="$CARGO_HOME/bin:$MACOS_CACHE/bin:$PATH"
mkdir -p "$RUSTUP_HOME" "$CARGO_HOME" "$MACOS_CACHE/bin"
