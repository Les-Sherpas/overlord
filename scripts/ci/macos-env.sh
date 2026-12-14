# Sourced by every step of .github/workflows/release.yml, main.yml and pr.yml (macos-15 runners). The rustup toolchain,
# cargo's registry, the pinned tools and target/ live under $HOME/cache, carried between runs by the workflow's
# actions/cache step and checked against rust-toolchain.toml's pin, the pinned checksums and Cargo.lock; a run still
# rebuilds whatever the cache does not carry, and one workflow never reads another's cache.
export MACOS_CACHE="$HOME/cache"
export RUSTUP_HOME="$MACOS_CACHE/rustup"
export CARGO_HOME="$MACOS_CACHE/cargo"
export CARGO_TARGET_DIR="$MACOS_CACHE/target"
export PATH="$CARGO_HOME/bin:$MACOS_CACHE/bin:$PATH"
mkdir -p "$RUSTUP_HOME" "$CARGO_HOME" "$MACOS_CACHE/bin"
