# Sourced by every step of .github/workflows/release.yml's macos job (a macos-15 runner). The rustup toolchain,
# cargo's registry, the pinned tools and target/ live under $HOME/cache, which the release builds from nothing: no
# cache step restores it.
export MACOS_CACHE="$HOME/cache"
export RUSTUP_HOME="$MACOS_CACHE/rustup"
export CARGO_HOME="$MACOS_CACHE/cargo"
export CARGO_TARGET_DIR="$MACOS_CACHE/target"
export PATH="$CARGO_HOME/bin:$MACOS_CACHE/bin:$PATH"
mkdir -p "$RUSTUP_HOME" "$CARGO_HOME" "$MACOS_CACHE/bin"
