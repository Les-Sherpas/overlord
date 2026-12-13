# Sourced by every step of .github/workflows/release.yml and main.yml (macos-15 runners). These workflows run unchanged
# on any macos-15 runner, so they read and write nothing outside the
# workflow's own $HOME, which the runner makes fresh for each job: the rustup toolchain, cargo's registry, the
# pinned tools and target/ are fetched and built by each run, checked against rust-toolchain.toml's pin, the pinned
# checksums and Cargo.lock. Nothing an earlier workflow wrote is ever used.
export MACOS_CACHE="$HOME/cache"
export RUSTUP_HOME="$MACOS_CACHE/rustup"
export CARGO_HOME="$MACOS_CACHE/cargo"
export CARGO_TARGET_DIR="$MACOS_CACHE/target"
export PATH="$CARGO_HOME/bin:$MACOS_CACHE/bin:$PATH"
mkdir -p "$RUSTUP_HOME" "$CARGO_HOME" "$MACOS_CACHE/bin"
