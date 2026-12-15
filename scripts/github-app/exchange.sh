#!/usr/bin/env bash
# usage: exchange.sh <code> [state-dir]
# Trades the one-time code of GitHub's App manifest flow for the App's id and private key and writes them to the
# overlordd state dir, 0600: github-app.json ({"app_id","slug"}) and github-app.pem. Prints the id and slug only.
set -euo pipefail
code=${1:?usage: exchange.sh <code> [state-dir]}
state=${2:-${OVERLORD_STATE_DIR:-$HOME/.local/state/overlord}}
[[ $code =~ ^[0-9a-f]{20,64}$ ]] || { echo "code is not a manifest code" >&2; exit 2; }
[[ -d $state ]] || { echo "no state dir $state" >&2; exit 2; }
umask 077
answer=$(mktemp "$state/.github-app.XXXXXX")
trap 'rm -f "$answer"' EXIT
status=$(curl -sS -o "$answer" -w '%{http_code}' -X POST -H 'Accept: application/vnd.github+json' \
  "https://api.github.com/app-manifests/$code/conversions")
[[ $status == 201 ]] || { echo "GitHub answered $status: $(jq -r '.message // "no message"' "$answer")" >&2; exit 1; }
jq -e '.id and .slug and (.pem | startswith("-----BEGIN"))' "$answer" >/dev/null \
  || { echo "GitHub's answer has no id, slug or pem" >&2; exit 1; }
jq -r .pem "$answer" >"$state/github-app.pem"
jq '{app_id: (.id | tostring), slug}' "$answer" >"$state/github-app.json"
echo "App $(jq -r .slug "$state/github-app.json") (id $(jq -r .app_id "$state/github-app.json")) written to $state"
