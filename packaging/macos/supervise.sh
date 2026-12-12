#!/bin/bash
# The core LaunchAgent's one process (io.spare-cycles.overlord.core): `overlord daemon`, restarted here on each exit
# (1 s, doubling to 30 s, back to 1 s after a minute up). overlordd runs every session's child itself: its stop stops
# them, keeping them in its store, and its next start resumes them. The supervisor ending (it never does by itself)
# ends the job with 1, and launchd starts it again.
#
# Written for macOS's /bin/bash 3.2, which the plist runs: no `wait -n`, no `sleep infinity`.
#
# The job carries AbandonProcessGroup: launchd stopping it signals this script alone. This script stops the daemon
# itself (its pid file), which stops the sessions' children; a daemon killed outright leaves them running, and the next
# daemon's start reaps them before it resumes their sessions.
set -euo pipefail
# launchd starts a job at a soft limit of 256 open files; overlordd holds ~4 per session. The plist's
# SoftResourceLimits applies only once the installer rewrote it, and overlordd raises its own limit at start too
# (crates/overlord/src/daemon/fds.rs): this covers the window between.
# The soft limit only (`-S`: a bare `-n` lowers the hard limit too, for good), up to 65536 capped by the hard limit and
# kern.maxfilesperproc (macOS refuses more), and never down.
soft=$(ulimit -S -n)
want=65536
cap=$(sysctl -n kern.maxfilesperproc 2>/dev/null || echo "$want")
if [ "$cap" -lt "$want" ]; then want=$cap; fi
hard=$(ulimit -H -n)
if [ "$hard" != unlimited ] && [ "$hard" -lt "$want" ]; then want=$hard; fi
if [ "$soft" != unlimited ] && [ "$soft" -lt "$want" ]; then
  ulimit -S -n "$want" 2>/dev/null || true
fi

log=${OVERLORD_STATE_DIR:-$HOME/.local/state/overlord}/logs
mkdir -p "$log"

stamp() {
  date -u +%Y-%m-%dT%H:%M:%SZ
}

# The pid the file $1 names, when that process still runs a command naming $2 (`overlord daemon`, `session-host`):
# once the process is gone, its pid may belong to anything, which no signal here may reach. Fails otherwise.
named_pid() {
  local pid
  [ -s "$1" ] || return 1
  pid=$(cat "$1")
  case $(ps -o command= -p "$pid" 2>/dev/null) in
    *"$2"*) echo "$pid" ;;
    *) return 1 ;;
  esac
}

# The daemon's executable: the signed copy in OverlordCore.app (packaging/macos/core-app), refreshed to this tree's
# release at each start so macOS's privacy grants stay with one path and identity; the tree's own binary when the bundle
# cannot be made (the daemon still runs, its grants are then per version).
core_executable() {
  local tree
  tree=$(cd "$(dirname "$0")/../.." && pwd -P)
  "$tree/packaging/macos/core-app" "${OVERLORD_ROOT:-$HOME/.local/share/overlord}" "$tree/bin/overlord" 2>>"$log/daemon.log" \
    || {
      echo "$(stamp) overlord-core: core-app failed; running $tree/bin/overlord" >>"$log/daemon.log"
      echo "$tree/bin/overlord"
    }
}

# `overlord daemon`, run again on each exit (1 s, doubling to 30 s, back to 1 s after a minute up), its pid on file so
# stopping the job can stop it.
supervise_daemon() {
  local delay=1 started now rc pid
  while :; do
    started=$(date +%s)
    rc=0
    core_exe=$(core_executable)
    "$core_exe" daemon >>"$log/daemon.log" 2>&1 &
    pid=$!
    echo "$pid" >"$log/daemon.pid"
    wait "$pid" || rc=$?
    rm -f "$log/daemon.pid"
    now=$(date +%s)
    echo "$(stamp) overlord-core: overlord daemon exited $rc" >>"$log/daemon.log"
    if [ $((now - started)) -ge 60 ]; then delay=1; fi
    sleep "$delay"
    delay=$((delay * 2 > 30 ? 30 : delay * 2))
  done
}

# The supervisor first, so it does not restart what it watched; then the daemon by its pid file. No wait: launchd gives
# the job a few seconds; the next start reaps what outlived it (`stop_stale`).
stop_all() {
  local pid
  kill "$@" 2>/dev/null || true
  if pid=$(named_pid "$log/daemon.pid" "overlord daemon"); then kill "$pid" 2>/dev/null || true; fi
}

# What an earlier job's pid file $1 names, still running $2 (a hung daemon would hold the API port, so the new one
# could not bind): SIGTERM, up to 10 s, then SIGKILL. The file goes either way.
stop_stale() {
  local pid _
  if pid=$(named_pid "$1" "$2"); then
    echo "$(stamp) overlord-core: $2 ($pid) outlived the last job; stopping it" >&2
    kill "$pid" 2>/dev/null || true
    for _ in $(seq 100); do
      kill -0 "$pid" 2>/dev/null || break
      sleep 0.1
    done
    if kill -0 "$pid" 2>/dev/null; then
      echo "$(stamp) overlord-core: $2 ($pid) ignored SIGTERM for 10 s; SIGKILL" >&2
      kill -9 "$pid" 2>/dev/null || true
    fi
  fi
  rm -f "$1"
}

# What the last job left running, at a job start: its daemon. The previous release ran the sessions' children in
# `overlord session-host` (`session-host.pid`), the one before in `overlord agent-host` (`agent-host.pid`): the first
# job of a newer release stops one still running, so the daemon's start reaps its children and resumes their sessions.
# The TS runtime's daemon, from before the cutover: the first Rust job reaps one its last job left holding the port.
reap_last_job() {
  stop_stale "$log/agent-host.pid" agent-host
  stop_stale "$log/session-host.pid" session-host
  stop_stale "$log/daemon.pid" "overlord daemon"
  stop_stale "$log/overlordd.pid" overlordd
}

reap_last_job
supervise_daemon &
daemon_supervisor=$!
# launchd's SIGTERM (a stop, `kickstart -k`): `wait` returns at once and bash runs the trap.
trap 'stop_all "$daemon_supervisor"; exit 0' TERM INT

wait "$daemon_supervisor" || true
echo "$(stamp) overlord-core: the daemon's supervisor exited; launchd restarts the job" >&2
stop_all "$daemon_supervisor"
exit 1
