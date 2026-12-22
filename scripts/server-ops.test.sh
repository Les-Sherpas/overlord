#!/usr/bin/env bash
# Run with bash scripts/server-ops.test.sh; no containers, host accounts or live services.
set -euo pipefail
repo=$(cd -- "$(dirname -- "$0")/.." && pwd)
server=$repo/docker/server
scratch=$(mktemp -d)
trap 'rm -rf -- "$scratch"' EXIT
failures=0
fail() { printf '%s\n' "$*" >&2; failures=$((failures + 1)); }

# The benchmark calls the timer in a shell conditional to render a failed test in the table.
timed_source=$(sed -n '/^timed()/,/^results=/{ /^results=/!p; }' "$server/bench")
if ! bash -c '
  eval "$1"
  side() { return 7; }
  date() { echo 3.0; }
  status=0
  output=$(timed native test) || status=$?
  [[ $status == 7 && -z $output && $(timed native test || echo failed) == failed ]]
' _ "$timed_source"; then
  fail 'bench: failed measure did not propagate its exit status without printing a duration'
fi

# Execute the actual setup section and seeder against a temporary Vigie and a failing-then-working key tool.
H=$scratch/home
S=$H/.local/state/overlord
lib=$scratch/lib
vconfig=$H/.config/vigie
mkdir -p "$H/.local/state/vigie" "$H/.local/share/overlord/agent" "$H/.config/sops/age" "$lib" "$scratch/bin"
: >"$H/.config/sops/age/keys.txt"
cat >"$scratch/bin/vigie" <<'EOF'
#!/usr/bin/env bash
[[ $* == init && ! -e $H/.config/vigie/vigie.json ]] || exit 90
mkdir -p "$H/.config/vigie"
printf '%s\n' '{"age":{"recipient":"age1a83ee8atea5gq7mu7mjvjazwnyuy26aejtcfm37ffayepkzjkamstur93z"}}' >"$H/.config/vigie/vigie.json"
: >"$H/.local/state/vigie/vigie.db"
EOF
printf '%s\n' '{"mcpServers":{"slack":{"url":"https://example.invalid"}}}' >"$H/.local/share/overlord/agent/mcp.json"
ln -s "$server/vigie-seed.py" "$lib/vigie-seed.py"
printf 'raise SystemExit(0)\n' >"$lib/vigie-pair.py"
cat >"$scratch/bin/age-keygen" <<'EOF'
#!/usr/bin/env bash
if [[ $1 != -y || ! -f $2 ]]; then exit 90; fi
if [[ $AGE_READY != yes ]]; then exit 7; fi
printf 'fixture-recipient\n'
EOF
chmod +x "$scratch/bin/age-keygen" "$scratch/bin/vigie"
sed -n '/^# --- Vigie /,$p' "$server/setup" | sed "s|/usr/local/bin/vigie|$scratch/bin/vigie|g" >"$scratch/vigie-setup"
as_overlord() { "$@"; }
say() { printf '%s\n' "$*"; }
sync() { [[ $1 == -f && $2 == "$H/.config/vigie/"* && -e $2 ]]; }
export -f as_overlord say sync
export H S lib VIGIE_ENABLED=1 VIGIE_INIT=1
if PATH="$scratch/bin:$PATH" AGE_READY=no bash -euo pipefail "$scratch/vigie-setup" >"$scratch/seed.out" 2>&1; then
  fail 'Vigie setup: reported success when age recipient derivation failed'
fi
if [[ -e $vconfig/mcp.json || ! -e $H/.local/state/vigie/vigie.db ]]; then
  fail 'Vigie setup: did not reach age derivation after init or published MCP settings before it succeeded'
fi
cp -- "$vconfig/.overlord-age-seed.pending" "$scratch/pending-age"
# The fresh init must finish on retry even if MCP was configured in the meantime.
printf '%s\n' '{"mcpServers":{"managed":{"url":"https://example.invalid"}}}' >"$scratch/managed.json"
cp "$scratch/managed.json" "$vconfig/mcp.json"
PATH="$scratch/bin:$PATH" AGE_READY=yes bash -euo pipefail "$scratch/vigie-setup"
if ! cmp -s "$scratch/managed.json" "$vconfig/mcp.json" || ! python3 -c '
import json, sys
with open(sys.argv[1], encoding="utf-8") as settings:
    sys.exit(json.load(settings)["age"]["recipient"] != "fixture-recipient")
' "$vconfig/vigie.json"; then
  fail 'Vigie setup: retry did not initialize the recipient while preserving managed MCP config'
fi
printf '%s\n' '{"age":{"recipient":"operator-recipient","identity":"/fixture/identity"}}' >"$scratch/operator.json"
cp "$scratch/operator.json" "$vconfig/vigie.json"
mv -- "$H/.local/state/vigie/vigie.db" "$scratch/vigie.db"
if PATH="$scratch/bin:$PATH" AGE_READY=yes bash -euo pipefail "$scratch/vigie-setup" >"$scratch/seed.out" 2>&1; then
  fail 'Vigie setup: reported a fresh init over an existing configuration'
fi
mv -- "$scratch/vigie.db" "$H/.local/state/vigie/vigie.db"
PATH="$scratch/bin:$PATH" AGE_READY=yes bash -euo pipefail "$scratch/vigie-setup"
if ! cmp -s "$scratch/operator.json" "$vconfig/vigie.json" || ! cmp -s "$scratch/managed.json" "$vconfig/mcp.json"; then
  fail 'Vigie setup: overwrote settings on an established installation'
fi
rm -- "$vconfig/mcp.json"
mv -- "$H/.local/share/overlord/agent/mcp.json" "$scratch/host-mcp.json"
if ! PATH="$scratch/bin:$PATH" AGE_READY=no bash -euo pipefail "$scratch/vigie-setup" >"$scratch/seed.out" 2>&1; then
  fail 'Vigie setup: could not skip age derivation while waiting for the MCP source'
fi
mv -- "$scratch/host-mcp.json" "$H/.local/share/overlord/agent/mcp.json"
if ! PATH="$scratch/bin:$PATH" AGE_READY=no bash -euo pipefail "$scratch/vigie-setup" >"$scratch/seed.out" 2>&1; then
  fail 'Vigie setup: could not skip age derivation once the MCP source arrived'
fi
if ! cmp -s "$scratch/operator.json" "$vconfig/vigie.json" || ! python3 -c '
import json, sys
with open(sys.argv[1], encoding="utf-8") as settings:
    sys.exit(json.load(settings)["mcpServers"]["slack"]["url"] != "https://example.invalid")
' "$vconfig/mcp.json"; then
  fail 'Vigie setup: did not seed MCP independently of an established recipient'
fi
mv -- "$scratch/pending-age" "$vconfig/.overlord-age-seed.pending"
if ! PATH="$scratch/bin:$PATH" AGE_READY=no bash -euo pipefail "$scratch/vigie-setup" >"$scratch/seed.out" 2>&1 ||
  ! cmp -s "$scratch/operator.json" "$vconfig/vigie.json"; then
  fail 'Vigie setup: overwrote the recipient supplied after an interrupted init'
fi
printf '%s\n' '{"age":{}}' >"$vconfig/vigie.json"
PATH="$scratch/bin:$PATH" AGE_READY=yes bash -euo pipefail "$scratch/vigie-setup"
if ! python3 -c '
import json, sys
with open(sys.argv[1], encoding="utf-8") as settings:
    sys.exit(json.load(settings)["age"]["recipient"] != "fixture-recipient")
' "$vconfig/vigie.json"; then
  fail 'Vigie setup: left an unset recipient uninitialized'
fi

# Model account IDs and traversal outcomes only; never run host account tools or find on real mounts.
export fixture=$scratch/renumber
mkdir -p "$fixture"
printf '1030\n' >"$fixture/uid"
printf '1031\n' >"$fixture/gid"
sed "s|/var/lib/overlord-renumber-accounts.pending|$fixture/pending|g" "$server/renumber-accounts" >"$fixture/renumber-accounts"
id() {
  case "$*" in
    '-u') echo 0 ;;
    '-u mimic') cat "$fixture/uid" ;;
    *) return 1 ;;
  esac
}
getent() {
  if [[ $* == 'group mimic' ]]; then
    printf 'mimic:x:%s:\n' "$(<"$fixture/gid")"
  else
    return 2
  fi
}
systemctl() { return 1; }
findmnt() { printf '%s\n' /fixture-mount '/second\x20mount'; }
groupmod() { printf '%s\n' "$2" >"$fixture/gid"; }
usermod() { printf '%s\n' "$2" >"$fixture/uid"; }
sync() {
  [[ $1 == -f && $# == 2 && -f $fixture/pending ]] || return 92
  printf 'flush %s\n' "$2" >>"$fixture/traversals"
  if [[ $FAILED_OPERATION == "$2" ]]; then
    printf 'flush failed for %s\n' "$2" >&2
    return 7
  fi
}
find() {
  if [[ $1 != /fixture-mount && $1 != '/second mount' ]]; then return 90; fi
  case "$*" in
    *'1031 -exec chgrp -h 2300 '*) operation=group ;;
    *'1030 -exec chown -h 2300 '*) operation=user ;;
    *) return 91 ;;
  esac
  printf 'rewrite %s %s\n' "$operation" "$1" >>"$fixture/traversals"
  if [[ $FAILED_OPERATION == "$operation" ]]; then
    printf '%s ownership denied\n' "$operation" >&2
    return 7
  fi
}
export -f id getent systemctl findmnt groupmod usermod sync find
for operation in group user; do
  if FAILED_OPERATION=$operation bash "$fixture/renumber-accounts" --apply >"$fixture/out" 2>&1; then
    fail "renumber: reported success across failed $operation ownership migration"
  elif ! grep -Fq "$operation ownership denied" "$fixture/out" || grep -Fq "$operation mimic is 2300" "$fixture/out"; then
    fail "renumber: did not surface failed $operation ownership migration"
  fi
done
for target in /etc '/second mount'; do
  if FAILED_OPERATION=$target bash "$fixture/renumber-accounts" --apply >"$fixture/out" 2>&1; then
    fail "renumber: reported success across failed flush of $target"
  elif ! grep -Fq "flush failed for $target" "$fixture/out" || [[ ! -f $fixture/pending ]]; then
    fail "renumber: did not retain the old numbers after a failed flush of $target"
  fi
done
: >"$fixture/traversals"
FAILED_OPERATION=none bash "$fixture/renumber-accounts" --apply >"$fixture/out" 2>&1
if [[ $(<"$fixture/traversals") != "$(printf '%s\n' \
  "flush $fixture/pending" 'rewrite group /fixture-mount' 'rewrite group /second mount' \
  'rewrite user /fixture-mount' 'rewrite user /second mount' \
  'flush /etc' 'flush /fixture-mount' 'flush /second mount')" ]]; then
  fail 'renumber: retry did not revisit and then flush each filesystem before removing the journal'
fi
if [[ $(FAILED_OPERATION=none bash "$fixture/renumber-accounts" --apply) != *'every account already has'* ]]; then
  fail 'renumber: completed migration did not clear pending work'
fi

if (( failures != 0 )); then exit 1; fi
printf 'Server ops regressions passed\n'
