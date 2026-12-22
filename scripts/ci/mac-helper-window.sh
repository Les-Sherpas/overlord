#!/bin/bash
# mac-helper-window.sh <out dir> [<before source>]: the Mac helper's `ask` window, driven on a GitHub-hosted macOS
# runner's logged-in session (`pr / mac-helper`). Compiles docker/server/mac-node/overlord-mac-helper.swift as its
# wrapper does (swiftc -O, signed ad hoc), then types into the window as a person would, through System Events
# keystrokes, which only reach the window if it came to the front and took focus:
#
#   one window for a two-field ask; Cmd+A then Cmd+V replaces a secure field's text with the clipboard; Cmd+C copies
#   from the code field; Return submits every value, one a line; an empty field keeps the window open; Esc cancels
#   (exit 1, nothing on stdout); the timeout ends it (exit 2); the legacy `--kind password` takes a paste too.
#
# Then `approve-create`, built with -D OVERLORD_HELPER_PREVIEW (the runner has no Touch ID, which the wrapper's build
# checks before drawing anything): the timeout ends it (exit 2); ONE window, titled Overlord (the fallback NSAlert's
# has no title), captured in light and dark; Return denies (exit 1, "denied"). Approve is not pressed: the helper's
# windows have no accessibility tree on the runner (System Events lists none, even for `ask`, and its clicks fail
# -25204), so only keystrokes reach them, and the runner has no Touch ID to evaluate.
#
# Every value here is made up. Screenshots go to <out dir> (the job uploads them). With <before source>, the same paste
# is tried on that older helper first and its outcome recorded in <out dir>/before.txt, never failing the run.
set -euo pipefail

out=${1:?usage: mac-helper-window.sh <out dir> [<before source>]}
before=${2:-}
mkdir -p "$out"
out=$(cd "$out" && pwd)
src=docker/server/mac-node/overlord-mac-helper.swift
work=$(mktemp -d)

# build <source> <binary> [swiftc flags...]
build() {
  swiftc -O "${@:3}" -o "$2" "$1" &&
    codesign --force --sign - --identifier io.spare-cycles.overlord.mac-helper "$2"
}

# windows <pid>: the count of on-screen windows the process owns; windows <pid> id: the first one's window number;
# windows <pid> name: its title (an NSAlert's is empty; the approval window's is "Overlord"; needs the screen-recording
# permission screencapture already has here).
cat >"$work/windows.swift" <<'EOF'
import CoreGraphics
let pid = Int32(CommandLine.arguments[1])!
let all = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as? [[String: Any]] ?? []
let owned = all.filter { ($0[kCGWindowOwnerPID as String] as? Int32) == pid && ($0[kCGWindowLayer as String] as? Int ?? 0) >= 0 }
switch CommandLine.arguments.count > 2 ? CommandLine.arguments[2] : "" {
case "id":
    print(owned.first?[kCGWindowNumber as String] as? Int ?? 0)
case "name":
    print(owned.first?[kCGWindowName as String] as? String ?? "")
default:
    print(owned.count)
}
EOF
swiftc -O -o "$work/windows" "$work/windows.swift"

keys() { osascript -e "tell application \"System Events\" to $1" && sleep 0.4; }
fail() {
  echo "FAIL: $*" >&2
  screencapture -x "$out/failure.png" || true
  # The helper's threads at the failure, when it still runs.
  if [ -n "${pid:-}" ] && kill -0 "$pid" 2>/dev/null; then sample "$pid" 1 -file "$out/failure-sample.txt" >/dev/null 2>&1 || true; fi
  exit 1
}

# start <helper> <args...>: the helper in the background, stdout in $work/stdout; waits for its window.
start() {
  local bin=$1 i
  shift
  : >"$work/stdout"
  "$bin" "$@" >"$work/stdout" 2>"$work/stderr" &
  pid=$!
  for i in $(seq 40); do
    [ "$("$work/windows" "$pid")" -ge 1 ] && { sleep 1; return 0; }
    sleep 0.25
  done
  fail "no window within 10 s for: $*"
}

# finish: the helper's exit code once it ended (within 10 s), in $rc.
finish() {
  local i
  for i in $(seq 40); do
    if ! kill -0 "$pid" 2>/dev/null; then
      rc=0
      wait "$pid" || rc=$?
      return 0
    fi
    sleep 0.25
  done
  # Before the kill: the screen (is its window still up?), its threads and its stderr.
  screencapture -x "$out/stuck.png" || true
  sample "$pid" 1 -file "$out/stuck-sample.txt" >/dev/null 2>&1 || true
  echo "stderr so far: $(cat "$work/stderr" 2>/dev/null)" >&2
  kill "$pid" 2>/dev/null || true
  fail "the helper did not exit within 10 s"
}

two_fields=(ask --title "Add your 1Password account" --timeout 60
  --message "For someone@example.com at example.1password.com. Overlord adds the account to its vault node."
  --field "key:Secret Key" --field "password:Master password")

# Isolate fail's exit, screenshots, and any still-running helper from the current checks.
record_before() (
  local image=$out/before.png
  local out=$work pid= rc
  trap 'if [ -n "${pid:-}" ]; then kill "$pid" 2>/dev/null || true; wait "$pid" 2>/dev/null || true; fi' EXIT
  build "$before" "$work/before" || fail "could not build or sign the baseline helper"
  printf 'A3-PASTED-BEFORE' | pbcopy || fail "could not set the baseline clipboard"
  start "$work/before" ask --title "Add your 1Password account" --kind password --timeout 20 \
    --message "The helper before this change."
  screencapture -x "$image" || true
  keys 'keystroke "v" using command down' || fail "could not send Cmd+V to the baseline helper"
  keys 'key code 36' || fail "could not send Return to the baseline helper"
  finish
  pid=
  echo "exit $rc, stderr: $(cat "$work/stderr")"
  if [ "$(cat "$work/stdout")" = A3-PASTED-BEFORE ]; then echo "Cmd+V pasted"; else echo "Cmd+V did not paste"; fi
)

if [ -n "$before" ]; then
  record_before >"$out/before.txt" 2>&1 || echo "Baseline helper attempt failed (optional)" >&2
  cat "$out/before.txt" || true
fi

build "$src" "$work/helper"
helper=$work/helper

echo "== one window, Cmd+A/Cmd+V in the secure field, typed password, Return"
printf 'A3-PASTED-KEY' | pbcopy
start "$helper" "${two_fields[@]}"
[ "$("$work/windows" "$pid")" = 1 ] || fail "the ask shows $("$work/windows" "$pid") windows, not 1"
screencapture -x "$out/after.png" || true
keys 'keystroke "junk"'
keys 'keystroke "a" using command down'
keys 'keystroke "v" using command down'
keys 'key code 48' # Tab
keys 'keystroke "made-up pw"'
screencapture -x "$out/after-filled.png" || true
keys 'key code 36' # Return
finish
[ "$rc" = 0 ] || fail "exit $rc, stderr: $(cat "$work/stderr")"
[ "$(cat "$work/stdout")" = "$(printf 'A3-PASTED-KEY\nmade-up pw')" ] || fail "stdout is not the pasted key and the typed password"

echo "== Cmd+C copies from the code field"
printf 'nothing' | pbcopy
start "$helper" ask --title "Log in to Bitwarden" --timeout 60 --message "Two-step code." --field "code:Two-step code"
keys 'keystroke "123456"'
keys 'keystroke "a" using command down'
keys 'keystroke "c" using command down'
[ "$(pbpaste)" = 123456 ] || fail "Cmd+C did not copy the code field (clipboard: $(pbpaste))"
keys 'key code 36'
finish
[ "$rc" = 0 ] && [ "$(cat "$work/stdout")" = 123456 ] || fail "the code field gave exit $rc"

echo "== an empty field keeps the window; Esc cancels"
start "$helper" "${two_fields[@]}"
keys 'key code 36'
sleep 1
kill -0 "$pid" 2>/dev/null || fail "Return with empty fields closed the window"
screencapture -x "$out/after-empty.png" || true
keys 'key code 53' # Esc
finish
[ "$rc" = 1 ] && [ ! -s "$work/stdout" ] || fail "Esc gave exit $rc and stdout '$(cat "$work/stdout")', not 1 and nothing"

echo "== the timeout"
start "$helper" ask --title "Unlock 1Password" --timeout 8 --message "A made-up reason." --field "password:Master password"
finish
[ "$rc" = 2 ] || fail "the timeout gave exit $rc, not 2"

echo "== the legacy --kind password takes a paste"
printf 'PASTED-PW' | pbcopy
start "$helper" ask --title "Unlock 1Password" --kind password --timeout 60
keys 'keystroke "v" using command down'
keys 'key code 36'
finish
[ "$rc" = 0 ] && [ "$(cat "$work/stdout")" = PASTED-PW ] || fail "--kind password gave exit $rc"

build "$src" "$work/preview" -D OVERLORD_HELPER_PREVIEW
create=(approve-create --title "Overlord asks to create a vault item" --timeout 60)
# What the central sends (node_vault::create::approval_text), every name made up.
create_text=$(printf '%s\n' "Create a 1Password item" "" "Vault: Private" "Title: “Example API client”" \
  "Category: API credential" "" "Fields (values are never shown):" \
  "  • client_id (text, captured by the session)" "  • client_secret (concealed, you paste it next)" "" \
  "Tags: created-by-overlord, example-ticket" "" "Requested by ExampleSession for example-ticket")

# start_create: the preview helper's approve-create, its text on stdin.
start_create() {
  : >"$work/stdout"
  printf '%s' "$create_text" | "$work/preview" "$@" >"$work/stdout" 2>"$work/stderr" &
  pid=$!
  local i
  for i in $(seq 40); do
    [ "$("$work/windows" "$pid")" -ge 1 ] && { sleep 1; return 0; }
    sleep 0.25
  done
  fail "no approve-create window within 10 s"
}

# appearance <light|dark>: the system appearance, which a running window follows.
appearance() {
  local dark=false
  [ "$1" = dark ] && dark=true
  osascript -e "tell application \"System Events\" to tell appearance preferences to set dark mode to $dark"
  sleep 1
}

echo "== approve-create: the timeout"
start_create approve-create --title "Overlord asks to create a vault item" --timeout 5
finish
[ "$rc" = 2 ] && grep -qx "timed out" "$work/stderr" || fail "the timeout gave exit $rc, not 2"

echo "== approve-create: one window with Touch ID inside, captured light and dark"
start_create "${create[@]}"
[ "$("$work/windows" "$pid")" = 1 ] || fail "approve-create shows $("$work/windows" "$pid") windows, not 1"
# An NSAlert's window has no title; the window with Touch ID inside is titled Overlord.
title=$("$work/windows" "$pid" name)
[ "$title" = Overlord ] || fail "approve-create drew a window titled '$title' (the fallback alert has none), not the one with Touch ID inside"
window=$("$work/windows" "$pid" id)
for mode in light dark; do
  appearance "$mode"
  screencapture -x -o -l "$window" "$out/approve-create-$mode.png" || true
done
appearance light
# Switching the appearance through System Events can take the keyboard focus, so this window is only captured.
kill "$pid" 2>/dev/null || true
wait "$pid" 2>/dev/null || true

echo "== approve-create: Return denies"
start_create "${create[@]}"
keys 'key code 36' # Return: Deny, the default button
finish
[ "$rc" = 1 ] && grep -qx denied "$work/stderr" || fail "Return gave exit $rc, stderr '$(cat "$work/stderr")', not 1 and denied"

echo "every window check passed"
