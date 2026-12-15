#!/bin/bash
# `build-app.sh <out-dir>`: assemble <out-dir>/Overlord.app (its Mach-O main executable, crates/overlord-app, which
# also verifies a release's signature for the installer before any of the release's code runs; Info.plist; and
# under Resources the launcher script it execs, the icon, the installer, the uninstaller and the cask's
# runtime upgrade), sign it ad hoc and verify the signature. The main executable must be Mach-O: LaunchServices refuses
# to launch a bundle whose executable is a script (-10669 on macOS 26). No --deep: the bundle holds no nested code.
# Prints only the app's path on stdout: cargo and codesign report on stderr.
set -euo pipefail

[ $# = 1 ] || { echo "usage: build-app.sh <out-dir>" >&2; exit 2; }
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../.." && pwd)
mkdir -p "$1"
app=$(cd "$1" && pwd)/Overlord.app

rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$here/app/Info.plist" "$app/Contents/Info.plist"
# arm64 only, as the cask is. A relative CARGO_TARGET_DIR is cargo's, relative to the repo it runs in.
(cd "$repo" && cargo build --locked --release --target aarch64-apple-darwin -p overlord-app)
install -m 0755 "$(cd "$repo" && cd "${CARGO_TARGET_DIR:-target}" && pwd)/aarch64-apple-darwin/release/overlord-app" \
  "$app/Contents/MacOS/Overlord"
install -m 0755 "$here/app/launcher.sh" "$app/Contents/Resources/launcher.sh"
install -m 0755 "$here/install" "$app/Contents/Resources/install"
install -m 0755 "$here/core-app" "$app/Contents/Resources/core-app"
install -m 0644 "$here/../pins.lock" "$app/Contents/Resources/pins.lock"
install -m 0755 "$here/uninstall" "$app/Contents/Resources/uninstall"
install -m 0755 "$here/upgrade" "$app/Contents/Resources/upgrade"
cp "$here/app/AppIcon.icns" "$app/Contents/Resources/AppIcon.icns"

codesign --force --sign - "$app"
codesign --verify --strict "$app"
echo "$app"
