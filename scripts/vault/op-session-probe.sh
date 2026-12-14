#!/bin/sh
# Probe for docs/specs/2026-12-06-privileged-access.md ("The op session trap"): is a 1Password CLI session that one
# process signs in usable by that process's other children, and refused outside its process tree?
#
# Run it on a node, in the node daemon's process tree: `node_exec` with argv ["/bin/sh", "-s"], this file as stdin,
# timeout_s 300. It asks for the account password in a macOS dialog; the password goes to `op signin`'s stdin only.
# It prints no secret and signs the session out at the end. Exit 0: every check ran (read each line for its verdict).
set -u
PATH=/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin
# The CLI's own sign-in, never the 1Password app's: the node signs in with the password it holds.
export OP_BIOMETRIC_UNLOCK_ENABLED=false
say() { printf '%s\n' "$*"; }

op=$(command -v op) || { say "op: not on PATH"; exit 2; }
say "op $("$op" --version)"
accounts=$("$op" account list --format json 2>/dev/null)
uuid=$(printf '%s\n' "$accounts" | sed -n 's/^ *"user_uuid": *"\([A-Za-z0-9]*\)".*/\1/p' | head -1)
say "accounts added to the CLI: $(printf '%s\n' "$accounts" | grep -c '"user_uuid"')"
[ -n "$uuid" ] || { say "no account added to op: OP_BIOMETRIC_UNLOCK_ENABLED=false op account add"; exit 2; }

pw=$(/usr/bin/osascript \
  -e 'text returned of (display dialog "Overlord probe (ticket node-vault-grants): your 1Password account password, to check how op sessions are scoped. It goes to op signin only; the session is signed out at the end." default answer "" with hidden answer with title "Overlord" buttons {"Cancel", "OK"} default button "OK" cancel button "Cancel")') \
  || { say "dialog cancelled"; exit 3; }
tmp=$(mktemp -d)
chmod 700 "$tmp"
token=$(printf '%s' "$pw" | "$op" signin --account "$uuid" --raw 2>"$tmp/err")
rc=$?
pw=
if [ "$rc" -ne 0 ] || [ -z "$token" ]; then
  say "signin failed (exit $rc): $(head -c 300 "$tmp/err")"
  rm -rf "$tmp"
  exit 4
fi
say "signin: ok, a token of ${#token} characters"
var=OP_SESSION_$uuid
export "$var=$token"

check() {
  label=$1
  shift
  if out=$("$@" 2>&1); then say "$label: ok"; else say "$label: refused: $(printf '%s' "$out" | head -c 300)"; fi
}
# The node's layout: every op is a direct child of the process that ran `op signin`.
check "sibling op (child of the signing process)" "$op" whoami --account "$uuid"
check "sibling op, vault list" "$op" vault list --account "$uuid" --format json
# One level deeper: a shell between them.
check "grandchild op (through sh -c)" /bin/sh -c '"$0" whoami --account "$1"' "$op" "$uuid"
# Out of the tree: launchd starts it, with the same token in its environment (read from a 0600 file, never argv).
printf '%s' "$token" >"$tmp/token"
chmod 600 "$tmp/token"
label=io.spare-cycles.overlord.op-probe.$$
launchctl submit -l "$label" -o "$tmp/out" -e "$tmp/out" -- /bin/sh -c \
  "export $var=\$(cat '$tmp/token'); '$op' whoami --account '$uuid' >/dev/null && echo PROBE-OK || echo PROBE-REFUSED"
sleep 8
launchctl remove "$label" 2>/dev/null
rm -f "$tmp/token"
say "out of the tree (launchd job): $(tr '\n' ' ' <"$tmp/out" 2>/dev/null | head -c 300)"

check "signout" "$op" signout --account "$uuid"
check "after signout, sibling op (expect refused)" "$op" whoami --account "$uuid"
rm -rf "$tmp"
