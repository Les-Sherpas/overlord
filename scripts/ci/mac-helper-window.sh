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
# checks before drawing anything): ONE window holding the text and the embedded Touch ID (its status line is the
# embedded window's, never the fallback alert's), captured in light and dark; Deny (exit 1, "denied"); Approve
# evaluates Touch ID on that window's context, which this runner answers unavailable (exit 4); the timeout ends it
# (exit 2).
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
  swiftc -O "${@:3}" -o "$2" "$1"
  codesign --force --sign - --identifier io.spare-cycles.overlord.mac-helper "$2"
}

# windows <pid>: the count of on-screen windows the process owns; windows <pid> id: the first one's window number;
# windows <pid> name: its title (an NSAlert's is empty; the approval window's is "Overlord"; needs the screen-recording
# permission screencapture already has here); windows <pid> approve|deny: the global point of its Approve button, the
# bottom-right one, or of Deny left of it (20 pt margins, as the window lays it out).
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
case "approve", "deny":
    let b = owned.first?[kCGWindowBounds as String] as? [String: Double] ?? [:]
    let right = (b["X"] ?? 0) + (b["Width"] ?? 0), bottom = (b["Y"] ?? 0) + (b["Height"] ?? 0)
    print("\(Int(right - (CommandLine.arguments[2] == "deny" ? 126 : 56))), \(Int(bottom - 51))")
default:
    print(owned.count)
}
EOF
swiftc -O -o "$work/windows" "$work/windows.swift"

keys() { osascript -e "tell application \"System Events\" to $1"; sleep 0.4; }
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
  kill "$pid" 2>/dev/null || true
  fail "the helper did not exit within 10 s"
}

two_fields=(ask --title "Add your 1Password account" --timeout 60
  --message "For someone@example.com at example.1password.com. Overlord adds the account to its vault node."
  --field "key:Secret Key" --field "password:Master password")

if [ -n "$before" ]; then
  build "$before" "$work/before"
  printf 'A3-PASTED-BEFORE' | pbcopy
  start "$work/before" ask --title "Add your 1Password account" --kind password --timeout 20 \
    --message "The helper before this change."
  screencapture -x "$out/before.png" || true
  keys 'keystroke "v" using command down'
  keys 'key code 36'
  finish
  {
    echo "exit $rc, stderr: $(cat "$work/stderr")"
    if [ "$(cat "$work/stdout")" = A3-PASTED-BEFORE ]; then echo "Cmd+V pasted"; else echo "Cmd+V did not paste"; fi
  } | tee "$out/before.txt"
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

# ax <what>: what System Events reads of the helper's windows, logged only (evidence: the AX tree of an accessory app).
ax() { echo "ax $1: $(osascript -e "tell application \"System Events\" to get name of every window of (first process whose unix id is $pid)" 2>&1)"; }
start "$helper" ask --title "AX probe" --timeout 20 --message "A made-up reason." --field "code:Code"
ax ask
keys 'key code 53'
finish

echo "== approve-create: one window with Touch ID inside, light and dark; Deny"
start_create "${create[@]}"
[ "$("$work/windows" "$pid")" = 1 ] || fail "approve-create shows $("$work/windows" "$pid") windows, not 1"
# An NSAlert's window has no title; the window with Touch ID inside is titled Overlord.
title=$("$work/windows" "$pid" name)
[ "$title" = Overlord ] || fail "approve-create drew a window titled '$title' (the fallback alert has none), not the one with Touch ID inside"
window=$("$work/windows" "$pid" id)
ax approve-create
sample "$pid" 1 -file "$out/approve-create-sample.txt" >/dev/null 2>&1 || true
for mode in light dark; do
  appearance "$mode"
  screencapture -x -o -l "$window" "$out/approve-create-$mode.png" || true
done
appearance light
osascript -e "tell application \"System Events\" to click at {$("$work/windows" "$pid" deny)}" >/dev/null
finish
[ "$rc" = 1 ] && grep -qx denied "$work/stderr" || fail "Deny gave exit $rc, stderr '$(cat "$work/stderr")', not 1 and denied"

echo "== approve-create: Approve evaluates Touch ID in the same window (unavailable on this runner, exit 4)"
start_create "${create[@]}"
# The helper's windows are not in its accessibility tree here (System Events finds no window 1), so a click at the
# button's point.
osascript -e "tell application \"System Events\" to click at {$("$work/windows" "$pid" approve)}" >/dev/null
finish
[ "$rc" = 4 ] && grep -qx unavailable "$work/stderr" || fail "Approve without Touch ID gave exit $rc, stderr '$(cat "$work/stderr")', not 4 and unavailable"

echo "every window check passed"
