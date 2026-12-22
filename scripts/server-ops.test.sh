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
printf 'fixture-identity\n' >"$H/.config/sops/age/keys.txt"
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
case "$1" in
  -o)
    [[ ! -e $2 ]] || exit 90
    umask 077
    : >"$2"
    if [[ ${AGE_CREATE:-} == interrupt ]]; then kill -KILL "$PPID"; exit 7; fi
    printf 'fixture-identity\n' >"$2"
    if [[ -n ${AGE_COMPETING_KEYS:-} ]]; then
      printf 'other-fixture-identity\n' >"$AGE_COMPETING_KEYS"
    fi
    ;;
  -y)
    [[ $AGE_READY == yes ]] || exit 7
    case "$(cat "$2")" in
      fixture-identity) printf 'fixture-recipient\n' ;;
      other-fixture-identity) printf 'other-fixture-recipient\n' ;;
      *) exit 7 ;;
    esac
    ;;
  *) exit 90 ;;
esac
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
# An explicit recipient and managed MCP config do not need a shared identity at all.
mv -- "$H/.config/sops/age/keys.txt" "$scratch/keys.txt"
printf '%s\n' '{"age":{"recipient":"operator-recipient"}}' >"$vconfig/vigie.json"
if ! PATH="$scratch/bin:$PATH" AGE_READY=no bash -euo pipefail "$scratch/vigie-setup" >"$scratch/seed.out" 2>&1 ||
   [[ -e $H/.config/sops/age/keys.txt ]]; then
  fail 'Vigie setup: tried to create a shared key for an explicit recipient'
fi
mv -- "$scratch/keys.txt" "$H/.config/sops/age/keys.txt"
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
# Vigie itself supplies its built-in recipient when this custom-identity config omits it.
printf '%s\n' '{"age":{"identity":"/fixture/identity"}}' >"$scratch/operator.json"
cp "$scratch/operator.json" "$vconfig/vigie.json"
if ! PATH="$scratch/bin:$PATH" AGE_READY=yes bash -euo pipefail "$scratch/vigie-setup" >"$scratch/seed.out" 2>&1 ||
   ! cmp -s "$scratch/operator.json" "$vconfig/vigie.json"; then
  fail 'Vigie setup: replaced the omitted recipient of an established custom identity'
fi
# Kill the seeder after the key tool creates an empty output file, then restart setup.
rm -- "$H/.config/sops/age/keys.txt"
printf '%s\n' '{"age":{}}' >"$vconfig/vigie.json"
cp -- "$vconfig/vigie.json" "$scratch/before-creation.json"
if PATH="$scratch/bin:$PATH" AGE_READY=yes AGE_CREATE=interrupt \
   bash -euo pipefail "$scratch/vigie-setup" >"$scratch/seed.out" 2>&1; then
  fail 'Vigie setup: reported success when first-time key creation was interrupted'
fi
if [[ -e $H/.config/sops/age/keys.txt ]] || ! cmp -s "$scratch/before-creation.json" "$vconfig/vigie.json"; then
  fail 'Vigie setup: published incomplete key material or changed configuration on interruption'
fi
if ! PATH="$scratch/bin:$PATH" AGE_READY=yes bash -euo pipefail "$scratch/vigie-setup" ||
   [[ $(<"$H/.config/sops/age/keys.txt") != fixture-identity ]] ||
   ! python3 -c '
import json, sys
with open(sys.argv[1], encoding="utf-8") as settings:
    sys.exit(json.load(settings)["age"]["recipient"] != "fixture-recipient")
' "$vconfig/vigie.json"; then
  fail 'Vigie setup: did not recover from interrupted first-time key creation'
fi
# If another identity arrives during generation, use the winner for both the key and recipient.
rm -f -- "$H/.config/sops/age/keys.txt"
cp -- "$scratch/before-creation.json" "$vconfig/vigie.json"
if ! PATH="$scratch/bin:$PATH" AGE_READY=yes AGE_COMPETING_KEYS="$H/.config/sops/age/keys.txt" \
   bash -euo pipefail "$scratch/vigie-setup" ||
   [[ $(<"$H/.config/sops/age/keys.txt") != other-fixture-identity ]] ||
   ! python3 -c '
import json, sys
with open(sys.argv[1], encoding="utf-8") as settings:
    sys.exit(json.load(settings)["age"]["recipient"] != "other-fixture-recipient")
' "$vconfig/vigie.json"; then
  fail 'Vigie setup: overwrote or configured the wrong recipient for a concurrently created identity'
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
  case "$*" in
    'group mimic') printf 'mimic:x:%s:\n' "$(<"$fixture/gid")" ;;
    'group 1031')
      if [[ ${REUSED_ID:-} == gid ]]; then echo 'other:x:1031:'
      elif [[ $(<"$fixture/gid") == 1031 ]]; then echo 'mimic:x:1031:'
      else return 2; fi ;;
    'passwd 1030')
      if [[ ${REUSED_ID:-} == uid ]]; then echo 'other:x:1030:1031::/:/bin/false'
      elif [[ $(<"$fixture/uid") == 1030 ]]; then echo 'mimic:x:1030:1031::/:/bin/false'
      else return 2; fi ;;
    *) return 2 ;;
  esac
}
systemctl() { return 1; }
flock() {
  if [[ $OSTYPE == darwin* ]]; then
    [[ $* == '-n -E 75 9' ]] || return 90
    /usr/bin/perl -MFcntl=:flock -MErrno=EWOULDBLOCK -e '
      open(my $lock, ">&=", 9) or die "open: $!";
      exit 0 if flock($lock, LOCK_EX | LOCK_NB);
      exit 75 if $! == EWOULDBLOCK;
      die "flock: $!";
    '
  else
    command flock "$@"
  fi
}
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
  if [[ ${PAUSE_MIGRATION:-} == yes && $operation == group && $1 == /fixture-mount ]]; then
    printf 'ready\n' >&4
    read -r -t 5 <&5 || return 93
  fi
  if [[ $FAILED_OPERATION == "$operation" ]]; then
    printf '%s ownership denied\n' "$operation" >&2
    return 7
  fi
}
export -f id getent systemctl flock findmnt groupmod usermod sync find
for operation in group user; do
  if FAILED_OPERATION=$operation bash "$fixture/renumber-accounts" --apply >"$fixture/out" 2>&1; then
    fail "renumber: reported success across failed $operation ownership migration"
  elif ! grep -Fq "$operation ownership denied" "$fixture/out" || grep -Fq "$operation mimic is 2300" "$fixture/out"; then
    fail "renumber: did not surface failed $operation ownership migration"
  fi
done
for collision in gid uid; do
  : >"$fixture/traversals"
  if REUSED_ID=$collision FAILED_OPERATION=none bash "$fixture/renumber-accounts" --apply >"$fixture/out" 2>&1; then
    fail "renumber: accepted reused source $collision"
  elif ! grep -Eq "source $collision [0-9]+ .* belongs to other" "$fixture/out" ||
       grep -Fq "rewrite $([[ $collision == gid ]] && echo group || echo user) " "$fixture/traversals" ||
       [[ ! -f $fixture/pending ]]; then
    fail "renumber: did not refuse the reused $collision before rewriting owners and retain the journal"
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
# Keep the first apply in its ownership pass while attempting another apply.
printf '1030\n' >"$fixture/uid"
printf '1031\n' >"$fixture/gid"
: >"$fixture/traversals"
mkfifo "$fixture/ready" "$fixture/resume"
exec 4<>"$fixture/ready" 5<>"$fixture/resume"
FAILED_OPERATION=group PAUSE_MIGRATION=yes bash "$fixture/renumber-accounts" --apply >"$fixture/first.out" 2>&1 &
first_apply=$!
if ! read -r -t 5 <&4; then
  fail 'renumber: first apply did not reach the ownership pass'
else
  cp "$fixture/traversals" "$fixture/first-traversals"
  if FAILED_OPERATION=none bash "$fixture/renumber-accounts" --apply >"$fixture/overlap.out" 2>&1 ||
     ! grep -Fq 'another apply is running' "$fixture/overlap.out" ||
     ! cmp -s "$fixture/first-traversals" "$fixture/traversals" || [[ ! -f $fixture/pending ]]; then
    fail 'renumber: overlapping apply performed work or retired the first apply’s journal'
  fi
  printf 'resume\n' >&5
fi
if wait "$first_apply" || ! grep -Fq 'group ownership denied' "$fixture/first.out" ||
   [[ ! -f $fixture/pending ]]; then
  fail 'renumber: failed apply did not retain the ownership journal'
fi
exec 4>&- 5>&-
if ! FAILED_OPERATION=none bash "$fixture/renumber-accounts" --apply >"$fixture/retry.out" 2>&1 ||
   [[ -e $fixture/pending ]]; then
  fail 'renumber: apply did not resume and retire the journal after the first apply exited'
fi

# Terminate keygen exactly after changing the active identity or removing the old sealed file.
# All records and executable stand-ins are synthetic; no age or Touch ID calls reach the host.
vault=$server/mac-node/overlord-mac-vault
export OVERLORD_MAC_VAULT_DIR=$scratch/vault OVERLORD_MAC_HELPER_BIN=$scratch/bin/vault-helper
export TMPDIR=$scratch
mkdir "$OVERLORD_MAC_VAULT_DIR"
cat >"$scratch/bin/vault-helper" <<'EOF'
#!/bin/bash
[[ $1 == biometry-state ]] && printf 'old-biometry\n'
EOF
cat >"$scratch/bin/age-plugin-se" <<'EOF'
#!/bin/bash
[[ $2 == --access-control=current-biometry && $3 == -o ]] || exit 1
printf 'new-identity\n' >"$4"
echo 'Public key: new-recipient'
EOF
cat >"$scratch/bin/age" <<'EOF'
#!/bin/bash
[[ $1 == -d && $(<"$3") == old-identity && $(<"$4") == old-ciphertext ]] || exit 1
printf 'fixture plaintext\n'
EOF
cat >"$scratch/bin/mv" <<'EOF'
#!/bin/bash
/bin/mv "$@" || exit $?
if [[ ${INTERRUPT_KEYGEN:-} == identity && $2 == *identity.new ]]; then kill -KILL "$PPID"; fi
EOF
cat >"$scratch/bin/rm" <<'EOF'
#!/bin/bash
/bin/rm "$@" || exit $?
if [[ ${INTERRUPT_KEYGEN:-} == age && $2 == "$OVERLORD_MAC_VAULT_DIR/1password.age" ]]; then kill -KILL "$PPID"; fi
EOF
cat >"$scratch/bin/osascript" <<'EOF'
#!/bin/bash
exit 0
EOF
chmod +x "$scratch/bin/"{vault-helper,age-plugin-se,age,mv,rm,osascript}
for stage in identity age; do
  for record in identity recipient biometry; do
    printf 'old-%s\n' "$record" >"$OVERLORD_MAC_VAULT_DIR/1password.$record"
  done
  printf 'old-ciphertext\n' >"$OVERLORD_MAC_VAULT_DIR/1password.age"
  keygen_status=0
  PATH="$scratch/bin:$PATH" INTERRUPT_KEYGEN=$stage /bin/bash "$vault" keygen 1password >"$scratch/vault.out" 2>&1 ||
    keygen_status=$?
  if [[ $keygen_status != 137 ]]; then
    fail "vault: keygen was not interrupted at $stage (status $keygen_status)"
  fi
  if [[ $stage == age ]] &&
     [[ $(PATH="$scratch/bin:$PATH" /bin/bash "$vault" unlock 1password --reason test --timeout 1) != 'fixture plaintext' ]]; then
    fail 'vault: unlock did not recover the old sealed file before a capabilities probe'
  fi
  if ! CAPS=$(PATH="$scratch/bin:$PATH" /bin/bash "$vault" capabilities) python3 -c '
import json, os
assert json.loads(os.environ["CAPS"])["providers"]["1password"] == {
    "identity": True, "sealed": True, "rekey": False
}
' || [[ $(PATH="$scratch/bin:$PATH" /bin/bash "$vault" unlock 1password --reason test --timeout 1) != 'fixture plaintext' ]] ||
       [[ $(<"$OVERLORD_MAC_VAULT_DIR/1password.recipient") != old-recipient ]]; then
    fail "vault: did not recover the complete old generation after interruption at $stage"
  fi
done

if (( failures != 0 )); then exit 1; fi
printf 'Server ops regressions passed\n'
