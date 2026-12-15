#!/bin/bash
# `vault-helper.sh <out>`: compile the node's vault helper (docker/server/mac-node/overlord-mac-helper.swift, which a
# Mac's container node compiles on the Mac too) to <out> and sign it with the fixed identifier
# io.spare-cycles.overlord.vault-helper.
#
# With MACOS_SIGNING_P12 (base64 of a .p12) and MACOS_SIGNING_P12_PASSWORD set, developer-id-sign.sh signs it with the
# Les Sherpas Developer ID Application identity (team 2A799699M5) that .p12 holds. The designated requirement is then
# the identifier plus the team's Developer ID certificate. It stays the same from one build to the next, so the "Always
# Allow" a user gives the helper's login-keychain item survives upgrades (docs/specs/2026-12-06-privileged-access.md,
# D4). With both variables unset (pull requests, forks, dev builds), it signs ad hoc, and every build then has a new
# identity; release.yml refuses to run it so.
#
# The release workflow runs it in a step of its own: the secrets never reach the build's third-party code (bun
# postinstalls, build.rs). build.sh then ships the result (`--vault-helper`).
#
# Bash 3.2 (macOS's /bin/bash).
set -euo pipefail

[ $# = 1 ] || { echo "usage: vault-helper.sh <out>" >&2; exit 2; }
out=$1
identifier=io.spare-cycles.overlord.vault-helper
source=$(cd "$(dirname "$0")/../../docker/server/mac-node" && pwd)/overlord-mac-helper.swift

p12=${MACOS_SIGNING_P12:-}
p12_password=${MACOS_SIGNING_P12_PASSWORD:-}
if [ -n "$p12" ] && [ -z "$p12_password" ]; then
  echo "vault-helper: MACOS_SIGNING_P12 is set but MACOS_SIGNING_P12_PASSWORD is empty" >&2
  exit 1
fi
if [ -z "$p12" ] && [ -n "$p12_password" ]; then
  echo "vault-helper: MACOS_SIGNING_P12_PASSWORD is set but MACOS_SIGNING_P12 is empty" >&2
  exit 1
fi

swiftc -O -o "$out" "$source"

if [ -z "$p12" ]; then
  echo "vault-helper: no MACOS_SIGNING_P12: signed ad hoc, a new code identity at every build" >&2
  codesign --force --sign - --identifier "$identifier" "$out"
  codesign --verify --strict "$out"
  exit 0
fi

"$(dirname "$0")/developer-id-sign.sh" "$identifier" "$out"
