#!/usr/bin/env bash
# usage: exchange.sh [--app agents|overlordd|ecluse] <code> [state-dir]
# Trades the one-time code of GitHub's App manifest flow for the App's id and private key and writes them to a state
# dir, 0600. --app agents (default, App les-sherpas-overlord-agents, sessions' tokens): github-app.json
# ({"app_id","slug"}) and github-app.pem. --app overlordd (overlordd's own App, registered as les-sherpas-overlord:
# GitHub reserves `overlord`): github-app-overlordd.json and github-app-overlordd.pem. Both in overlordd's state dir.
# --app ecluse (the merge queue's App, les-sherpas-ecluse): github-app.json and github-app.pem in écluse's state dir
# ($ECLUSE_STATE_DIR, else ~/.local/state/ecluse). Prints the id and slug only.
set -euo pipefail
app=agents
if [[ ${1:-} == --app ]]; then
  app=${2:?usage: exchange.sh [--app agents|overlordd|ecluse] <code> [state-dir]}
  shift 2
fi
default_state=${OVERLORD_STATE_DIR:-$HOME/.local/state/overlord}
case $app in
  agents) stem=github-app ;;
  overlordd) stem=github-app-overlordd ;;
  ecluse) stem=github-app default_state=${ECLUSE_STATE_DIR:-$HOME/.local/state/ecluse} ;;
  *) echo "--app is agents, overlordd or ecluse, not $app" >&2; exit 2 ;;
esac
code=${1:?usage: exchange.sh [--app agents|overlordd|ecluse] <code> [state-dir]}
state=${2:-$default_state}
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
jq -r .pem "$answer" >"$state/$stem.pem"
jq '{app_id: (.id | tostring), slug}' "$answer" >"$state/$stem.json"
echo "App $(jq -r .slug "$state/$stem.json") (id $(jq -r .app_id "$state/$stem.json")) written to $state/$stem.{json,pem}"
