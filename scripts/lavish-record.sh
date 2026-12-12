#!/usr/bin/env bash
# Records what the installed lavish-axi answers to the calls the adapter makes (crates/overlord/src/lavish/adapter.rs),
# normalised so a re-record shows only what lavish changed, into crates/overlord/tests/fixtures/lavish/<version>/.
#   scripts/lavish-record.sh [<path to lavish's cli.mjs>]
# The default is the file `<root>/bin/lavish-axi` links to. Runs a throwaway server on a free loopback port with a
# temporary state dir, the way overlordd starts one, and stops it.
set -euo pipefail

repo=$(cd "$(dirname "$0")/.." && pwd)
root="${OVERLORD_ROOT:-$HOME/.local/share/overlord}"
cli="${1:-$root/bin/lavish-axi}"
cli=$(cd "$(dirname "$cli")" && pwd -P)/$(basename "$cli")
if [ -x "$root/bin/node" ]; then node="$root/bin/node"; else node=$(command -v node); fi
version=$("$node" "$cli" --version)
out="$repo/crates/overlord/tests/fixtures/lavish/$version"
mkdir -p "$out"

tmp=$(mktemp -d)
pid=""
trap '[ -n "$pid" ] && kill "$pid" 2>/dev/null; rm -rf "$tmp"' EXIT
mkdir -p "$tmp/state" "$tmp/art/.lavish/demo"
cat > "$tmp/art/.lavish/demo/index.html" <<'HTML'
<!doctype html>
<html data-theme="overlord"><head><meta charset="utf-8"><title>Billing options</title></head>
<body><h1>Billing options</h1><p>Hello <b>world</b></p>
<form data-lavish-question><button type="button" onclick="window.lavish && window.lavish.queuePrompt && window.lavish.queuePrompt({prompt:'x',text:'y'})">go</button></form>
<img src="pic.svg"></body></html>
HTML
echo '<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><rect width="10" height="10"/></svg>' > "$tmp/art/.lavish/demo/pic.svg"

port=$("$node" -e 'const s=require("net").createServer().listen(0,"127.0.0.1",()=>{console.log(s.address().port);s.close()})')
base="http://127.0.0.1:$port"
env -i HOME="$HOME" PATH="$PATH" LAVISH_AXI_HOST=127.0.0.1 LAVISH_AXI_STATE_DIR="$tmp/state" \
  LAVISH_AXI_NO_OPEN=1 LAVISH_AXI_TELEMETRY=0 "$node" "$cli" server --port "$port" > "$tmp/server.log" 2>&1 &
pid=$!
for _ in $(seq 1 100); do curl -fsS "$base/health" > /dev/null 2>&1 && break; sleep 0.1; done

curl -fsS "$base/health" | jq -S '.state_id="<state_id>" | .process_id="<process_id>" | .state_dir="<state_dir>"' > "$out/health.json"
file="$(cd "$tmp/art/.lavish/demo" && pwd -P)/index.html"
sessions=$(curl -fsS -X POST -H 'content-type: application/json' -d "{\"file\":\"$file\",\"reopen\":true}" "$base/api/sessions")
key=$(jq -r .key <<<"$sessions")
jq -S '.key="<key>" | .file="<file>" | .url="<url>"' <<<"$sessions" > "$out/sessions.json"
handoff=$(curl -fsS -X POST -H "Origin: $base" "$base/api/$key/chrome-loads/begin")
jq -S '.chrome_load_token="<token>"' <<<"$handoff" > "$out/chrome-loads-begin.json"
chrome=$(jq -r .chrome_load_token <<<"$handoff")
load=$(curl -fsS -X POST -H 'content-type: application/json' \
  -d "{\"request_id\":\"r1\",\"request_sequence\":1,\"chrome_load_token\":\"$chrome\"}" "$base/api/$key/artifact-loads/begin")
jq -S '.artifact_load_token="<token>"' <<<"$load" > "$out/artifact-loads-begin.json"
token=$(jq -r .artifact_load_token <<<"$load")
revision=$(jq -r .artifact_revision <<<"$load")
curl -fsS -D "$tmp/page.headers" "$base/artifact/$key/index.html?artifact_load_token=$token&artifact_revision=$revision" \
  | sed -e "s/key=$key/key=<key>/" -e "s/artifact_load_token=$token/artifact_load_token=<token>/" > "$out/artifact-page.html"
grep -i '^content-security-policy:' "$tmp/page.headers" | tr -d '\r' | sed 's/^[^:]*: //' > "$out/artifact-page.csp"
curl -fsS "$base/sdk.js?key=$key&artifact_revision=$revision&artifact_load_token=$token" \
  | grep -o 'lavish:[A-Za-z]*' | sort -u | jq -R . | jq -s . > "$out/sdk-message-types.json"
echo "recorded lavish-axi $version into $out"
