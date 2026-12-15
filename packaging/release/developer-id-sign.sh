#!/bin/bash
# `developer-id-sign.sh <identifier> <path>`: sign <path> (a Mach-O or an .app bundle) as <identifier> with the Les
# Sherpas Developer ID Application identity (team 2A799699M5) that MACOS_SIGNING_P12 (base64 of a .p12) and
# MACOS_SIGNING_P12_PASSWORD hold: hardened runtime and secure timestamp, which notarisation requires. It never falls
# back to ad hoc: an empty secret, an identity of another team, or a signature that does not verify fails it.
#
# The identity goes into a throwaway keychain, put on the user's search list only while codesign runs (trustd builds
# the chain through it); the script restores the list and deletes the keychain on exit. The release workflow runs it
# only in steps that run no third-party code.
#
# Bash 3.2 (macOS's /bin/bash).
set -euo pipefail

[ $# = 2 ] || { echo "usage: developer-id-sign.sh <identifier> <path>" >&2; exit 2; }
identifier=$1
target=$2
team=2A799699M5

p12=${MACOS_SIGNING_P12:-}
p12_password=${MACOS_SIGNING_P12_PASSWORD:-}
[ -n "$p12" ] || { echo "developer-id-sign: MACOS_SIGNING_P12 is empty: nothing is signed ad hoc here" >&2; exit 1; }
[ -n "$p12_password" ] || { echo "developer-id-sign: MACOS_SIGNING_P12_PASSWORD is empty" >&2; exit 1; }
[ -e "$target" ] || { echo "developer-id-sign: no $target" >&2; exit 1; }

work=$(mktemp -d "${TMPDIR:-/tmp}/overlord-developer-id.XXXXXX")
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
  echo "developer-id-sign: MACOS_SIGNING_P12 must hold exactly one valid Developer ID Application identity; found the above" >&2
  exit 1
fi
sha=${matches%% *}
name=${matches#* }
case $name in
  *"($team)") ;;
  *) echo "developer-id-sign: \"$name\" is not of team $team: the designated requirement would change" >&2; exit 1 ;;
esac
echo "developer-id-sign: signing $target as $identifier with \"$name\"" >&2

codesign --force --keychain "$keychain" --sign "$sha" --identifier "$identifier" --options runtime --timestamp "$target"
codesign --verify --strict "$target"
details=$(codesign -dv --requirements - "$target" 2>&1)
echo "$details" >&2
grep -qx "Identifier=$identifier" <<<"$details" || { echo "developer-id-sign: signed, but not as $identifier" >&2; exit 1; }
grep -qx "TeamIdentifier=$team" <<<"$details" || { echo "developer-id-sign: signed, but not by team $team" >&2; exit 1; }
grep -q "flags=.*(runtime)" <<<"$details" || { echo "developer-id-sign: signed without the hardened runtime" >&2; exit 1; }
completed=1
