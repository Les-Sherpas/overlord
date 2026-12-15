#!/bin/bash
# `vault-helper.sh <out>`: compile the node's vault helper (packaging/macos/vault-helper/main.swift) to <out> and sign it
# with the fixed identifier io.spare-cycles.overlord.vault-helper.
#
# With MACOS_SIGNING_P12 (base64 of a .p12) and MACOS_SIGNING_P12_PASSWORD set, it signs with the Les Sherpas
# Developer ID Application identity (team 2A799699M5) that .p12 holds: hardened runtime, secure timestamp. The
# designated requirement is then the identifier plus the team's Developer ID certificate. It stays the same from one
# build to the next, so the "Always Allow" a user gives the helper's login-keychain item survives upgrades
# (docs/specs/2026-12-06-privileged-access.md, D4). The identity goes into a throwaway keychain, put on the user's
# search list only while codesign runs (trustd builds the chain through it). The script restores the list and deletes
# the keychain on exit. It refuses an identity of another team. With both variables unset (pull requests, forks,
# dev builds), it signs ad hoc, and every build then has a new identity.
#
# The release workflow runs it in a step of its own: the secrets never reach the build's third-party code (bun
# postinstalls, build.rs). build.sh then ships the result (`--vault-helper`).
#
# Bash 3.2 (macOS's /bin/bash).
set -euo pipefail

[ $# = 1 ] || { echo "usage: vault-helper.sh <out>" >&2; exit 2; }
out=$1
identifier=io.spare-cycles.overlord.vault-helper
team=2A799699M5
source=$(cd "$(dirname "$0")/../macos/vault-helper" && pwd)/main.swift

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

work=$(mktemp -d "${TMPDIR:-/tmp}/overlord-vault-helper.XXXXXX")
completed=
keychain=$work/signing.keychain-db
saved_list=()
while IFS= read -r line; do
  line="${line#"${line%%[![:space:]]*}"}"
  saved_list+=("${line//\"/}")
done < <(security list-keychains -d user)
cleanup() {
  security list-keychains -d user -s ${saved_list[@]+"${saved_list[@]}"} || true
  security delete-keychain "$keychain" 2>/dev/null || true
  rm -rf "$work"
}
# Bash 3.2 exits with the trap's status when `set -u` aborts the script, so only reaching the last line is success.
trap 'cleanup; [ "$completed" = 1 ] || exit 1' EXIT

# A Developer ID certificate only validates with Apple's Developer ID G2 intermediate, which a fresh macOS without
# Xcode may lack; pinned by SHA-256 (the digest oh-my-pi's import-signing-identity.sh pins).
curl -fsSL --retry 3 -o "$work/DeveloperIDG2CA.cer" https://www.apple.com/certificateauthority/DeveloperIDG2CA.cer
echo "f16cd3c54c7f83cea4bf1a3e6a0819c8aaa8e4a1528fd144715f350643d2df3a  $work/DeveloperIDG2CA.cer" | shasum -a 256 -c - >/dev/null

keychain_password=$(uuidgen)
security create-keychain -p "$keychain_password" "$keychain"
security set-keychain-settings -lut 3600 "$keychain"
security unlock-keychain -p "$keychain_password" "$keychain"
(umask 077 && printf '%s' "$p12" | base64 --decode >"$work/identity.p12")
# `security import` takes the passphrase on its command line only. -x: the private key cannot be exported again.
security import "$work/identity.p12" -f pkcs12 -x -k "$keychain" -P "$p12_password" -T /usr/bin/codesign >/dev/null
rm -f "$work/identity.p12"
if ! imported=$(security import "$work/DeveloperIDG2CA.cer" -f x509 -k "$keychain" 2>&1); then
  case $imported in *"already exists"*) ;; *) echo "$imported" >&2; exit 1 ;; esac
fi
# Lets codesign use the key without a GUI prompt nobody can answer on a runner.
security set-key-partition-list -S apple-tool:,apple:,codesign: -s -k "$keychain_password" "$keychain" >/dev/null
mkdir -p "$HOME/Library/Preferences"
security list-keychains -d user -s "$keychain" ${saved_list[@]+"${saved_list[@]}"}

# `  1) <SHA-1> "Developer ID Application: Les Sherpas (2A799699M5)"`: Apple ends the name with the team in parentheses.
matches=$(security find-identity -v -p codesigning "$keychain" \
  | sed -nE 's/^ *[0-9]+\) ([0-9A-F]{40}) "(Developer ID Application: .*)"$/\1 \2/p')
if [ "$(grep -c . <<<"$matches")" != 1 ]; then
  security find-identity -p codesigning "$keychain" >&2 || true
  echo "vault-helper: MACOS_SIGNING_P12 must hold exactly one valid Developer ID Application identity; found the above" >&2
  exit 1
fi
sha=${matches%% *}
name=${matches#* }
case $name in
  *"($team)") ;;
  *) echo "vault-helper: \"$name\" is not of team $team: the helper's designated requirement would change" >&2; exit 1 ;;
esac
echo "vault-helper: signing with \"$name\"" >&2

codesign --force --keychain "$keychain" --sign "$sha" --identifier "$identifier" --options runtime --timestamp "$out"
codesign --verify --strict "$out"
details=$(codesign -dv --requirements - "$out" 2>&1)
echo "$details" >&2
grep -qx "Identifier=$identifier" <<<"$details" || { echo "vault-helper: signed, but not as $identifier" >&2; exit 1; }
grep -qx "TeamIdentifier=$team" <<<"$details" || { echo "vault-helper: signed, but not by team $team" >&2; exit 1; }
completed=1
