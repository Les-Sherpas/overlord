#!/bin/bash
# `notarize.sh <app>`: have Apple notarise <app> (already signed by developer-id-sign.sh) and staple the ticket to it,
# so Gatekeeper accepts it offline. Authenticates with an App Store Connect API key: MACOS_NOTARY_KEY (the .p8's PEM
# text), MACOS_NOTARY_KEY_ID and MACOS_NOTARY_ISSUER_ID. Any of them empty, a submission Apple does not accept (its
# log is printed), or a staple that does not validate fails it.
#
# Bash 3.2 (macOS's /bin/bash).
set -euo pipefail

[ $# = 1 ] || { echo "usage: notarize.sh <app>" >&2; exit 2; }
app=$1
[ -d "$app" ] || { echo "notarize: no app bundle $app" >&2; exit 1; }
for name in MACOS_NOTARY_KEY MACOS_NOTARY_KEY_ID MACOS_NOTARY_ISSUER_ID; do
  [ -n "${!name:-}" ] || { echo "notarize: $name is empty: a release is never shipped unnotarised" >&2; exit 1; }
done

work=$(mktemp -d "${TMPDIR:-/tmp}/overlord-notarize.XXXXXX")
trap 'rm -rf "$work"' EXIT
key=$work/AuthKey.p8
(umask 077 && printf '%s\n' "$MACOS_NOTARY_KEY" >"$key")
auth=(--key "$key" --key-id "$MACOS_NOTARY_KEY_ID" --issuer "$MACOS_NOTARY_ISSUER_ID")

ditto -c -k --keepParent "$app" "$work/submission.zip"
xcrun notarytool submit "$work/submission.zip" "${auth[@]}" --wait --timeout 30m --output-format json >"$work/result.json"
cat "$work/result.json"
id=$(plutil -extract id raw "$work/result.json")
status=$(plutil -extract status raw "$work/result.json")
if [ "$status" != Accepted ]; then
  xcrun notarytool log "$id" "${auth[@]}" >&2 || true
  echo "notarize: Apple answered $status for submission $id" >&2
  exit 1
fi
xcrun stapler staple "$app"
xcrun stapler validate "$app"
